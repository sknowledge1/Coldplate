pub mod aquabus;
mod backup;
mod effects;
mod lighting;
pub mod records;
mod undo;
mod wide;
mod windows;

pub use crate::d5next::Profile;
pub use effects::{EffectSlot, Placed, SlotRestore, checked_against, restore_previous};
pub use lighting::{CopyOf, EffectCopy, SlotChange, changed_overlaps, overlaps};
pub use undo::Part;
pub use wide::{Sources, WideChange, WideFeed, WideFeeds, adds_quadro_feed, sources};
pub use windows::{WindowsBackup, is_windows_xml};

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use coldplate_proto::octo::LedRecord;
use coldplate_proto::quadro::{
    CurvePoint, Fan, LedController, Lighting, NameSlot, Names, Setting, Settings, SoftwareSensor,
    SoftwareValue, Status, pump_risk,
};
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::{SettingChange, Unit, curve, values};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameChange {
    pub slot: String,
    pub name: String,
}

pub fn name_changes(before: &Names, after: &Names) -> Vec<NameChange> {
    NameSlot::all()
        .into_iter()
        .filter_map(|slot| {
            let name = after.get(slot);
            (name != before.get(slot)).then(|| NameChange {
                slot: slot.to_string(),
                name,
            })
        })
        .collect()
}

pub fn renamed(before: &Names, changes: &[NameChange]) -> Result<Names, String> {
    let mut after = before.clone();
    let mut seen = HashSet::new();
    for change in changes {
        let slot = change.slot.parse::<NameSlot>().map_err(|e| e.to_string())?;
        if !seen.insert(slot) {
            return Err(tr("The same QUADRO name was given twice."));
        }
        if before.get(slot) != change.name {
            after.set(slot, &change.name).map_err(|e| e.to_string())?;
        }
    }
    if after == *before {
        return Err(tr("The device already holds these names. Nothing written."));
    }
    Ok(after)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub serial: String,
    pub firmware: u16,
    pub profile: Option<u8>,
    pub demo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    pub sensor: u8,
    pub source: String,
    pub thousandths: i32,
    pub offset_hundredths: i32,
}

/// The code of a unit in a software sensor packet, and its places after the decimal point.
/// The recorded packets hold a reading in any other unit as missing.
pub fn sent_as(unit: Unit) -> Option<(u8, u32)> {
    Some(match unit {
        Unit::Number => (0, 0),
        Unit::Celsius | Unit::Fahrenheit => (3, 2),
        Unit::Rpm => (4, 0),
        Unit::Percent => (5, 2),
        Unit::LitrePerHour | Unit::LitrePerMinute | Unit::GallonPerHour => (6, 1),
        Unit::Watt => (7, 0),
        Unit::MicrosiemensPerCentimetre => (8, 1),
        _ => return None,
    })
}

/// The unit of a software sensor that the QUADRO reports with this code, and its places.
pub fn shown_as(code: u8) -> Option<(Unit, u32)> {
    let unit = match code {
        0 => Unit::Number,
        3 => Unit::Celsius,
        4 => Unit::Rpm,
        5 => Unit::Percent,
        6 => Unit::LitrePerHour,
        7 => Unit::Watt,
        8 => Unit::MicrosiemensPerCentimetre,
        _ => return None,
    };
    Some((unit, sent_as(unit)?.1))
}

/// A fan takes the number of its software sensor for hundredths of a degree. 1200 rpm would be 12 °C.
pub fn suits_a_fan(code: u8) -> bool {
    matches!(code, 3 | 5)
}

/// The software sensors that fans have as their source, whatever their mode.
pub fn sensors_of_fans(settings: &Settings) -> impl Iterator<Item = SoftwareSensor> {
    Fan::all().filter_map(|fan| {
        let number = settings.get(Setting::Source(fan)) - 4;
        SoftwareSensor::from_number(usize::try_from(number).ok()?)
    })
}

impl Feed {
    pub fn offered(info: &crate::HostSensorInfo) -> bool {
        Self::allowed(&info.id) && !crate::pumps::is_set_power(&info.id)
    }

    fn allowed(id: &str) -> bool {
        !id.is_empty()
            && crate::values::can_feed_device(id)
            && !id.starts_with("remote/")
            && !(id.starts_with("quadro/") && id.contains("/soft"))
            && !id.starts_with("hwmon/quadro")
    }

    pub fn value(&self, raw: i64) -> Option<i16> {
        let scaled = i128::from(raw) * i128::from(self.thousandths)
            + 1000 * i128::from(self.offset_hundredths);
        let value = scaled / 1000;
        (-32766..=32766).contains(&value).then_some(value as i16)
    }

    /// What the QUADRO gets for a reading in hundredths of its unit.
    pub fn sent(&self, raw: i64, unit: Unit) -> Option<SoftwareValue> {
        let (code, places) = sent_as(unit)?;
        let scaled = i128::from(raw) * i128::from(self.thousandths)
            + 1000 * i128::from(self.offset_hundredths);
        let value = if values::held_unit(unit) == unit {
            scaled / 10_i128.pow(5 - places)
        } else {
            let held = values::to_held_unit(scaled as f64 / 100_000.0, unit);
            let shifted = held * 10_f64.powi(places as i32);
            (shifted + shifted.signum() * 1e-6).trunc() as i128
        };
        let raw = i16::try_from(value).ok()?;
        (-32766..=32766)
            .contains(&raw)
            .then_some(SoftwareValue { raw, code })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feeds {
    pub target: Target,
    pub slots: Vec<Feed>,
}

impl Feeds {
    pub fn valid(&self) -> bool {
        !self.target.serial.is_empty()
            && valid_slots(&self.slots, SoftwareSensor::COUNT, Feed::allowed)
    }

    pub fn with(&self, sensor: u8, replacement: Option<Feed>) -> Self {
        Self {
            target: self.target.clone(),
            slots: with_slot(&self.slots, sensor, replacement),
        }
    }

    pub fn to(&self, after: &Self) -> crate::Request {
        crate::Request::SetQuadroFeeds {
            target: self.target.clone(),
            before: self.slots.clone(),
            after: after.slots.clone(),
            wide: None,
        }
    }

    pub fn change(&self, sensor: u8, replacement: Option<Feed>) -> crate::Request {
        self.to(&self.with(sensor, replacement))
    }
}

/// The overrides of one QUADRO: its four fans, then the LED strip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Overrides {
    pub serial: String,
    pub channels: Vec<crate::FanOverride>,
}

impl Overrides {
    /// Nothing is overridden and nothing is linked.
    pub fn is_none(&self) -> bool {
        self.channels.iter().all(|one| one.is_none() && !one.linked)
    }
}

/// The values of an override as numbers of a packet: hundredths, hundredths, thousandths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overriding {
    pub input_offset: i16,
    pub output_offset: i16,
    pub output_scale: i16,
}

impl From<coldplate_proto::quadro::Override> for Overriding {
    fn from(one: coldplate_proto::quadro::Override) -> Self {
        Self {
            input_offset: one.input_offset,
            output_offset: one.output_offset,
            output_scale: one.output_scale,
        }
    }
}

pub(crate) fn valid_slots(slots: &[Feed], count: usize, allowed: fn(&str) -> bool) -> bool {
    let mut used = HashSet::new();
    !slots.is_empty()
        && slots.iter().all(|slot| {
            (1..=count).contains(&usize::from(slot.sensor))
                && used.insert(slot.sensor)
                && allowed(&slot.source)
                && (1..=10000).contains(&slot.thousandths)
                && (-32766..=32766).contains(&slot.offset_hundredths)
        })
}

pub(crate) fn with_slot(slots: &[Feed], sensor: u8, replacement: Option<Feed>) -> Vec<Feed> {
    let mut after = slots.to_vec();
    after.retain(|s| s.sensor != sensor);
    after.extend(replacement);
    after.sort_by_key(|s| s.sensor);
    after
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    format: String,
    device: Target,
    settings: String,
}

pub struct Restore {
    pub settings: Settings,
    pub skipped: usize,
    pub address: Option<(u8, u8)>,
    pub lighting: Vec<(LedController, LedRecord, LedRecord)>,
    pub unknown: usize,
}

pub const BACKUP_NAME: &str = "quadro-settings.json";
use coldplate_proto::quadro::BACKUP_FORMAT as FORMAT;

pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    crate::folders::read_backup(path, || tr("Choose a small QUADRO settings file."))
}

impl Target {
    pub fn from_status(status: &Status) -> Self {
        let (first, second) = status.serial;
        Self {
            serial: format!("{first:05}-{second:05}"),
            firmware: status.firmware,
            profile: status.profile,
            demo: false,
        }
    }

    /// The device and firmware count, not the profile: a load may change its number.
    pub fn same_device(&self, other: &Self) -> bool {
        (&self.serial, self.firmware, self.demo) == (&other.serial, other.firmware, other.demo)
    }

    pub fn folder(&self) -> String {
        format!("quadro-{:08x}", crate::short_hash(&self.serial))
    }

    pub fn last_copy(&self, before_write: &Path) -> PathBuf {
        let profile = self
            .profile
            .map_or_else(|| "unknown".to_owned(), |p| p.to_string());
        before_write
            .join(self.folder())
            .join(format!("last-{}-{profile}.json", self.firmware))
    }
}

pub struct Preview {
    pub settings: Settings,
    pub low: bool,
    pub outputs: Vec<Fan>,
    pub source_risks: Vec<Fan>,
}

pub fn changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    before
        .differences(after)
        .into_iter()
        .map(|d| SettingChange {
            name: d.setting.to_string(),
            value: d.to,
        })
        .collect()
}

pub fn changes_animation(before: &Settings, after: &Settings) -> bool {
    LedController::all().any(|led| {
        let record = before.led(led);
        record != after.led(led) && Lighting::of(&record).is_some_and(Lighting::animated)
    })
}

pub fn check_led(settings: &Settings, led: LedController) -> Result<(), String> {
    let record = settings.led(led);
    let Some(lighting) = Lighting::of(&record) else {
        return Err(tr("This RGBpx effect or source cannot be edited."));
    };
    if record.led_count == 0 || u16::from(record.first_led) + u16::from(record.led_count) > 90 {
        return Err(trf(
            "Keep LED controller {0} within LEDs 1 to 90.",
            &[&led.number()],
        ));
    }
    if record.colours[..lighting.colours()]
        .iter()
        .any(|c| c.hue >= 1536)
    {
        return Err(trf(
            "Check the colours on LED controller {0}.",
            &[&led.number()],
        ));
    }
    if let Lighting::Switch {
        thresholds,
        low,
        high,
        ..
    } = lighting
    {
        let values = &record.parameters[2..2 + thresholds];
        if values[0] < low
            || values[thresholds - 1] > high
            || values.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(trf(
                "Enter increasing thresholds from {0} to {1} on LED controller {2}.",
                &[&low, &high, &led.number()],
            ));
        }
    }
    Ok(())
}

pub fn preview(before: &Settings, changes: &[SettingChange]) -> Result<Preview, String> {
    let mut settings = before.clone();
    let mut seen = HashSet::new();
    let mut touched = [false; Fan::COUNT];
    let mut curves = [false; Fan::COUNT];
    let mut lights = [false; LedController::COUNT];
    let mut inputs = [false; 5];
    let mut low = false;
    for change in changes {
        let key = change.name.parse::<Setting>().map_err(|e| e.to_string())?;
        if !seen.insert(key) {
            return Err(tr("The same QUADRO setting was given twice."));
        }
        if !before.supports(key) {
            return Err(tr("This RGBpx effect or source cannot be edited."));
        }
        settings.set(key, change.value).map_err(|e| e.to_string())?;
        if change.value != before.get(key) {
            if let Some(fan) = key.controller_output() {
                touched[fan.index()] = true;
            }
            match key {
                Setting::StartupTemperature(fan)
                | Setting::CurveTemperature(fan, _)
                | Setting::CurvePower(fan, _) => curves[fan.index()] = true,
                Setting::TemperatureOffset(sensor) => inputs[sensor.index()] = true,
                Setting::FlowPulsesPerLitre | Setting::FlowCorrection => inputs[4] = true,
                Setting::Led(led, _) => lights[led.index()] = true,
                _ => {}
            }
            low |= pump_risk(key, change.value);
        }
    }
    for fan in Fan::all().filter(|fan| curves[fan.index()]) {
        low |= CurvePoint::all().any(|point| {
            let key = Setting::CurvePower(fan, point);
            pump_risk(key, settings.get(key))
        });
    }
    for led in LedController::all().filter(|led| lights[led.index()]) {
        check_led(&settings, led)?;
    }
    let mut outputs = Vec::new();
    let mut source_risks = Vec::new();
    for fan in Fan::all() {
        let mut controller = fan;
        let mut visited = [false; Fan::COUNT];
        let mut affected = false;
        let mut switched = false;
        loop {
            affected |= touched[controller.index()];
            if std::mem::replace(&mut visited[controller.index()], true) {
                if affected {
                    return Err(tr("Fans cannot follow each other in a loop."));
                }
                break;
            }
            let mode = Setting::Mode(controller);
            switched |= before.get(mode) != settings.get(mode);
            let Some(next) = Fan::new((settings.get(mode) - 3) as usize) else {
                break;
            };
            controller = next;
        }
        let mode = settings.get(Setting::Mode(controller));
        let calibrated = matches!(mode, 1 | 2)
            && inputs.get(settings.get(Setting::Source(controller)) as usize) == Some(&true);
        if !affected && !calibrated {
            continue;
        }
        outputs.push(fan);
        if settings.get(Setting::MinimumPower(fan)) > settings.get(Setting::MaximumPower(fan)) {
            return Err(trf(
                "Fan {0} has a minimum power above its maximum.",
                &[&fan.number()],
            ));
        }
        if mode > 2 {
            return Err(trf(
                "Choose a controller for fan {0}.",
                &[&controller.number()],
            ));
        }
        if mode != 0 && !matches!(settings.get(Setting::Source(controller)), 0..=20 | 0xffff) {
            return Err(trf("Select a source for fan {0}.", &[&controller.number()]));
        }
        if mode == 2 {
            let mut previous = None;
            for point in CurvePoint::all() {
                let temperature = settings.get(Setting::CurveTemperature(controller, point));
                if previous.is_some_and(|last| temperature < last) {
                    return Err(trf(
                        "No curve temperature for fan {0} may be lower than the previous one.",
                        &[&controller.number()],
                    ));
                }
                previous = Some(temperature);
            }
        }
        let source = Setting::Source(controller);
        let source_changed = matches!(mode, 1 | 2) && before.get(source) != settings.get(source);
        if switched || calibrated || source_changed {
            let risky = |setting| pump_risk(setting, settings.get(setting));
            let retained = risky(Setting::MinimumPower(fan))
                || risky(Setting::HoldMinimumPower(fan))
                || risky(Setting::MaximumPower(fan))
                || risky(Setting::FallbackPower(fan))
                || (mode == 0 && risky(Setting::PowerPreset(controller)))
                || (mode == 2
                    && CurvePoint::all().any(|p| risky(Setting::CurvePower(controller, p))));
            // Without a source an output runs at its fallback power.
            let removed = source_changed && settings.get(source) == 0xffff;
            low |= retained && (switched || calibrated || removed);
            if retained && source_changed {
                source_risks.push(fan);
            }
        }
    }
    Ok(Preview {
        settings,
        low,
        outputs,
        source_risks,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AquabusReview {
    pub from: u8,
    pub to: u8,
}

impl<'de> Deserialize<'de> for AquabusReview {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Review;

        impl<'de> serde::de::Visitor<'de> for Review {
            type Value = AquabusReview;

            fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
                out.write_str("an aquabus review with from and to addresses")
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Addresses {
                    from: u8,
                    to: u8,
                }
                let Addresses { from, to } =
                    Addresses::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(AquabusReview { from, to })
            }
        }
        deserializer.deserialize_map(Review)
    }
}

impl AquabusReview {
    pub fn change(&self) -> SettingChange {
        SettingChange {
            name: "aquabus.address".into(),
            value: i32::from(self.to),
        }
    }

    pub fn apply(&self, before: &Settings) -> Result<Settings, String> {
        if before.aquabus_address() != self.from {
            return Err(tr(
                "The QUADRO aquabus address changed. Read the settings again.",
            ));
        }
        if self.from == self.to {
            return Err(tr("The device already holds these values."));
        }
        before.with_aquabus_address(self.to).ok_or_else(|| {
            tr("The current and new QUADRO aquabus addresses must both be 28 or 29.")
        })
    }
}

pub fn checked_review(
    before: &Settings,
    changes: &[SettingChange],
    allow_low: bool,
    aquabus_review: Option<AquabusReview>,
) -> Result<Settings, String> {
    let Some(review) = aquabus_review else {
        let slot = SlotChange::parse(changes)
            .map(|slot| slot.apply(before))
            .or_else(|| EffectCopy::parse(changes).map(|copy| copy.apply(before)))
            .or_else(|| EffectSlot::parse(changes).map(|slot| slot.apply(before)));
        let Some(after) = slot else {
            return checked(before, changes, allow_low);
        };
        if allow_low {
            return Err(tr(
                "Review the LED controller separately from other settings.",
            ));
        }
        return after;
    };
    if allow_low || changes != [review.change()] {
        return Err(tr(
            "Review the QUADRO aquabus address separately from other settings.",
        ));
    }
    review.apply(before)
}

pub fn checked(
    before: &Settings,
    changes: &[SettingChange],
    allow_low: bool,
) -> Result<Settings, String> {
    let review = preview(before, changes)?;
    if review.low && !allow_low {
        return Err(tr(
            "These changes could stop a pump or run it below 20 %. Check the affected outputs.",
        ));
    }
    if review.settings == *before {
        return Err(tr("The device already holds these values."));
    }
    Ok(review.settings)
}

pub fn made_curve(
    fan: Fan,
    from: i32,
    to: i32,
    low: i32,
    high: i32,
    shape: i32,
) -> Result<Vec<(Setting, i32)>, String> {
    let (points, startup) = curve::made_to_the_hundredth(from, to, low, high, shape)?;
    let mut made: Vec<_> = CurvePoint::all()
        .zip(points)
        .flat_map(|(point, (temperature, power))| {
            [
                (Setting::CurveTemperature(fan, point), temperature),
                (Setting::CurvePower(fan, point), power),
            ]
        })
        .collect();
    made.push((Setting::StartupTemperature(fan), startup));
    Ok(made)
}

pub fn with_curve_temperature(
    settings: &Settings,
    fan: Fan,
    point: CurvePoint,
    temperature: i32,
) -> Result<Settings, String> {
    let points: Vec<_> = CurvePoint::all()
        .map(|p| {
            (
                settings.get(Setting::CurveTemperature(fan, p)),
                settings.get(Setting::CurvePower(fan, p)),
            )
        })
        .collect();
    let at = point.index();
    let moved = curve::with_point(&points, at, (temperature, points[at].1));
    let mut after = settings.clone();
    for (p, (temperature, power)) in CurvePoint::all().zip(moved) {
        for (setting, value) in [
            (Setting::CurveTemperature(fan, p), temperature),
            (Setting::CurvePower(fan, p), power),
        ] {
            after.set(setting, value).map_err(|e| e.to_string())?;
        }
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SingleColour};

    #[test]
    fn a_software_sensor_gets_the_recorded_code_and_places_of_its_unit() {
        let feed = |thousandths, offset_hundredths| Feed {
            sensor: 1,
            source: "x".into(),
            thousandths,
            offset_hundredths,
        };
        let sent = |feed: Feed, hundredths, unit| {
            feed.sent(hundredths, unit)
                .map(|value| (value.raw, value.code))
        };
        assert_eq!(sent(feed(2500, 100), 300, Unit::Celsius), Some((0x352, 3)));
        for (hundredths, unit, expected) in [
            (4200, Unit::Number, (42, 0)),
            (2345, Unit::Celsius, (2345, 3)),
            (-2345, Unit::Celsius, (-2345, 3)),
            (7700, Unit::Fahrenheit, (2500, 3)),
            (120_000, Unit::Rpm, (1200, 4)),
            (5050, Unit::Percent, (5050, 5)),
            (12_340, Unit::LitrePerHour, (1234, 6)),
            (200, Unit::LitrePerMinute, (1200, 6)),
            (1000, Unit::GallonPerHour, (378, 6)),
            (6599, Unit::Watt, (65, 7)),
            (12_340, Unit::MicrosiemensPerCentimetre, (1234, 8)),
        ] {
            assert_eq!(sent(feed(1000, 0), hundredths, unit), Some(expected));
            let (shown, places) = shown_as(expected.1).unwrap();
            assert_eq!(shown, values::held_unit(unit));
            assert_eq!(sent_as(unit), Some((expected.1, places)));
        }
        for unit in [Unit::Volt, Unit::Kelvin, Unit::Bar, Unit::Hertz] {
            assert_eq!(sent(feed(1000, 0), 100, unit), None, "{unit:?}");
        }
        assert_eq!(sent(feed(1000, 0), 3_276_700, Unit::Rpm), None);
        assert_eq!(
            sent(feed(1000, 0), 3_276_600, Unit::Rpm),
            Some((32766, 4)),
            "the highest value, one below the mark for no value"
        );
    }

    #[test]
    fn only_edited_name_slots_and_the_checksum_change() {
        use coldplate_proto::quadro::{NAMES_REPORT_ID, NAMES_REPORT_LEN};
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        bytes[2] = 3;
        bytes[3..8].copy_from_slice(b"Front");
        bytes[3 + 24 * 4] = 0xe0;
        bytes[3 + 24 * 17 + 9] = 0xff;
        seal_report(&mut bytes);
        let before = Names::from_report(&bytes).unwrap();
        let edit = |slot: &str, name: &str| NameChange {
            slot: slot.into(),
            name: name.into(),
        };
        let changes = [
            edit("fan1", ""),
            edit("sensor1", ""),
            edit("soft16", "12345678901234567890123"),
        ];
        let after = renamed(&before, &changes).unwrap();
        bytes[3..8].fill(0);
        let start = 3 + 24 * 39;
        bytes[start..start + 23].copy_from_slice(changes[2].name.as_bytes());
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        assert_eq!(
            renamed(&after, &name_changes(&after, &before)).unwrap(),
            before
        );
        for rejected in [
            vec![edit("fan5", "Rear")],
            vec![edit("strip", "é")],
            vec![edit("flow", "bad\nname")],
            vec![edit("fan1", "Front")],
            vec![edit("led8", "123456789012345678901234")],
            vec![edit("sensor2", "In"), edit("sensor2", "Out")],
        ] {
            assert!(renamed(&before, &rejected).is_err());
        }
    }

    fn settings() -> Settings {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 3;
        bytes[3] = 29;
        bytes[512] = 0xa5;
        seal_report(&mut bytes);
        let mut before = Settings::from_report(&bytes).unwrap();
        for fan in Fan::all() {
            before.set(Setting::MaximumPower(fan), 10000).unwrap();
            before.set(Setting::PowerPreset(fan), 5000).unwrap();
        }
        before
    }

    fn change(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.into(),
            value,
        }
    }

    fn rgbpx() -> Settings {
        let mut bytes = settings().as_report().to_vec();
        bytes[0x18a..0x18d].copy_from_slice(&[218, 0x41, 0xa5]);
        bytes[0x18e..0x193].copy_from_slice(&[0, 30, 0x12, 0x80, 0x10]);
        bytes[0x197..0x19b].copy_from_slice(&[0, 20, 0, 70]);
        bytes[0x1a4] = 2;
        bytes[0x1a8] = 35;
        bytes[0x1aa] = 45;
        bytes[0x1d6] = 0xfe;
        bytes[0x378..0x37b].copy_from_slice(&[30, 15, 1]);
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn empty_last_slot() -> Settings {
        let mut bytes = rgbpx().as_report().to_vec();
        bytes[0x377..0x3bd].fill(0);
        bytes[0x377..0x38d].copy_from_slice(&[
            0, 0, 1, 0, 0, 0, 255, 255, 10, 15, 0, 0, 0, 100, 1, 100, 0, 0, 0, 100, 0, 100,
        ]);
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn add_last_led() -> Vec<SettingChange> {
        vec![
            change("rgbpx.led8.single-colour", 1),
            change("rgbpx.led8.first-led", 89),
            change("rgbpx.led8.led-count", 1),
            change("rgbpx.led8.colour1.hue", 1535),
            change("rgbpx.led8.colour1.saturation", 242),
            change("rgbpx.led8.colour1.value", 128),
        ]
    }

    #[test]
    fn adding_and_removing_a_single_colour_restore_every_byte() {
        let device = Target {
            serial: "demo".into(),
            firmware: 1033,
            profile: Some(1),
            demo: true,
        };
        let empty = empty_last_slot();
        let add = add_last_led();
        let remove = [change("rgbpx.led8.single-colour", 0)];
        let active = checked_review(&empty, &add, false, None).unwrap();
        let mut bytes = empty.as_report().to_vec();
        bytes[0x378..0x37b].copy_from_slice(&[89, 1, 1]);
        bytes[0x385..0x387].copy_from_slice(&[0, 255]);
        bytes[0x38c] = 255;
        bytes[0x3a5..0x3a9].copy_from_slice(&[5, 255, 242, 128]);
        seal_report(&mut bytes);
        assert_eq!(active.as_report(), bytes);
        assert_eq!(
            checked_review(&active, &remove, false, None).unwrap(),
            empty
        );
        assert!(checked_review(&active, &add, false, None).is_err());
        assert!(checked_review(&empty, &remove, false, None).is_err());
        for (from, to, edits) in [
            (&empty, &active, add.as_slice()),
            (&active, &empty, &remove),
        ] {
            let backup = device.backup(to).unwrap();
            let restore = device.restore(&backup, from).unwrap();
            assert_eq!(restore.settings, *from);
            assert!(restore.skipped > 0);
            assert_eq!(device.previous_slot(&backup, from).as_ref(), Some(to));
            assert_eq!(SlotChange::between(from, to).unwrap().changes(), edits);
            let mut other = device.clone();
            other.profile = Some(2);
            assert!(other.previous_slot(&backup, from).is_none());
            let mut changed = from.clone();
            changed.set(Setting::LedBrightness, 42).unwrap();
            assert!(device.previous_slot(&backup, &changed).is_none());
        }
    }

    #[test]
    fn duplicating_a_single_colour_copies_the_exact_range_and_hsv_and_undoes_cleanly() {
        let empty = empty_last_slot();
        let active = checked_review(&empty, &add_last_led(), false, None).unwrap();
        let mut bytes = active.as_report().to_vec();
        bytes[0x1d3..0x219].copy_from_slice(&empty.as_report()[0x377..0x3bd]);
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let source = LedController::from_number(8).unwrap();
        let target = LedController::from_number(2).unwrap();
        let copy = SlotChange::duplicate(&before, source, target).unwrap();
        let after = checked_review(&before, &copy.changes(), false, None).unwrap();
        bytes.copy_within(0x377..0x3bd, 0x1d3);
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        assert_eq!(SlotChange::between(&before, &after), Some(copy));
        let undo = SlotChange::between(&after, &before).unwrap();
        assert_eq!(
            checked_review(&after, &undo.changes(), false, None).unwrap(),
            before
        );

        let switch = LedController::from_number(1).unwrap();
        assert!(SlotChange::duplicate(&before, switch, target).is_err());
        assert!(SlotChange::duplicate(&before, source, switch).is_err());
        assert!(SlotChange::duplicate(&before, source, source).is_err());
        assert!(SlotChange::duplicate(&after, source, target).is_err());
        for offset in [0x1d3 + 50, 0x377 + 50, 0x377 + 2] {
            let mut hidden = before.as_report().to_vec();
            hidden[offset] ^= 2;
            seal_report(&mut hidden);
            let changed = Settings::from_report(&hidden).unwrap();
            assert!(SlotChange::duplicate(&changed, source, target).is_err());
        }
    }

    #[test]
    fn a_slot_change_refuses_hidden_data_other_effects_and_mixed_edits() {
        let empty = empty_last_slot();
        let add = add_last_led();
        let active = checked_review(&empty, &add, false, None).unwrap();
        let remove = [change("rgbpx.led8.single-colour", 0)];
        for (from, edits) in [(&empty, add.as_slice()), (&active, &remove)] {
            for offset in [0, 3, 4, 6, 14, 15, 21, 22, 50, 69] {
                let mut bytes = from.as_report().to_vec();
                bytes[0x377 + offset] ^= 0x12;
                seal_report(&mut bytes);
                let changed = Settings::from_report(&bytes).unwrap();
                assert!(checked_review(&changed, edits, false, None).is_err());
            }
            assert!(checked_review(from, edits, true, None).is_err());
            assert!(
                checked_review(from, edits, false, Some(AquabusReview { from: 29, to: 28 }))
                    .is_err()
            );
            let mut mixed = edits.to_vec();
            mixed.push(change("fan1.power", 6000));
            assert!(checked_review(from, &mixed, false, None).is_err());
        }
        for (field, value) in [
            (0, 0),
            (1, -1),
            (1, 90),
            (2, 0),
            (2, 2),
            (3, 1536),
            (4, 256),
            (5, -1),
        ] {
            let mut bad = add.clone();
            bad[field].value = value;
            assert!(checked_review(&empty, &bad, false, None).is_err());
        }
        let mut other = add.clone();
        other[2].name = "rgbpx.led7.led-count".into();
        assert!(checked_review(&empty, &other, false, None).is_err());
        assert!(checked_review(&empty, &add[0..5], false, None).is_err());
    }

    fn copy_of(led: usize, from: i32, first: i32, count: i32) -> Vec<SettingChange> {
        vec![
            change(&format!("rgbpx.led{led}.copy-of"), from),
            change(&format!("rgbpx.led{led}.first-led"), first),
            change(&format!("rgbpx.led{led}.led-count"), count),
        ]
    }

    #[test]
    fn a_copied_switch_keeps_every_byte_but_its_range_and_either_twin_can_go() {
        let before = empty_last_slot();
        let switch = LedController::from_number(1).unwrap();
        let target = LedController::from_number(8).unwrap();
        let copy = EffectCopy::duplicate(&before, switch, target).unwrap();
        assert_eq!(copy.changes(), copy_of(8, 1, 0, 30));
        let moved = copy_of(8, 1, 60, 30);
        let after = checked_review(&before, &moved, false, None).unwrap();
        let mut bytes = before.as_report().to_vec();
        bytes.copy_within(0x18d..0x1d3, 0x377);
        bytes[0x378] = 60;
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        assert_eq!(after.twin(target), Some(switch));
        assert!(SlotChange::between(&before, &after).is_none());
        assert_eq!(
            EffectCopy::between(&before, &after).unwrap().changes(),
            moved
        );
        let undo = EffectCopy::between(&after, &before).unwrap();
        assert_eq!(undo.changes(), [change("rgbpx.led8.copy-of", 0)]);
        assert_eq!(
            checked_review(&after, &undo.changes(), false, None).unwrap(),
            before
        );
        let original = [change("rgbpx.led1.copy-of", 0)];
        let kept = checked_review(&after, &original, false, None).unwrap();
        let back = EffectCopy::between(&kept, &after).unwrap();
        assert_eq!(back.changes(), copy_of(1, 8, 0, 30));
        assert_eq!(
            checked_review(&kept, &back.changes(), false, None).unwrap(),
            after
        );

        for (from, edits) in [
            (&before, original.to_vec()),
            (&before, copy_of(8, 8, 0, 30)),
            (&before, copy_of(8, 2, 0, 30)),
            (&before, copy_of(2, 1, 0, 30)),
            (&before, copy_of(8, 1, 61, 30)),
            (&before, copy_of(8, 1, 0, 0)),
            (&before, copy_of(8, 9, 0, 30)),
            (&before, copy_of(8, 1, 0, 30)[..1].to_vec()),
            (&after, moved.clone()),
            (&after, vec![change("rgbpx.led8.copy-of", 1)]),
            (&after, vec![change("rgbpx.led08.copy-of", 0)]),
        ] {
            assert!(
                checked_review(from, &edits, false, None).is_err(),
                "{edits:?}"
            );
        }
        let mut swapped = moved.clone();
        swapped.swap(1, 2);
        let mut elsewhere = moved.clone();
        elsewhere[2].name = "rgbpx.led7.led-count".into();
        let mut mixed = moved.clone();
        mixed.push(change("fan1.power", 6000));
        for edits in [swapped, elsewhere, mixed] {
            assert!(checked_review(&before, &edits, false, None).is_err());
        }
        assert!(checked_review(&before, &moved, true, None).is_err());
        assert!(
            checked_review(
                &before,
                &moved,
                false,
                Some(AquabusReview { from: 29, to: 28 })
            )
            .is_err()
        );
        for offset in [0, 3, 4, 8, 22, 50, 69] {
            let mut bytes = after.as_report().to_vec();
            bytes[0x377 + offset] ^= 0x10;
            seal_report(&mut bytes);
            let changed = Settings::from_report(&bytes).unwrap();
            assert!(EffectCopy::between(&changed, &before).is_none());
            assert!(checked_review(&changed, &undo.changes(), false, None).is_err());
            assert!(checked_review(&changed, &original, false, None).is_err());
        }
    }

    #[test]
    fn removing_an_effect_needs_a_usable_copy_for_undo() {
        let initial = empty_last_slot();
        let copied = checked_review(&initial, &copy_of(8, 1, 80, 10), false, None).unwrap();
        let remove = [change("rgbpx.led1.copy-of", 0)];
        let original = LedController::from_number(1).unwrap();
        let last = LedController::from_number(8).unwrap();
        for range in [[85, 10], [0, 0], [255, 255]] {
            let mut bytes = copied.as_report().to_vec();
            bytes[0x378..0x37a].copy_from_slice(&range);
            seal_report(&mut bytes);
            let broken = Settings::from_report(&bytes).unwrap();
            assert!(checked_review(&broken, &remove, false, None).is_err());
            assert!(broken.twin(original).is_none());
            assert!(broken.without_copy(original).is_none());
        }

        let mut bytes = copied.as_report().to_vec();
        bytes.copy_within(0x18d..0x1d3, 0x1d3);
        bytes[0x1d5] = 0;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        assert_eq!(before.twin(original), Some(last));
        let cleared = checked_review(&before, &remove, false, None).unwrap();
        let recovered = EffectCopy::between(&cleared, &before).unwrap();
        assert_eq!(recovered.changes(), copy_of(1, 8, 0, 30));
        assert_eq!(recovered.apply(&cleared).unwrap(), before);
    }

    #[test]
    fn service_copies_can_reverse_an_effect_copy_or_removal_but_json_keeps_the_current_effect() {
        let target = Target {
            serial: "demo".into(),
            firmware: 1033,
            profile: Some(1),
            demo: true,
        };
        let empty = empty_last_slot();
        let copied = checked_review(&empty, &copy_of(8, 1, 80, 10), false, None).unwrap();
        let removed =
            checked_review(&copied, &[change("rgbpx.led1.copy-of", 0)], false, None).unwrap();
        for (current, previous) in [(&copied, &empty), (&removed, &copied)] {
            let saved = target.backup(previous).unwrap();
            let restore = target.restore(&saved, current).unwrap();
            assert_eq!(restore.settings, *current);
            assert!(restore.skipped > 0);
            let kept = |l| (l, current.led(l), previous.led(l));
            let differ = LedController::all().filter(|&l| kept(l).1 != kept(l).2);
            assert_eq!(restore.lighting, differ.map(kept).collect::<Vec<_>>());
            assert_eq!((restore.unknown, restore.address), (0, None));
            let undo = target.previous_slot(&saved, current).unwrap();
            assert_eq!(undo, *previous);
            let edits = EffectCopy::between(current, &undo).unwrap().changes();
            assert_eq!(
                checked_review(current, &edits, false, None).unwrap(),
                *previous
            );
            let mut other = target.clone();
            other.profile = Some(2);
            assert!(other.previous_slot(&saved, current).is_none());
            let mut changed = current.clone();
            changed.set(Setting::LedBrightness, 42).unwrap();
            assert!(target.previous_slot(&saved, &changed).is_none());
        }
    }

    #[test]
    fn a_recorded_scanner_copies_to_the_end_of_the_strip_and_back() {
        let mut bytes = empty_last_slot().as_report().to_vec();
        let scanner = &mut bytes[0x1d3..0x219];
        scanner.fill(0);
        scanner[..28].copy_from_slice(&[
            0, 15, 15, 8, 0, 0, 255, 255, 15, 25, 0, 0, 3, 232, 1, 100, 0, 0, 3, 232, 1, 255, 0,
            25, 0, 40, 0, 20,
        ]);
        scanner[46..].copy_from_slice(&[
            0, 0, 0, 15, 3, 231, 255, 255, 0, 254, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0,
            255, 255,
        ]);
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let source = LedController::from_number(2).unwrap();
        let target = LedController::from_number(8).unwrap();
        assert_eq!(Lighting::of(&before.led(source)), Some(Lighting::Scanner));
        let copy = EffectCopy::duplicate(&before, source, target).unwrap();
        assert_eq!(copy.changes(), copy_of(8, 2, 15, 15));
        let after = checked_review(&before, &copy_of(8, 2, 75, 15), false, None).unwrap();
        bytes.copy_within(0x1d3..0x219, 0x377);
        bytes[0x378] = 75;
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        let undo = EffectCopy::between(&after, &before).unwrap();
        assert_eq!(
            checked_review(&after, &undo.changes(), false, None).unwrap(),
            before
        );
        assert!(checked_review(&before, &copy_of(8, 2, 76, 15), false, None).is_err());
        assert!(EffectCopy::duplicate(&after, source, target).is_err());
        let single = empty_last_slot();
        let mut colour = single.as_report().to_vec();
        colour[0x1d3..0x219].copy_from_slice(&SingleColour::empty_slot().to_bytes());
        seal_report(&mut colour);
        let colour = checked_review(
            &Settings::from_report(&colour).unwrap(),
            &[
                change("rgbpx.led2.single-colour", 1),
                change("rgbpx.led2.first-led", 0),
                change("rgbpx.led2.led-count", 5),
                change("rgbpx.led2.colour1.hue", 10),
                change("rgbpx.led2.colour1.saturation", 255),
                change("rgbpx.led2.colour1.value", 255),
            ],
            false,
            None,
        )
        .unwrap();
        assert!(EffectCopy::duplicate(&colour, source, target).is_err());
        assert!(checked_review(&colour, &copy_of(8, 2, 0, 5), false, None).is_err());
    }

    #[test]
    fn lighting_writes_only_the_active_fields_and_leaves_other_flag_bits_intact() {
        let before = rgbpx();
        let edits = [
            change("rgbpx.strips", 0),
            change("rgbpx.brightness", 77),
            change("rgbpx.led1.first-led", 60),
            change("rgbpx.led1.source", 3),
            change("rgbpx.led1.fade", 1),
            change("rgbpx.led1.blink", 1),
            change("rgbpx.led1.brightness-by-source", 1),
            change("rgbpx.led1.threshold2", 51),
            change("rgbpx.led1.colour3.hue", 1023),
            change("rgbpx.led1.colour3.saturation", 240),
            change("rgbpx.led1.colour3.value", 35),
            change("rgbpx.led8.led-count", 10),
            change("rgbpx.led8.colour1.hue", 511),
        ];
        let after = checked(&before, &edits, false).unwrap();
        let mut expected = before.as_report().to_vec();
        expected[0x18a] = 77;
        expected[0x18c] = 0xa7;
        expected[0x18e] = 60;
        expected[0x191..0x195].copy_from_slice(&[0xc0, 0x13, 0, 3]);
        expected[0x1aa] = 51;
        expected[0x1c3..0x1c7].copy_from_slice(&[3, 255, 240, 35]);
        expected[0x379] = 10;
        expected[0x3a5..0x3a7].copy_from_slice(&[1, 255]);
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        assert!(before.unexplained_differences(&after).is_empty());
        assert_eq!(
            checked(&after, &changes(&after, &before), false).unwrap(),
            before
        );
    }

    #[test]
    fn lighting_rejects_bad_ranges_unknown_effects_and_unused_colours_even_with_force() {
        let before = rgbpx();
        for (field, value) in [
            ("strips", 2),
            ("brightness", 256),
            ("led1.first-led", 61),
            ("led1.led-count", 0),
            ("led1.threshold1", 19),
            ("led1.threshold2", 35),
            ("led1.threshold3", 55),
            ("led1.source", 4),
            ("led1.colour1.hue", 1536),
            ("led1.colour4.value", 220),
            ("led2.first-led", 5),
            ("led3.fade", 1),
            ("led8.colour2.hue", 40),
            ("led8.source", 3),
        ] {
            assert!(
                checked(&before, &[change(&format!("rgbpx.{field}"), value)], true).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn a_scanner_move_and_recolour_must_fit_together_and_undo_exactly() {
        let mut bytes = rgbpx().as_report().to_vec();
        let start = 0x1d3;
        let slot = &mut bytes[start..start + 70];
        slot.fill(0);
        slot[..28].copy_from_slice(&[
            0, 15, 15, 8, 0, 0, 255, 255, 15, 25, 0, 0, 3, 232, 1, 255, 0, 0, 3, 232, 1, 255, 0,
            25, 0, 40, 0, 20,
        ]);
        slot[46..].as_chunks_mut::<4>().0.fill([0, 0, 255, 255]);
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let batch = [
            change("rgbpx.led2.first-led", 88),
            change("rgbpx.led2.speed", 15),
            change("rgbpx.led2.led-count", 2),
            change("rgbpx.led2.colour3.hue", 1021),
        ];
        assert!(checked(&before, &batch[..2], true).is_err());
        let after = checked(&before, &batch, false).unwrap();
        assert!(changes_animation(&before, &after));
        assert_eq!(
            checked(&after, &changes(&after, &before), false).unwrap(),
            before
        );
        let target = Target {
            serial: "00000-00001".into(),
            firmware: 1028,
            profile: Some(1),
            demo: true,
        };
        let backup = target.backup(&after).unwrap();
        assert_eq!(target.restore(&backup, &before).unwrap().settings, after);
        bytes[start + 15] = 100;
        seal_report(&mut bytes);
        let different = Settings::from_report(&bytes).unwrap();
        let restored = target.restore(&backup, &different).unwrap();
        assert!(restored.skipped > 0);
        assert_eq!(restored.settings, different);
    }

    #[test]
    fn a_backup_restores_lighting_only_for_matching_effects_and_sensor_ranges() {
        let before = rgbpx();
        let target = Target {
            serial: "00000-00001".into(),
            firmware: 1033,
            profile: Some(1),
            demo: true,
        };
        let mut saved = before.as_report().to_vec();
        saved[0x18c] ^= 0x82;
        saved[0x1a8] = 41;
        saved[0x1d4] = 3;
        saved[0x37a] = 2;
        saved[0x3a6] = 97;
        let restore = |bytes: &mut [u8]| {
            seal_report(bytes);
            let backup = target
                .backup(&Settings::from_report(bytes).unwrap())
                .unwrap();
            target.restore(&backup, &before)
        };
        let restored = restore(&mut saved).unwrap();
        assert_eq!(restored.skipped, 4);
        let strip = change("rgbpx.strips", 0);
        let threshold = change("rgbpx.led1.threshold1", 41);
        assert_eq!(
            restored.settings,
            checked(&before, &[strip.clone(), threshold], false).unwrap()
        );
        saved[0x1a8] = 52;
        assert!(restore(&mut saved).is_err());
        saved[0x19a] = 90;
        assert_eq!(
            restore(&mut saved).unwrap().settings,
            checked(&before, &[strip], false).unwrap()
        );
    }

    #[test]
    fn calibrating_an_input_checks_every_output_that_uses_it() {
        let before = checked(
            &settings(),
            &[
                change("fan2.mode", 1),
                change("fan2.source", 0),
                change("fan3.mode", 4),
                change("fan4.mode", 1),
                change("fan4.source", 4),
            ],
            true,
        )
        .unwrap();
        let offset = [change("sensor1.offset", -1500)];
        let review = preview(&before, &offset).unwrap();
        assert_eq!(
            review
                .outputs
                .iter()
                .map(|f| f.number())
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert!(checked(&before, &offset, false).is_err());
        let adjusted = checked(&before, &offset, true).unwrap();
        assert_eq!(adjusted.get("sensor1.offset".parse().unwrap()), -1500);
        let flow = preview(
            &before,
            &[
                change("flow.correction", 1000),
                change("flow.pulses-per-litre", 144),
            ],
        )
        .unwrap();
        assert_eq!(
            flow.outputs.iter().map(|f| f.number()).collect::<Vec<_>>(),
            [4]
        );
        assert_eq!(flow.settings.get(Setting::FlowCorrection), 1000);
        for (field, value) in [
            ("flow.correction", -1001),
            ("flow.correction", 1001),
            ("sensor1.offset", 1501),
            ("flow.pulses-per-litre", 9),
        ] {
            assert!(checked(&before, &[change(field, value)], true).is_err());
        }
    }

    #[test]
    fn only_a_review_matching_one_address_change_can_move_the_quadro() {
        let before = settings();
        let review = AquabusReview { from: 29, to: 28 };
        assert_eq!(
            serde_json::from_str::<AquabusReview>(r#"{"from":29,"to":28}"#).unwrap(),
            review
        );
        for invalid in [
            r#"[29,28]"#,
            r#"{"from":29,"from":28,"to":28}"#,
            r#"{"from":29,"to":28,"extra":0}"#,
        ] {
            assert!(serde_json::from_str::<AquabusReview>(invalid).is_err());
        }
        let edit = review.change();
        let fan = change("fan1.power", 5600);
        let address = std::slice::from_ref(&edit);
        let after = checked_review(&before, address, false, Some(review)).unwrap();
        assert_eq!(after.aquabus_address(), 28);
        assert!(changes(&before, &after).is_empty());
        assert!(preview(&before, address).is_err());
        assert!(checked_review(&before, address, false, None).is_err());
        assert!(checked_review(&before, address, true, Some(review)).is_err());
        assert!(checked_review(&after, address, false, Some(review)).is_err());
        for edits in [
            vec![],
            vec![edit.clone(), edit.clone()],
            vec![edit, fan.clone()],
            vec![fan],
            vec![change("aquabus.address", 29)],
            vec![change("aquabus.address", 284)],
        ] {
            assert!(checked_review(&before, &edits, false, Some(review)).is_err());
        }
    }

    #[test]
    fn only_an_exact_address_undo_can_use_the_previous_copy() {
        let device = Target {
            serial: "demo".into(),
            firmware: 1034,
            profile: Some(1),
            demo: true,
        };
        let before = settings();
        let after = before.with_aquabus_address(28).unwrap();
        let bytes = device.backup(&before).unwrap();
        assert_eq!(device.restore(&bytes, &after).unwrap().settings, after);
        assert_eq!(
            device.previous_address(&bytes, &after),
            Some(before.clone())
        );
        assert!(device.previous_address(&bytes, &before).is_none());
        let mut other = device.clone();
        other.profile = Some(2);
        assert!(other.previous_address(&bytes, &after).is_none());
        assert_eq!(other.backup_profile(&bytes), Some(1));
        assert!(other.restore(&bytes, &after).is_err());
        other.serial = "peer".into();
        assert_eq!(other.backup_profile(&bytes), None);
        let mut different = after.as_report().to_vec();
        different[512] ^= 1;
        seal_report(&mut different);
        let different = Settings::from_report(&different).unwrap();
        assert!(device.previous_address(&bytes, &different).is_none());
        let edited = checked(&after, &[change("fan1.power", 5600)], false).unwrap();
        assert!(device.previous_address(&bytes, &edited).is_none());
        let mut damaged: Backup = serde_json::from_slice(&bytes).unwrap();
        damaged.settings.replace_range(8..10, "ff");
        let damaged = serde_json::to_vec(&damaged).unwrap();
        assert!(device.previous_address(&damaged, &after).is_none());
    }

    #[test]
    fn restoring_a_backup_keeps_the_bus_and_unknown_bits_and_requires_the_same_controller() {
        let device = Target {
            serial: "demo".into(),
            firmware: 1034,
            profile: Some(1),
            demo: true,
        };
        let before = settings();
        let mut bytes = before.as_report().to_vec();
        bytes[3] = 28;
        bytes[512] = 7;
        seal_report(&mut bytes);
        let mut saved = Settings::from_report(&bytes).unwrap();
        saved.set(Setting::FlowCorrection, -1000).unwrap();
        saved.set("fan1.power".parse().unwrap(), 1250).unwrap();
        let file = device.backup(&saved).unwrap();
        let restored = device.restore(&file, &before).unwrap();
        assert_eq!(restored.skipped, 1);
        assert_eq!((restored.address, restored.unknown), (Some((29, 28)), 0));
        assert!(restored.lighting.iter().map(|kept| kept.0.number()).eq([2]));
        assert_eq!(restored.settings.aquabus_address(), 29);
        assert_eq!(restored.settings.as_report()[512], 0xa5);
        assert_eq!(restored.settings.get(Setting::FlowCorrection), -1000);
        let edits = changes(&before, &restored.settings);
        assert!(checked(&before, &edits, false).is_err());
        assert_eq!(checked(&before, &edits, true).unwrap(), restored.settings);
        for other in [
            Target {
                serial: "another".into(),
                ..device.clone()
            },
            Target {
                profile: None,
                ..device.clone()
            },
            Target {
                firmware: 1028,
                ..device.clone()
            },
            Target {
                demo: false,
                ..device.clone()
            },
        ] {
            assert!(other.restore(&file, &before).is_err());
        }
        let mut changed: Backup = serde_json::from_slice(&file).unwrap();
        changed.settings.replace_range(0..2, "04");
        assert!(
            device
                .restore(&serde_json::to_vec(&changed).unwrap(), &before)
                .is_err()
        );
        bytes[8..10].copy_from_slice(&1001_i16.to_be_bytes());
        seal_report(&mut bytes);
        let invalid = Settings::from_report(&bytes).unwrap();
        assert!(!invalid.refused_changes(&before).is_empty());
        assert!(
            device
                .restore(&device.backup(&invalid).unwrap(), &before)
                .is_err()
        );
    }

    #[test]
    fn values_that_could_stop_a_pump_are_low() {
        let mut before = settings();
        for fan in Fan::all() {
            before.set(Setting::MinimumPower(fan), 3000).unwrap();
            before.set(Setting::HoldMinimumPower(fan), 1).unwrap();
            before.set(Setting::FallbackPower(fan), 5000).unwrap();
            for point in CurvePoint::all() {
                before.set(Setting::CurvePower(fan, point), 5000).unwrap();
            }
        }
        let second = Setting::MinimumPower(Fan::new(1).unwrap());
        before.set(second, 1000).unwrap();
        for (changes, low) in [
            (&[("fan1.minimum-power", 1999)][..], true),
            (&[("fan2.maximum-power", 1000)], true),
            (&[("fan3.fallback-power", 0)], true),
            (&[("fan4.power", 500)], true),
            (&[("fan4.power", 3000), ("fan4.curve16.power", 1500)], true),
            (&[("fan1.hold-minimum-power", 0)], true),
            (
                &[("fan1.minimum-power", 2000), ("fan1.curve1.power", 2000)],
                false,
            ),
        ] {
            let edits: Vec<_> = changes
                .iter()
                .map(|&(name, raw)| change(name, raw))
                .collect();
            assert_eq!(preview(&before, &edits).unwrap().low, low, "{changes:?}");
            assert_eq!(checked(&before, &edits, false).is_err(), low, "{changes:?}");
            assert!(checked(&before, &edits, true).is_ok(), "{changes:?}");
        }
    }

    #[test]
    fn a_change_that_can_stop_a_pump_needs_confirmation_even_through_a_follower() {
        let before = settings();
        let link = change("fan2.mode", 3);
        assert!(checked(&before, std::slice::from_ref(&link), false).is_err());
        let linked = checked(&before, &[link], true).unwrap();
        let low = change("fan1.power", 1999);
        let review = preview(&linked, std::slice::from_ref(&low)).unwrap();
        assert!(review.low);
        assert_eq!(
            review
                .outputs
                .iter()
                .map(|f| f.number())
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(checked(&linked, &[low], false).is_err());
        assert!(checked(&linked, &[change("fan1.mode", 4)], true).is_err());
    }

    #[test]
    fn changing_the_source_shows_retained_risks_without_requiring_force() {
        let fan = Fan::from_number(1).unwrap();
        let follower = Fan::from_number(2).unwrap();
        let mut before = settings();
        for output in [fan, follower] {
            before.set(Setting::MinimumPower(output), 2000).unwrap();
            before.set(Setting::HoldMinimumPower(output), 1).unwrap();
            before.set(Setting::FallbackPower(output), 2000).unwrap();
        }
        before.set(Setting::Mode(fan), 2).unwrap();
        before.set(Setting::Mode(follower), 3).unwrap();
        before.set(Setting::PowerPreset(fan), 1500).unwrap();
        for (key, value) in made_curve(fan, 2500, 4000, 2000, 10000, 0).unwrap() {
            before.set(key, value).unwrap();
        }
        let source = [change("fan1.source", 2)];
        let risks = |before: &Settings| {
            let review = preview(before, &source).unwrap();
            assert_eq!(review.outputs, [fan, follower]);
            assert_eq!(checked(before, &source, false).unwrap(), review.settings);
            review.source_risks
        };
        assert!(risks(&before).is_empty());
        let point = Setting::CurvePower(fan, CurvePoint::from_number(1).unwrap());
        before.set(point, 1999).unwrap();
        assert_eq!(risks(&before), [fan, follower]);
        before.set(Setting::Mode(fan), 1).unwrap();
        assert!(risks(&before).is_empty());
        before.set(Setting::FallbackPower(follower), 1999).unwrap();
        assert_eq!(risks(&before), [follower]);
        before.set(Setting::Mode(fan), 0).unwrap();
        assert!(risks(&before).is_empty());
    }

    #[test]
    fn even_with_low_power_allowed_bad_limits_sources_and_curves_are_refused() {
        let before = settings();
        for changes in [
            vec![change("fan1.mode", 3)],
            vec![change("fan3.mode", 1), change("fan3.source", 21)],
            vec![
                change("fan2.curve2.temperature", 1999),
                change("fan2.mode", 2),
            ],
            vec![
                change("fan1.maximum-power", 5000),
                change("fan1.minimum-power", 6000),
            ],
            vec![change("fan4.power", 10001)],
            vec![change("fan2.power", 0), change("fan2.power", 3000)],
        ] {
            assert!(checked(&before, &changes, true).is_err());
        }
    }

    fn words(values: &[i32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|&value| (value as i16).to_be_bytes())
            .collect()
    }

    fn with_bytes(before: &Settings, bytes: &[(usize, Vec<u8>)]) -> Vec<u8> {
        let mut report = before.as_report().to_vec();
        for (at, bytes) in bytes {
            report[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        seal_report(&mut report);
        report
    }

    #[test]
    fn a_fan_without_a_source_takes_a_target_or_curve_and_further_changes() {
        let fan = Fan::from_number(1).unwrap();
        let mut before = settings();
        for (setting, value) in [
            (Setting::Source(fan), 65535),
            (Setting::MinimumPower(fan), 2000),
            (Setting::HoldMinimumPower(fan), 1),
            (Setting::FallbackPower(fan), 2000),
        ] {
            before.set(setting, value).unwrap();
        }
        for (point, at) in CurvePoint::all().zip(0..) {
            before
                .set(Setting::CurveTemperature(fan, point), 2000 + 100 * at)
                .unwrap();
            before.set(Setting::CurvePower(fan, point), 5000).unwrap();
        }
        let target = checked(&before, &[change("fan1.mode", 1)], false).unwrap();
        assert_eq!(target.as_report(), with_bytes(&before, &[(0x36, vec![1])]));
        let curve = checked(&target, &[change("fan1.mode", 2)], false).unwrap();
        assert_eq!(curve.as_report(), with_bytes(&target, &[(0x36, vec![2])]));
        for (after, before) in [(&target, &before), (&curve, &target)] {
            let undone = checked(after, &changes(after, before), false).unwrap();
            assert_eq!(undone, *before);
        }
        assert!(checked(&curve, &[change("fan1.curve1.power", 6000)], false).is_ok());
        assert!(checked(&curve, &[change("fan2.mode", 3)], true).is_ok());
        assert_eq!(
            checked(&curve, &changes(&curve, &before), false).unwrap(),
            before
        );

        before.set(Setting::FallbackPower(fan), 1999).unwrap();
        assert!(checked(&before, &[change("fan1.mode", 1)], false).is_err());
    }

    #[test]
    fn taking_the_source_away_is_low_where_the_fallback_could_stop_a_pump() {
        let fan = Fan::from_number(1).unwrap();
        let follower = Fan::from_number(2).unwrap();
        let mut before = settings();
        for output in [fan, follower] {
            before.set(Setting::MinimumPower(output), 2000).unwrap();
            before.set(Setting::HoldMinimumPower(output), 1).unwrap();
            before.set(Setting::FallbackPower(output), 2000).unwrap();
        }
        before.set(Setting::Source(fan), 0).unwrap();
        before.set(Setting::Mode(fan), 1).unwrap();
        before.set(Setting::Mode(follower), 3).unwrap();
        let none = [change("fan1.source", 65535)];
        assert!(checked(&before, &none, false).is_ok());
        for output in [fan, follower] {
            let mut before = before.clone();
            before.set(Setting::FallbackPower(output), 0).unwrap();
            let review = preview(&before, &none).unwrap();
            assert!(review.low);
            assert_eq!(review.source_risks, [output]);
            assert!(checked(&before, &none, false).is_err());
            assert!(checked(&before, &none, true).is_ok());
            assert!(checked(&before, &[change("fan1.source", 1)], false).is_ok());
        }
    }

    #[test]
    fn automatic_curves_write_the_recorded_bytes_and_undo_exactly() {
        let fan = Fan::from_number(1).unwrap();
        let mut before = settings();
        before.set(Setting::Mode(fan), 2).unwrap();
        before.set(Setting::Source(fan), 0).unwrap();
        let write = |before: &Settings, curve: Vec<(Setting, i32)>, at, hex: &str| {
            let changes: Vec<_> = curve
                .into_iter()
                .map(|(setting, value)| change(&setting.to_string(), value))
                .collect();
            let after = checked(before, &changes, true).unwrap();
            let recorded = crate::hex::decode(hex).unwrap();
            assert_eq!(after.as_report()[at..at + recorded.len()], recorded);
            let undone = checked(&after, &super::changes(&after, before), true).unwrap();
            assert_eq!(undone, *before);
            after
        };
        write(
            &before,
            made_curve(fan, 2500, 4500, 0, 10_000, 0).unwrap(),
            0x49,
            "0a8709c40a460ac80b4a0bcc0c4e0ccf0d520dd40e560ed80f590fdc105e10e01162\
             0000029a053507d00a6a0d050fa0123a14d517701a0a1ca51f4021da24752710",
        );
        let before = write(
            &before,
            made_curve(fan, 2500, 4500, 0, 10_000, -30).unwrap(),
            0x6b,
            "000007850dfe138018201bf21f0b217f236224c825c4266926cb26fc270d2710",
        );
        let startup_and_temperatures =
            "08ce07d0087a092409ce0a780b220bcc0c760d200dc90e740f1e0fc81071111c11c6";
        let after = write(
            &before,
            made_curve(fan, 2000, 4500, 0, 10_000, -30).unwrap(),
            0x49,
            startup_and_temperatures,
        );
        let written = crate::hex::decode(startup_and_temperatures).unwrap();
        assert_eq!(after.as_report(), with_bytes(&before, &[(0x49, written)]));
    }

    #[test]
    fn a_curve_point_moved_onto_the_same_temperature_writes_the_recorded_bytes() {
        let fan = Fan::from_number(1).unwrap();
        let mut before = settings();
        before.set(Setting::Mode(fan), 2).unwrap();
        before.set(Setting::Source(fan), 0).unwrap();
        let temperatures = [
            1000, 2200, 2400, 2600, 2800, 3000, 3200, 3400, 3600, 3800, 4000, 4200, 4400, 4600,
            4800, 5000,
        ];
        let powers = [
            0, 666, 1333, 2000, 2666, 3333, 4000, 4666, 5333, 6000, 6666, 7333, 8000, 8666, 9333,
            10_000,
        ];
        for ((point, temperature), power) in CurvePoint::all().zip(temperatures).zip(powers) {
            before
                .set(Setting::CurveTemperature(fan, point), temperature)
                .unwrap();
            before.set(Setting::CurvePower(fan, point), power).unwrap();
        }
        let last = CurvePoint::from_number(16).unwrap();
        let moved = with_curve_temperature(&before, fan, last, 1000).unwrap();
        let after = checked(&before, &changes(&before, &moved), true).unwrap();
        assert_eq!(
            after.as_report(),
            with_bytes(
                &before,
                &[
                    (0x4d, [words(&[1000]), words(&temperatures[1..15])].concat()),
                    (0x6d, [words(&[10_000]), words(&powers[1..15])].concat()),
                ],
            )
        );
        assert_eq!(after.as_report()[0x4b..0x4f], [0x03, 0xe8, 0x03, 0xe8]);
        assert!(checked(&after, &[change("fan1.curve2.power", 3050)], true).is_ok());
        assert!(checked(&after, &[change("fan1.curve2.temperature", 999)], true).is_err());
        assert_eq!(
            checked(&after, &changes(&after, &before), true).unwrap(),
            before
        );
    }

    #[test]
    fn a_curve_temperature_past_its_neighbours_moves_the_point_there() {
        let mut before = settings();
        let fan = Fan::from_number(2).unwrap();
        let point = |number| CurvePoint::from_number(number).unwrap();
        for p in CurvePoint::all() {
            let at = p.index() as i32;
            for (setting, value) in [
                (Setting::CurveTemperature(fan, p), 2000 + 100 * at),
                (Setting::CurvePower(fan, p), 1000 + 500 * at),
            ] {
                before.set(setting, value).unwrap();
            }
        }
        let after = with_curve_temperature(&before, fan, point(3), 2450).unwrap();
        let shown: Vec<_> = (2..=6)
            .map(|n| {
                (
                    after.get(Setting::CurveTemperature(fan, point(n))),
                    after.get(Setting::CurvePower(fan, point(n))),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (2100, 1500),
                (2300, 2500),
                (2400, 3000),
                (2450, 2000),
                (2500, 3500)
            ]
        );
        let equal = with_curve_temperature(&before, fan, point(3), 2300).unwrap();
        assert_eq!(
            [3, 4].map(|n| (
                equal.get(Setting::CurveTemperature(fan, point(n))),
                equal.get(Setting::CurvePower(fan, point(n))),
            )),
            [(2300, 2000), (2300, 2500)]
        );
        assert_eq!(
            with_curve_temperature(&before, fan, point(3), 2200).unwrap(),
            before
        );
    }

    #[test]
    fn an_automatic_curve_writes_one_fans_points_and_startup_and_checks_its_followers() {
        let fan2 = Fan::from_number(2).unwrap();
        let mut before = settings();
        before.set(Setting::Mode(fan2), 2).unwrap();
        before.set(Setting::StartupTemperature(fan2), 2300).unwrap();
        for (i, point) in CurvePoint::all().enumerate() {
            let at = i as i32;
            before
                .set(Setting::CurveTemperature(fan2, point), 2000 + 200 * at)
                .unwrap();
            before.set(Setting::CurvePower(fan2, point), 3000).unwrap();
        }
        before
            .set(Setting::Mode(Fan::from_number(4).unwrap()), 4)
            .unwrap();
        let made = |low, high| -> Vec<SettingChange> {
            made_curve(fan2, 2500, 4000, low, high, 0)
                .unwrap()
                .into_iter()
                .map(|(setting, value)| change(&setting.to_string(), value))
                .collect()
        };

        let review = preview(&before, &made(2000, 10_000)).unwrap();
        assert!(!review.low);
        assert_eq!(
            review
                .outputs
                .iter()
                .map(|f| f.number())
                .collect::<Vec<_>>(),
            [2, 4]
        );
        let after = checked(&before, &made(2000, 10_000), false).unwrap();
        let channel = 0x37 + 0x55;
        let mut expected = before.as_report().to_vec();
        expected[channel + 0x12..channel + 0x14].copy_from_slice(&2650_i16.to_be_bytes());
        for i in 0..16 {
            let temperature = (2500 + 100 * i) as i16;
            let power = (2000 + 8000 * i / 15) as u16;
            let at = channel + 0x14 + 2 * i;
            expected[at..at + 2].copy_from_slice(&temperature.to_be_bytes());
            let at = channel + 0x34 + 2 * i;
            expected[at..at + 2].copy_from_slice(&power.to_be_bytes());
        }
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        assert_eq!(after.aquabus_address(), 29);
        assert_eq!(
            checked(&after, &changes(&after, &before), false).unwrap(),
            before
        );

        assert!(preview(&before, &made(0, 10_000)).unwrap().low);
        assert!(checked(&before, &made(0, 10_000), false).is_err());
        let stopped = checked(&before, &made(0, 10_000), true).unwrap();
        let startup = [change("fan2.startup-temperature", 2700)];
        assert!(checked(&stopped, &startup, false).is_err());
        assert_eq!(
            checked(&stopped, &startup, true)
                .unwrap()
                .get(Setting::StartupTemperature(fan2)),
            2700
        );
    }
}
