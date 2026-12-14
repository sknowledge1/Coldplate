mod alarms;
pub mod backup;
pub mod lighting;
pub mod names;
mod volume;

use std::collections::HashSet;

use coldplate_proto::highflow::{Problem, Setting, Settings, USB_SPEC_LIMIT};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::{SettingChange, hex};

pub use alarms::{
    AlarmReview, AlarmSample, alarm_name, alarm_review, check_alarms, check_flow_calibration,
    check_limits, check_status, samples,
};
pub use volume::{ResetVolume, Volume};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Change {
    Settings(Edit),
    Names(names::Edit),
}

impl Change {
    pub fn read(&self) -> u32 {
        match self {
            Self::Settings(edit) => edit.read,
            Self::Names(edit) => edit.read,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alarm_review: Option<AlarmReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquabus_review: Option<AquabusReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usb_review: Option<UsbReview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AquabusReview {
    pub from: u8,
    pub to: u8,
}

pub fn aquabus_review(before: &Settings, after: &Settings) -> Option<AquabusReview> {
    let address = Setting::AquabusAddress;
    let from = before.get(address);
    let to = after.get(address);
    (from != to && address.accepts(from) && address.accepts(to)).then_some(AquabusReview {
        from: from as u8,
        to: to as u8,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsbLimits {
    pub over_limit: bool,
    pub milliamps: u16,
}

impl UsbLimits {
    pub fn changed(before: &Settings, after: &Settings) -> bool {
        [Setting::UsbOverLimit, Setting::UsbCurrent]
            .into_iter()
            .any(|setting| before.get(setting) != after.get(setting))
    }

    pub fn read(settings: &Settings) -> Option<Self> {
        let over_limit = settings.get(Setting::UsbOverLimit);
        let milliamps = settings.get(Setting::UsbCurrent);
        (Setting::UsbOverLimit.accepts(over_limit)
            && Setting::UsbCurrent.accepts(milliamps)
            && (over_limit == 1 || milliamps == USB_SPEC_LIMIT))
            .then_some(Self {
                over_limit: over_limit == 1,
                milliamps: milliamps as u16,
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsbReview {
    pub from: UsbLimits,
    pub to: UsbLimits,
}

pub fn usb_review(before: &Settings, after: &Settings) -> Option<UsbReview> {
    let from = UsbLimits::read(before)?;
    let to = UsbLimits::read(after)?;
    (from != to).then_some(UsbReview { from, to })
}

impl Edit {
    pub fn approved(
        &self,
        before: &Settings,
        readings: Option<&[AlarmSample; 4]>,
    ) -> Result<Settings, String> {
        let after = apply(before, &self.changes)?;
        if self.aquabus_review != aquabus_review(before, &after) {
            return Err(tr(
                "Review the current and new aquabus addresses before applying this change.",
            ));
        }
        if self.usb_review != usb_review(before, &after) {
            return Err(tr(
                "Review the current and new USB limits and permissions before applying this change.",
            ));
        }
        let required = alarm_review(before, &after);
        if self.alarm_review != required {
            return Err(tr(
                "Review the alarm actions and confirm the signal output before applying this change.",
            ));
        }
        if required.is_some() {
            check_alarms(
                before,
                &after,
                readings.ok_or_else(|| tr("Read the high flow NEXT again to check its alarms."))?,
            )?;
        }
        Ok(after)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
    pub previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alarms: Option<Box<[AlarmSample; 4]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<Result<names::Snapshot, String>>,
}

impl Snapshot {
    pub fn new(firmware: u16, settings: &Settings, previous: Option<&Settings>) -> Self {
        Self {
            firmware,
            settings: hex::encode(settings.as_report()),
            previous: previous.map(|s| hex::encode(s.as_report())),
            alarms: None,
            names: None,
        }
    }

    pub fn with_alarms(mut self, readings: [AlarmSample; 4]) -> Self {
        self.alarms = Some(Box::new(readings));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Backup,
    Calibration,
    Display,
    Alarms,
    Standby,
    Aquabus,
    UsbCurrent,
    Lighting,
    Names,
}

pub fn section(setting: Setting) -> Option<Section> {
    match setting {
        Setting::InternalOffset
        | Setting::ExternalOffset
        | Setting::Coolant
        | Setting::Connector
        | Setting::CalibrationRate(_)
        | Setting::CalibrationCorrection(_)
        | Setting::WaterQualityFullAt
        | Setting::WaterQualityZeroAt => Some(Section::Calibration),
        Setting::TemperatureUnit
        | Setting::FlowUnit
        | Setting::PageChange
        | Setting::Page(_)
        | Setting::Brightness
        | Setting::IdleBrightness
        | Setting::Rotate
        | Setting::Invert
        | Setting::AutoInvert
        | Setting::DeviceKeys
        | Setting::MenuLock
        | Setting::ChartSource(_)
        | Setting::ChartInterval(_) => Some(Section::Display),
        Setting::Alarm(_)
        | Setting::AlarmLimit(_)
        | Setting::AlarmStartupDelay
        | Setting::AlarmBuzzer
        | Setting::AlarmBlinkLed
        | Setting::AlarmStopSignal
        | Setting::SignalOutput => Some(Section::Alarms),
        Setting::StandbyWhenUsbDisconnected
        | Setting::StandbyOnUsbSuspend
        | Setting::StandbyWithoutAquabus
        | Setting::StandbyAlarmsOff
        | Setting::StandbyDisplayOff
        | Setting::StandbyLedsOff
        | Setting::StandbyVolumeStops => Some(Section::Standby),
        Setting::AquabusAddress => Some(Section::Aquabus),
        Setting::UsbOverLimit | Setting::UsbCurrent => Some(Section::UsbCurrent),
        Setting::LedBrightness | Setting::LedStripsEnabled | Setting::Led(..) => {
            Some(Section::Lighting)
        }
    }
}

pub fn changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    before
        .differences(after)
        .into_iter()
        .filter(|d| section(d.setting).is_some())
        .map(|d| SettingChange {
            name: d.setting.to_string(),
            value: d.to,
        })
        .collect()
}

pub fn apply(before: &Settings, changes: &[SettingChange]) -> Result<Settings, String> {
    let mut after = before.clone();
    let mut seen = HashSet::new();
    let mut group = None;
    for change in changes {
        let setting = change.name.parse::<Setting>().map_err(|e| e.to_string())?;
        let area = section(setting)
            .ok_or_else(|| tr("This high flow NEXT setting cannot be changed here."))?;
        if group.replace(area).is_some_and(|previous| previous != area) {
            return Err(tr("Review changes to each high flow NEXT page separately."));
        }
        if area == Section::Display && !setting.accepts(before.get(setting)) {
            return Err(tr(
                "This display setting has an unknown value. Coldplate will leave it unchanged.",
            ));
        }
        if area == Section::Alarms && !setting.accepts(before.get(setting)) {
            return Err(tr(
                "This alarm setting has an unknown value. Coldplate will leave it unchanged.",
            ));
        }
        if area == Section::Aquabus && !setting.accepts(before.get(setting)) {
            return Err(tr(
                "The meter has an unknown aquabus address. Coldplate will leave it unchanged.",
            ));
        }
        if !seen.insert(setting) {
            return Err(tr("Choose each high flow NEXT setting only once."));
        }
        after
            .set(setting, change.value)
            .map_err(|e| e.to_string())?;
    }
    if before == &after {
        return Err(tr(
            "The device already holds these values. Nothing written.",
        ));
    }
    if group == Some(Section::UsbCurrent) {
        if UsbLimits::read(before).is_none() {
            return Err(tr(
                "The meter has an unsupported USB current setting. Coldplate will leave it unchanged.",
            ));
        }
        if UsbLimits::read(&after).is_none() {
            return Err(tr(
                "Allow more than 500 mA from USB before choosing a higher limit.",
            ));
        }
    }
    for problem in after.problems() {
        match (group, problem) {
            (Some(Section::Display), Problem::NoPage) => {
                return Err(tr("Keep at least one page on the meter’s display."));
            }
            (Some(Section::Calibration), Problem::CalibrationRatesNotRising) => {
                return Err(tr("Each flow rate must be higher than the one above it."));
            }
            (Some(Section::Calibration), Problem::WaterQualityPoints) => {
                return Err(tr(
                    "Conductivity at 100% water quality must be lower than at 0%.",
                ));
            }
            _ => {}
        }
    }
    if group == Some(Section::Alarms) || before.standby_affects_alarms(&after) {
        alarms::check_limits(before, &after)?;
    }
    if group == Some(Section::Lighting) {
        lighting::check(before, &after)?;
    }
    check_flow_calibration(before, &after)?;
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::highflow::{
        Alarm, CalibrationPoint, LedController, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    };
    use coldplate_proto::octo::{Effect, LED_RECORD_LEN, LedRecord};

    fn original() -> Settings {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 1;
        for i in 0..10 {
            let rate = 0x45 + 2 * i;
            bytes[rate..rate + 2].copy_from_slice(&((i as u16 + 1) * 200).to_be_bytes());
        }
        bytes[0x290..0x296].copy_from_slice(&[0xff, 0xf1, 0, 128, 1, 244]);
        bytes[0x298] = 0xa5;
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn a_meter_backup_stages_one_page_and_preserves_other_settings_and_names() {
        use coldplate_proto::highflow::{NAMES_REPORT_ID, NAMES_REPORT_LEN, NameSlot, Names};
        let target = backup::Target {
            serial: "00000-00009".into(),
            firmware: 1017,
            demo: true,
        };
        let mut before = original();
        let page = Setting::Page(coldplate_proto::highflow::Page::new(0).unwrap());
        before.set(page, 1).unwrap();
        before.set(Setting::AquabusAddress, 58).unwrap();
        before.set(Setting::UsbCurrent, 500).unwrap();
        let mut saved = before.clone();
        saved.set(Setting::AquabusAddress, 60).unwrap();
        saved.set(Setting::UsbOverLimit, 1).unwrap();
        saved.set(Setting::UsbCurrent, 2000).unwrap();
        saved.set(Setting::FlowUnit, 2).unwrap();
        saved.set(Setting::InternalOffset, 50).unwrap();
        let mut bytes = saved.as_report().to_vec();
        bytes[0x28d] = 0xff;
        bytes[0x297] ^= 0x80;
        seal_report(&mut bytes);
        let mut saved = Settings::from_report(&bytes).unwrap();
        let mut bytes = vec![0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        seal_report(&mut bytes);
        let names = Names::from_report(&bytes).unwrap();
        let mut address = before.clone();
        address.set(Setting::AquabusAddress, 60).unwrap();
        let protected = target
            .open(&target.backup(&address, &names).unwrap())
            .unwrap();
        assert!(protected.keeps_other_values(&before, &names));
        assert!(!protected.keeps_other_values(&address, &names));
        assert_eq!(protected.settings(&before, Section::Aquabus).unwrap(), None);
        let mut usb = before.clone();
        for (setting, value) in [(Setting::UsbOverLimit, 1), (Setting::UsbCurrent, 2000)] {
            let current = usb.clone();
            usb.set(setting, value).unwrap();
            let protected = target.open(&target.backup(&usb, &names).unwrap()).unwrap();
            assert!(protected.keeps_other_values(&current, &names));
            assert!(!protected.keeps_other_values(&usb, &names));
            assert_eq!(
                protected.settings(&current, Section::UsbCurrent).unwrap(),
                None
            );
        }
        bytes[3] = b'Q';
        seal_report(&mut bytes);
        let mut saved_names = Names::from_report(&bytes).unwrap();
        saved_names.set(NameSlot::Flow, "Return").unwrap();
        let data = target.backup(&saved, &saved_names).unwrap();
        let file = target.open(&data).unwrap();
        assert!(file.keeps_other_values(&before, &names));
        let standby = file.settings(&before, Section::Standby).unwrap().unwrap();
        let mut expected = before.as_report().to_vec();
        expected[0x28d] = 0xf7;
        seal_report(&mut expected);
        assert_eq!(standby.as_report(), expected);
        assert_eq!(file.settings(&standby, Section::Standby).unwrap(), None);
        assert_eq!(
            apply(&standby, &changes(&standby, &before)).unwrap(),
            before
        );
        saved.set(page, 0).unwrap();
        let off = target
            .open(&target.backup(&saved, &names).unwrap())
            .unwrap();
        assert!(off.settings(&before, Section::Display).is_err());
        let mut expected = before.clone();
        expected.set(Setting::InternalOffset, 50).unwrap();
        assert_eq!(
            file.settings(&before, Section::Calibration).unwrap(),
            Some(expected.clone())
        );
        assert_eq!(
            file.settings(&expected, Section::Calibration).unwrap(),
            None
        );
        expected.set(Setting::FlowUnit, 2).unwrap();
        let mut display = before.clone();
        display.set(Setting::FlowUnit, 2).unwrap();
        assert_eq!(
            file.settings(&before, Section::Display).unwrap(),
            Some(display.clone())
        );
        assert_eq!(
            file.settings(&display, Section::Calibration).unwrap(),
            Some(expected)
        );
        let mut renamed = names.clone();
        renamed.set(NameSlot::Flow, "Return").unwrap();
        assert_eq!(file.names(&names).unwrap(), Some(renamed));
        for other in [
            backup::Target {
                demo: false,
                ..target.clone()
            },
            backup::Target {
                serial: "00000-00010".into(),
                ..target.clone()
            },
            backup::Target {
                firmware: 1018,
                ..target.clone()
            },
        ] {
            assert!(other.open(&data).is_err());
        }
        for key in ["settings", "names"] {
            let mut bad: serde_json::Value = serde_json::from_slice(&data).unwrap();
            let mut bytes = crate::hex::decode(bad[key].as_str().unwrap()).unwrap();
            bytes[33] ^= 1;
            bad[key] = crate::hex::encode(&bytes).into();
            assert!(target.open(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
    }

    fn lit() -> Settings {
        let mut report = original().as_report().to_vec();
        report[0x059..0x05c].copy_from_slice(&[125, 81, 0x81]);
        for (index, dest) in report[0x05c..]
            .as_chunks_mut::<LED_RECORD_LEN>()
            .0
            .iter_mut()
            .take(8)
            .enumerate()
        {
            let strip = u8::from(index >= 6);
            let mut record = match index {
                0 => Effect::RotatingRainbow.defaults(strip, 0, 30),
                1 => Effect::SoundFlash.defaults(strip, 0, 45),
                2 => Effect::ColourSwitch.defaults(strip, 45, 20),
                6 => Effect::SingleColour.defaults(strip, 0, 10),
                _ => LedRecord::removed(strip),
            };
            record.flags |= 0x0800;
            record.parameters[11] = -73;
            dest.copy_from_slice(&record.to_bytes());
        }
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    #[test]
    fn lighting_writes_both_strips_and_undo_restores_every_byte() {
        let before = lit();
        let after = apply(
            &before,
            &[
                change("rgbpx.brightness", 255),
                change("rgbpx.strips", 0),
                change("rgbpx.led1.first-led", 60),
                change("rgbpx.led1.p1", 64),
                change("rgbpx.led1.flags", 0x0802),
                change("rgbpx.led3.source", 4),
                change("rgbpx.led7.first-led", 9),
                change("rgbpx.led7.led-count", 1),
                change("rgbpx.led7.colour1.hue", 512),
            ],
        )
        .unwrap();
        let mut expected = before.as_report().to_vec();
        expected[0x059] = 255;
        expected[0x05b] = 0x83;
        expected[0x05d] = 60;
        expected[0x061] = 2;
        expected[0x073] = 64;
        expected[0x0ee..0x0f0].copy_from_slice(&4_u16.to_be_bytes());
        expected[0x201..0x203].copy_from_slice(&[9, 1]);
        expected[0x22e..0x230].copy_from_slice(&512_u16.to_be_bytes());
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        let restored = apply(&after, &changes(&after, &before)).unwrap();
        assert_eq!(restored.as_report(), before.as_report());
    }

    #[test]
    fn every_local_effect_can_be_added_and_removed_on_either_strip() {
        let before = lit();
        for number in [6, 8] {
            let led = LedController::from_number(number).unwrap();
            for effect in Effect::ALL.into_iter().filter(|e| lighting::local(*e)) {
                let record = lighting::replacement(led, &before.led(led), Some(effect));
                let mut next = before.clone();
                for (field, value) in record.fields() {
                    next.set(Setting::Led(led, field), value).unwrap();
                }
                let after = apply(&before, &changes(&before, &next)).unwrap();
                assert_eq!(after.led(led), record);
                assert_eq!(after.led(led).parameters[11], -73);
                assert_eq!(after.led(led).flags & 0x0800, 0x0800);
                let restored = apply(&after, &changes(&after, &before)).unwrap();
                assert_eq!(restored.as_report(), before.as_report());
            }
        }
    }

    fn with_led(settings: &Settings, led: LedController, record: &LedRecord) -> Settings {
        let mut bytes = settings.as_report().to_vec();
        let start = 0x05c + led.index() * LED_RECORD_LEN;
        bytes[start..start + LED_RECORD_LEN].copy_from_slice(&record.to_bytes());
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn duplicates_on_both_strips_copy_only_active_fields_and_undo_exactly() {
        use Effect::*;
        let cases: [(Effect, &[usize], u16, usize); 19] = [
            (SingleColour, &[], 0, 1),
            (Breathing, &[0, 1, 2, 3], 0, 1),
            (RotatingRainbow, &[0, 1], 0xc002, 1),
            (Blinking, &[0, 1], 0x1e, 2),
            (ColourChange, &[0, 1], 0x1c, 2),
            (Sequence, &[0, 1, 2, 3, 4], 0x0e, 3),
            (Scanner, &[0, 1, 2, 3, 4, 5], 0xea, 3),
            (Laser, &[0, 1, 2, 3, 4, 5], 0xea, 3),
            (Wave, &[0, 1, 2, 3, 5, 7], 0x8a, 2),
            (ColourSequence, &[0, 1, 3, 4], 0x0a, 2),
            (ColourShift, &[0, 1, 2], 0x02, 1),
            (BarGraph, &[0, 1, 2, 3, 4], 0xa7, 4),
            (Flame, &[0], 0x8000, 3),
            (Rain, &[0, 1, 2, 3, 4, 5, 6], 0x1a, 2),
            (Snowfall, &[0, 1, 2, 3, 4, 5, 6], 0x1a, 2),
            (Stardust, &[0, 1, 2, 3, 4, 5, 6], 0x1a, 2),
            (ColourSwitch, &[0, 1, 2, 7], 0x4003, 2),
            (SwipingRainbow, &[0, 1, 2, 3, 4], 0x01, 2),
            (ColourGradient, &[0, 1, 2, 3, 4], 0x1f, 4),
        ];
        for (from, to) in [(1, 4), (7, 8)] {
            let source = LedController::from_number(from).unwrap();
            let destination = LedController::from_number(to).unwrap();
            let initial = lit();
            let mut slot = initial.led(destination);
            slot.parameters[5] = -19;
            slot.colours[5].hue = 199;
            slot.speed.from = -55;
            let base = with_led(&initial, destination, &slot);
            for (effect, parameters, flags, colours) in cases {
                let mut record = effect.defaults(slot.strip, 0, 7);
                record.flags = 0x10ff
                    | match effect {
                        SingleColour | RotatingRainbow => 0xc000,
                        ColourSwitch => 0x4000,
                        Flame => 0x8000,
                        _ => 0,
                    };
                record.parameters[11] = 333;
                record.rising = 31;
                record.falling = 47;
                record.speed.at_from = 17;
                record.brightness.at_to = 181;
                for (i, colour) in record.colours.iter_mut().enumerate() {
                    colour.hue = 777 + i as u16;
                    colour.saturation = 88;
                    colour.value = 173;
                }
                if effect != SingleColour {
                    record.source = 4;
                    if effect.limits().is_none() {
                        record.parameters[0] = 39;
                    }
                }
                if effect == ColourGradient {
                    record.flags &= !0x07;
                    record.parameters[3] = 1;
                } else if effect == ColourSequence {
                    record.parameters[2] = 23;
                }
                let before = with_led(&base, source, &record);
                record.first_led = 3;
                let draft = with_led(&before, source, &record);
                let mut expected = slot.clone();
                expected.effect = effect.code();
                expected.first_led = 3;
                expected.led_count = 7;
                expected.flags |= flags;
                if effect != SingleColour {
                    expected.source = 4;
                    expected.rising = 31;
                    expected.falling = 47;
                }
                if effect == RotatingRainbow {
                    expected.speed = record.speed;
                }
                if matches!(effect, RotatingRainbow | ColourSwitch | Flame) {
                    expected.brightness = record.brightness;
                }
                for &index in parameters {
                    expected.parameters[index] = record.parameters[index];
                }
                expected.colours[..colours].copy_from_slice(&record.colours[..colours]);
                if effect == ColourGradient {
                    expected.parameters[5..7].fill(record.parameters[4]);
                    expected.colours[4..].fill(record.colours[3]);
                } else if effect == ColourSequence {
                    expected.parameters[2] = 1;
                }
                let (target, after) = lighting::duplicate(&before, &draft, source).unwrap();
                assert_eq!(target, destination);
                assert_eq!(after.led(target), expected, "{effect:?}");
                assert_eq!(after, with_led(&draft, destination, &expected));
                assert_eq!(apply(&before, &changes(&before, &after)).unwrap(), after);
                assert_eq!(apply(&after, &changes(&after, &before)), Ok(before));
            }
        }
    }

    #[test]
    fn duplication_needs_a_supported_source_and_a_free_slot_on_the_same_strip() {
        let before = lit();
        let led = |n| LedController::from_number(n).unwrap();
        for n in [2, 4] {
            assert!(lighting::duplicate(&before, &before, led(n)).is_err());
        }
        let mut invalid = before.led(led(1));
        invalid.source = 6;
        let unknown = with_led(&before, led(1), &invalid);
        assert!(lighting::duplicate(&unknown, &unknown, led(1)).is_err());
        invalid.source = 1;
        invalid.first_led = 61;
        let too_long = with_led(&before, led(1), &invalid);
        assert!(lighting::duplicate(&before, &too_long, led(1)).is_err());
        let mut reserved = before.led(led(4));
        reserved.source = 28;
        let skip = with_led(&before, led(4), &reserved);
        let (target, after) = lighting::duplicate(&skip, &skip, led(1)).unwrap();
        assert_eq!(target, led(5));
        assert_eq!(after.led(led(4)), reserved);
        let (target, full) = lighting::duplicate(&before, &before, led(7)).unwrap();
        assert!(lighting::duplicate(&before, &full, led(7)).is_err());
        assert!(lighting::duplicate(&full, &before, led(7)).is_err());
        assert!(lighting::duplicate(&full, &full, target).is_err());
    }

    fn copied(before: &Settings, draft: &Settings, from: usize, to: usize) -> Option<Settings> {
        let led = |n| LedController::from_number(n).unwrap();
        lighting::copy_into(before, draft, led(from), led(to))
    }

    #[test]
    fn a_copy_into_an_existing_controller_writes_its_visible_fields_and_keeps_the_rest() {
        let led = |n| LedController::from_number(n).unwrap();
        let mut target = Effect::Breathing.defaults(1, 2, 7);
        target.flags = 0x0800;
        target.parameters[11] = -73;
        target.colours[3].hue = 321;
        let mut from = Effect::Breathing.defaults(0, 40, 20);
        from.flags = 0xc801;
        from.source = 4;
        from.rising = 31;
        from.falling = 47;
        from.speed.from = 100;
        from.speed.to = 900;
        from.speed.at_from = 5;
        from.speed.at_to = 95;
        from.brightness.from = 200;
        from.brightness.to = 800;
        from.brightness.at_to = 250;
        from.parameters[..4].copy_from_slice(&[11, 22, 33, 44]);
        from.parameters[11] = 99;
        from.colours[0].hue = 777;
        from.colours[0].saturation = 88;
        from.colours[0].value = 173;
        from.colours[3].hue = 555;
        let before = with_led(&with_led(&lit(), led(8), &target), led(1), &from);
        let after = copied(&before, &before, 1, 8).unwrap();
        let mut expected = before.as_report().to_vec();
        let source = 0x05c;
        let destination = 0x05c + 7 * LED_RECORD_LEN;
        for range in [6..30, 46..50] {
            expected.copy_within(
                source + range.start..source + range.end,
                destination + range.start,
            );
        }
        expected[destination + 4..destination + 6].copy_from_slice(&0xc800_u16.to_be_bytes());
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        assert_eq!(apply(&before, &changes(&before, &after)), Ok(after.clone()));
        assert_eq!(apply(&after, &changes(&after, &before)), Ok(before));
        assert!(copied(&after, &after, 1, 8).is_none());
    }

    #[test]
    fn copies_of_every_local_effect_change_only_the_destination_and_undo_exactly() {
        use crate::rgbpx::{Control, controls};
        use Effect::*;
        let led = |n| LedController::from_number(n).unwrap();
        for effect in Effect::ALL.into_iter().filter(|e| lighting::local(*e)) {
            let mut record = effect.defaults(0, 70, 9);
            record.flags = 0x10ff
                | match effect {
                    SingleColour | RotatingRainbow => 0xc000,
                    ColourSwitch => 0x4000,
                    Flame => 0x8000,
                    _ => 0,
                };
            record.parameters[11] = 333;
            record.rising = 31;
            record.falling = 47;
            record.speed.at_from = 17;
            record.brightness.at_to = 181;
            for (i, colour) in record.colours.iter_mut().enumerate() {
                colour.hue = 777 + i as u16;
                colour.saturation = 88;
                colour.value = 173;
            }
            if effect != SingleColour {
                record.source = 4;
                if effect.limits().is_none() {
                    record.parameters[0] = 39;
                }
            }
            if effect == ColourGradient {
                record.flags &= !0x07;
                record.parameters[3] = 1;
            } else if effect == ColourSequence {
                record.parameters[2] = 23;
            }
            let before = with_led(&lit(), led(5), &record);
            for to in [1, 3, 7] {
                let old = before.led(led(to));
                let after =
                    copied(&before, &before, 5, to).unwrap_or_else(|| panic!("{effect:?} to {to}"));
                let copy = after.led(led(to));
                assert_eq!(after, with_led(&before, led(to), &copy), "{effect:?}");
                assert_eq!(
                    (copy.strip, copy.first_led, copy.led_count),
                    (old.strip, old.first_led, old.led_count)
                );
                assert_eq!(copy.effect, effect.code());
                assert_eq!(copy.parameters[11], -73);
                assert_eq!(copy.flags & 0x0800, 0x0800);
                if effect != SingleColour {
                    assert_eq!((copy.source, copy.rising, copy.falling), (4, 31, 47));
                }
                for control in controls(effect) {
                    match control {
                        Control::Slider(i, ..) => {
                            assert_eq!(copy.parameters[i], record.parameters[i])
                        }
                        Control::Switch(bit, _) => {
                            assert_eq!(copy.flags & bit as u16, record.flags & bit as u16)
                        }
                        Control::Colour(i, _) => assert_eq!(copy.colours[i], record.colours[i]),
                        Control::Colours => {
                            assert_eq!(copy.listed_colours(), record.listed_colours())
                        }
                        Control::Limits => assert_eq!(copy.limit_count(), record.limit_count()),
                    }
                }
                assert_eq!(apply(&before, &changes(&before, &after)), Ok(after.clone()));
                assert_eq!(apply(&after, &changes(&after, &before)), Ok(before.clone()));
                assert!(
                    copied(&after, &after, 5, to).is_none(),
                    "{effect:?} to {to}"
                );
            }
        }
    }

    #[test]
    fn copies_need_a_saved_supported_destination_and_another_supported_source() {
        let led = |n| LedController::from_number(n).unwrap();
        let before = lit();
        for (from, to) in [(1, 1), (2, 1), (1, 2), (1, 4), (4, 1)] {
            assert!(copied(&before, &before, from, to).is_none());
        }
        let mut moved = before.led(led(1));
        moved.first_led = 5;
        let draft = with_led(&before, led(1), &moved);
        assert!(copied(&before, &draft, 3, 1).is_none());
        let after = copied(&before, &draft, 1, 7).unwrap();
        assert_eq!(after.led(led(1)), moved);
        assert_eq!(after.led(led(7)).first_led, 0);
        let mut unknown = before.led(led(3));
        unknown.source = 6;
        let odd = with_led(&before, led(3), &unknown);
        assert!(copied(&odd, &odd, 1, 3).is_none());
        assert!(copied(&odd, &odd, 3, 1).is_none());

        let mut narrow = Effect::ColourGradient.defaults(0, 0, 30);
        narrow.flags |= 0x0800;
        let mut wide = narrow.clone();
        wide.first_led = 40;
        wide.parameters[1] = 2000;
        wide.parameters[6] = 1500;
        let gradients = with_led(&with_led(&before, led(1), &narrow), led(3), &wide);
        assert!(copied(&gradients, &gradients, 3, 1).is_none());
        assert!(copied(&gradients, &gradients, 1, 3).is_none());
        wide.parameters[1] = 1000;
        wide.parameters[6] = 850;
        let equal_ends = with_led(&gradients, led(3), &wide);
        let after = copied(&equal_ends, &equal_ends, 1, 3).unwrap();
        assert_eq!(after.led(led(3)).parameters[4..7], [250, 500, 750]);

        let original = Effect::Breathing.defaults(0, 0, 10);
        let mut hidden = original.clone();
        hidden.first_led = 40;
        hidden.flags |= 0xc800;
        let invisible = with_led(&with_led(&before, led(1), &original), led(3), &hidden);
        assert!(copied(&invisible, &invisible, 1, 3).is_none());
    }

    #[test]
    fn lighting_rejects_overruns_unknown_fields_and_other_pages() {
        let before = lit();
        for (field, value) in [
            ("led1.first-led", 61),
            ("led7.first-led", 1),
            ("led7.strip", 0),
            ("led1.flags", 0),
            ("led1.p12", 100),
            ("led1.p3", 20),
            ("led7.colour2.hue", 200),
            ("led1.p1", 101),
            ("led2.effect", 1),
            ("led3.p3", 101),
            ("led7.effect", 0x18),
            ("led7.source", 6),
            ("led7.source", 0x25),
            ("brightness", 256),
        ] {
            assert!(
                apply(&before, &[change(&format!("rgbpx.{field}"), value)]).is_err(),
                "{field}"
            );
        }
        assert!(
            apply(
                &before,
                &[change("rgbpx.strips", 0), change("display.rotate", 1)]
            )
            .is_err()
        );
        for (code, name) in [
            (0, "flow"),
            (1, "internal-temperature"),
            (2, "external-temperature"),
            (3, "conductivity"),
            (4, "water-quality"),
            (5, "power"),
            (65535, "none"),
        ] {
            let setting: Setting = "rgbpx.led1.source".parse().unwrap();
            assert_eq!(setting.parse(name), Ok(code));
            assert_eq!(setting.format(code), name);
        }
    }

    fn change(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.into(),
            value,
        }
    }

    fn meter() -> Settings {
        let mut bytes = original().as_report().to_vec();
        bytes[10] = 1;
        bytes[0x29a..0x2a7].copy_from_slice(&[
            0x11, 0xa0, 0xff, 10, 0x01, 0xc2, 0x0f, 0xa0, 0x11, 0x94, 0x0b, 0xb8, 1,
        ]);
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn aquabus_write_and_undo_need_the_exact_addresses_and_preserve_every_other_byte() {
        let mut before = meter();
        before.set(Setting::StandbyWithoutAquabus, 1).unwrap();
        for from in 58..=61 {
            before
                .set(Setting::AquabusAddress, i32::from(from))
                .unwrap();
            for to in 58..=61 {
                let mut edit = Edit {
                    read: 1,
                    changes: vec![change("system.aquabus-address", i32::from(to))],
                    alarm_review: None,
                    aquabus_review: Some(AquabusReview { from, to }),
                    usb_review: None,
                };
                if from == to {
                    assert!(edit.approved(&before, None).is_err());
                    continue;
                }
                let after = edit.approved(&before, None).unwrap();
                let mut expected = before.as_report().to_vec();
                expected[0x2a] = to;
                seal_report(&mut expected);
                assert_eq!(after.as_report(), expected);
                edit.changes = changes(&after, &before);
                for review in [
                    None,
                    Some(AquabusReview { from, to }),
                    Some(AquabusReview { from, to: from }),
                    Some(AquabusReview { from: to, to }),
                ] {
                    edit.aquabus_review = review;
                    assert!(edit.approved(&after, None).is_err());
                }
                edit.aquabus_review = aquabus_review(&after, &before);
                assert_eq!(edit.approved(&after, None).unwrap(), before);
                edit.alarm_review = Some(AlarmReview::OutputChecked);
                assert!(edit.approved(&after, Some(&readings())).is_err());
            }
        }
    }

    #[test]
    fn aquabus_refuses_unknown_addresses_mixed_edits_and_surplus_reviews() {
        let mut before = meter();
        before.set(Setting::AquabusAddress, 58).unwrap();
        let address = |value| change("system.aquabus-address", value);
        for unknown in [0, 57, 62, 255] {
            let mut bytes = before.as_report().to_vec();
            bytes[0x2a] = unknown;
            seal_report(&mut bytes);
            let invalid = Settings::from_report(&bytes).unwrap();
            assert!(apply(&before, &changes(&before, &invalid)).is_err());
            assert!(apply(&invalid, &changes(&invalid, &before)).is_err());
            assert!(apply(&invalid, &[change("display.rotate", 1)]).is_ok());
        }
        let standby = change("system.standby.without-aquabus", 1);
        assert!(apply(&before, &[address(61), address(60)]).is_err());
        assert!(apply(&before, &[address(61), standby.clone()]).is_err());
        let edit = Edit {
            read: 1,
            changes: vec![standby],
            alarm_review: Some(AlarmReview::OutputChecked),
            aquabus_review: Some(AquabusReview { from: 58, to: 61 }),
            usb_review: None,
        };
        assert!(edit.approved(&before, Some(&readings())).is_err());
        assert!(
            Edit {
                aquabus_review: None,
                ..edit
            }
            .approved(&before, Some(&readings()))
            .is_ok()
        );
    }

    fn usb_meter(flag: u8, milliamps: u16) -> Settings {
        let mut bytes = meter().as_report().to_vec();
        bytes[0x27] = flag;
        bytes[0x28..0x2a].copy_from_slice(&milliamps.to_be_bytes());
        bytes[0x2a] = 58;
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn usb_write_and_undo_need_both_exact_pairs_and_preserve_every_other_byte() {
        let pairs = std::iter::once((0, 500))
            .chain((500..=2000).step_by(100).map(|ma| (1, ma)))
            .map(|(flag, milliamps)| {
                let limits = UsbLimits {
                    over_limit: flag == 1,
                    milliamps,
                };
                (limits, usb_meter(flag, milliamps))
            })
            .collect::<Vec<_>>();
        for &(from, ref before) in &pairs {
            for &(to, ref expected) in &pairs {
                let mut edit = Edit {
                    read: 1,
                    changes: changes(before, expected),
                    alarm_review: None,
                    aquabus_review: None,
                    usb_review: Some(UsbReview { from, to }),
                };
                assert_eq!(UsbLimits::changed(before, expected), from != to);
                if from == to {
                    assert!(edit.approved(before, None).is_err());
                    continue;
                }
                let after = edit.approved(before, None).unwrap();
                assert_eq!(after.as_report(), expected.as_report());
                edit.changes = changes(&after, before);
                for review in [
                    None,
                    Some(UsbReview { from, to }),
                    Some(UsbReview { from, to: from }),
                    Some(UsbReview { from: to, to }),
                ] {
                    edit.usb_review = review;
                    assert!(edit.approved(&after, None).is_err());
                }
                edit.usb_review = usb_review(&after, before);
                assert_eq!(&edit.approved(&after, None).unwrap(), before);
            }
        }
    }

    #[test]
    fn usb_refuses_invalid_pairs_mixed_edits_and_surplus_reviews() {
        let before = usb_meter(0, 500);
        for (flag, milliamps) in [(0, 600), (1, 400), (1, 650), (1, 2100), (2, 500), (2, 600)] {
            let invalid = usb_meter(flag, milliamps);
            assert!(UsbLimits::read(&invalid).is_none());
            assert!(apply(&before, &changes(&before, &invalid)).is_err());
            assert!(apply(&invalid, &changes(&invalid, &before)).is_err());
            let other = apply(&invalid, &[change("display.rotate", 1)]).unwrap();
            assert!(!UsbLimits::changed(&invalid, &other));
        }
        let allow = |value| change("system.usb-over-limit", value);
        let limit = |value| change("system.usb-current", value);
        for edits in [
            vec![allow(0), limit(500)],
            vec![allow(1), allow(1)],
            vec![allow(1), limit(600), limit(700)],
            vec![allow(1), change("system.aquabus-address", 59)],
            vec![change("display.rotate", 1), limit(500)],
        ] {
            assert!(apply(&before, &edits).is_err());
        }
        let after = usb_meter(1, 600);
        assert!(apply(&after, &[allow(0)]).is_err());
        let mut edit = Edit {
            read: 1,
            changes: vec![limit(600), allow(1)],
            alarm_review: None,
            aquabus_review: None,
            usb_review: usb_review(&before, &after),
        };
        assert_eq!(edit.approved(&before, None).unwrap(), after);
        edit.changes = vec![change("display.rotate", 1)];
        assert!(edit.approved(&before, None).is_err());
    }

    fn alarm_edit(changes: Vec<SettingChange>) -> Edit {
        Edit {
            read: 1,
            alarm_review: Some(AlarmReview::OutputChecked),
            aquabus_review: None,
            usb_review: None,
            changes,
        }
    }

    fn readings() -> [AlarmSample; 4] {
        [1245, 2820, 3100, 8549].map(|value| AlarmSample {
            value: Some(value),
            reported: false,
            second_flow: None,
            second_flow_missing: false,
        })
    }

    #[test]
    fn standby_actions_keep_unknown_bits_and_need_no_alarm_review() {
        for flags in [0xf3, 0xfb] {
            let mut bytes = meter().as_report().to_vec();
            bytes[0x28d] = flags;
            bytes[0x29b] |= 4;
            bytes[0x2a6] = 9;
            seal_report(&mut bytes);
            let before = Settings::from_report(&bytes).unwrap();
            for (setting, mask) in [
                (Setting::StandbyDisplayOff, 0x20),
                (Setting::StandbyLedsOff, 0x40),
                (Setting::StandbyVolumeStops, 0x80),
            ] {
                let mut edit = alarm_edit(vec![change(&setting.to_string(), 0)]);
                assert!(edit.approved(&before, None).is_err());
                edit.alarm_review = None;
                let after = edit.approved(&before, None).unwrap();
                let mut expected = bytes.clone();
                expected[0x28d] ^= mask;
                seal_report(&mut expected);
                assert_eq!(after.as_report(), expected);
                edit.changes = changes(&after, &before);
                assert_eq!(edit.approved(&after, None).unwrap(), before);
            }
            let standby = change("system.in-standby.alarms-off", 0);
            assert!(apply(&before, std::slice::from_ref(&standby)).is_err());
            assert!(apply(&before, &[standby, change("alarm.signal-output", 1)]).is_err());
        }
    }

    #[test]
    fn changing_standby_in_either_direction_rechecks_every_enabled_alarm() {
        let mut before = meter();
        for alarm in Alarm::ALL {
            before.set(Setting::Alarm(alarm), 1).unwrap();
        }
        let sample = readings();
        for setting in [
            Setting::StandbyWhenUsbDisconnected,
            Setting::StandbyOnUsbSuspend,
            Setting::StandbyWithoutAquabus,
            Setting::StandbyAlarmsOff,
        ] {
            let mut edit = alarm_edit(vec![change(&setting.to_string(), 1)]);
            let after = edit.approved(&before, Some(&sample)).unwrap();
            for (from, to) in [(&before, &after), (&after, &before)] {
                edit.changes = changes(from, to);
                edit.alarm_review = None;
                assert!(edit.approved(from, Some(&sample)).is_err());
                edit.alarm_review = Some(AlarmReview::SignalDisconnected);
                assert!(edit.approved(from, Some(&sample)).is_err());
                edit.alarm_review = Some(AlarmReview::OutputChecked);
                assert!(edit.approved(from, None).is_err());
                for (i, alarm) in Alarm::ALL.into_iter().enumerate() {
                    let mut values = sample;
                    let limit = from.get(Setting::AlarmLimit(alarm));
                    values[i].value = Some(limit);
                    assert_eq!(&edit.approved(from, Some(&values)).unwrap(), to);
                    values[i].value = Some(limit + if alarm.fires_below() { -1 } else { 1 });
                    assert!(edit.approved(from, Some(&values)).is_err());
                    values[i].value = None;
                    assert!(edit.approved(from, Some(&values)).is_err());
                }
            }
        }
    }

    #[test]
    fn standby_rejects_bad_limits_and_conflicting_flow_before_write() {
        use coldplate_proto::highflow::Status;
        let mut before = meter();
        before.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        let mut edit = alarm_edit(vec![change("system.standby.on-usb-suspend", 1)]);
        let mut status = Status {
            flow_decilitres_per_hour: Some(450),
            second_flow_decilitres_per_hour: Some(451),
            ..Status::default()
        };
        let after = edit.approved(&before, Some(&samples(&status))).unwrap();
        check_status(&before, &after, &status).unwrap();
        for (first, second) in [(450, Some(449)), (449, Some(450)), (450, None)] {
            status.flow_decilitres_per_hour = Some(first);
            status.second_flow_decilitres_per_hour = second;
            assert!(check_status(&before, &after, &status).is_err());
            assert!(edit.approved(&before, Some(&samples(&status))).is_err());
            let mut off = after.clone();
            off.set(Setting::Alarm(Alarm::Flow), 0).unwrap();
            let enable = alarm_edit(changes(&off, &after));
            assert!(enable.approved(&off, Some(&samples(&status))).is_err());
            assert!(check_status(&off, &after, &status).is_err());
        }
        let mut bytes = before.as_report().to_vec();
        bytes[0x29e..0x2a0].copy_from_slice(&10001_u16.to_be_bytes());
        seal_report(&mut bytes);
        let invalid = Settings::from_report(&bytes).unwrap();
        assert!(apply(&invalid, &edit.changes).is_err());
        edit.changes.push(change("display.rotate", 1));
        assert!(apply(&before, &edit.changes).is_err());
    }

    #[test]
    fn standby_needs_the_signal_disconnected_even_with_no_enabled_alarms() {
        for (mode, stop) in [(1, 1), (3, 0), (4, 0), (5, 0)] {
            let mut before = meter();
            before.set(Setting::SignalOutput, mode).unwrap();
            before.set(Setting::AlarmStopSignal, stop).unwrap();
            let mut edit = alarm_edit(vec![change("system.standby.without-aquabus", 1)]);
            let absent = samples(&Default::default());
            assert!(edit.approved(&before, Some(&absent)).is_err());
            edit.alarm_review = Some(AlarmReview::SignalDisconnected);
            let after = edit.approved(&before, Some(&absent)).unwrap();
            edit.changes = changes(&after, &before);
            assert_eq!(edit.approved(&after, Some(&absent)).unwrap(), before);
        }
    }

    #[test]
    fn alarm_write_and_undo_preserve_unrelated_bits_and_require_the_right_review() {
        let before = meter();
        let mut edit = alarm_edit(vec![
            change("alarm.flow", 1),
            change("alarm.internal", 1),
            change("alarm.external", 1),
            change("alarm.water-quality", 1),
            change("alarm.flow.limit", 500),
            change("alarm.internal.limit", 5000),
            change("alarm.external.limit", 5200),
            change("alarm.water-quality.limit", 2500),
            change("alarm.buzzer", 1),
            change("alarm.blink-led", 1),
            change("alarm.stop-signal", 1),
            change("alarm.startup-delay", 100),
            change("alarm.signal-output", 5),
        ]);
        let sample = readings();
        assert!(edit.approved(&before, Some(&sample)).is_err());
        edit.alarm_review = Some(AlarmReview::SignalDisconnected);
        let after = edit.approved(&before, Some(&sample)).unwrap();
        let mut bytes = before.as_report().to_vec();
        bytes[0x29a..0x2a7].copy_from_slice(&[
            0xf1, 0xaf, 0xff, 100, 0x01, 0xf4, 0x13, 0x88, 0x14, 0x50, 0x09, 0xc4, 5,
        ]);
        seal_report(&mut bytes);
        assert_eq!(bytes, after.as_report());
        let mut undo = alarm_edit(changes(&after, &before));
        assert!(undo.approved(&after, Some(&sample)).is_err());
        undo.alarm_review = edit.alarm_review;
        assert_eq!(undo.approved(&after, Some(&sample)).unwrap(), before);
    }

    #[test]
    fn alarm_changes_need_a_reading_on_the_safe_side_and_allow_switching_off() {
        let before = meter();
        for (i, alarm) in Alarm::ALL.into_iter().enumerate() {
            let key = Setting::Alarm(alarm).to_string();
            let mut sample = readings();
            let mut edit = alarm_edit(vec![change(&key, 1)]);
            assert!(edit.approved(&before, None).is_err());
            edit.alarm_review = None;
            assert!(edit.approved(&before, Some(&sample)).is_err());
            edit.alarm_review = Some(AlarmReview::OutputChecked);
            let limit = before.get(Setting::AlarmLimit(alarm));
            sample[i].value = Some(limit);
            let on = edit.approved(&before, Some(&sample)).unwrap();
            sample[i].value = Some(limit + if alarm.fires_below() { -1 } else { 1 });
            assert!(check_alarms(&before, &on, &sample).is_err());
            sample[i].value = None;
            assert!(edit.approved(&before, Some(&sample)).is_err());
            let action = alarm_edit(vec![change("alarm.buzzer", 1)]);
            assert!(action.approved(&on, Some(&sample)).is_err());
            let off = alarm_edit(vec![change(&key, 0)]);
            assert_eq!(off.approved(&on, Some(&sample)).unwrap(), before);
        }
    }

    #[test]
    fn alarms_reject_unknown_modes_mixed_edits_and_out_of_range_limits() {
        let before = meter();
        for changes in [
            vec![change("alarm.internal.limit", 499)],
            vec![change("alarm.water-quality.limit", 10001)],
            vec![change("alarm.external.limit", 10001)],
            vec![change("alarm.flow.limit", 10001)],
            vec![change("alarm.startup-delay", 4)],
            vec![change("alarm.startup-delay", 101)],
            vec![change("alarm.signal-output", 6)],
            vec![change("alarm.buzzer", 1), change("display.rotate", 1)],
        ] {
            assert!(apply(&before, &changes).is_err());
        }
        let mut bytes = before.as_report().to_vec();
        bytes[0x2a6] = 9;
        seal_report(&mut bytes);
        let unknown = Settings::from_report(&bytes).unwrap();
        assert!(apply(&unknown, &[change("alarm.buzzer", 1)]).is_err());
        assert!(apply(&unknown, &[change("display.rotate", 1)]).is_ok());
        assert!(apply(&unknown, &[change("sensor.internal.offset", 25)]).is_ok());
    }

    #[test]
    fn display_and_undo_keep_unknown_bits_and_all_sensor_settings() {
        let mut bytes = original().as_report().to_vec();
        bytes[6] = 61;
        bytes[10] = 1;
        bytes[0x15] = 0xc2;
        bytes[0x25] = 100;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let edits = [
            change("display.temperature-unit", 1),
            change("display.flow-unit", 2),
            change("display.page-change", 60),
            change("display.page1", 0),
            change("display.page4", 1),
            change("display.page16", 1),
            change("display.brightness", 2),
            change("display.idle-brightness", 3),
            change("display.rotate", 1),
            change("display.invert", 1),
            change("display.auto-invert", 1),
            change("display.keys", 0),
            change("display.menu-lock", 1),
            change("display.chart4.source", 6),
            change("display.chart4.interval", 1),
        ];
        let after = apply(&before, &edits).unwrap();
        bytes[3] = 1;
        bytes[4] = 2;
        bytes[6] = 60;
        bytes[9..11].copy_from_slice(&[0x80, 0x08]);
        bytes[15] = 2;
        bytes[16] = 3;
        bytes[0x15] = 0xff;
        bytes[0x22..0x26].copy_from_slice(&[0, 6, 0, 1]);
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        let restored = apply(&after, &changes(&after, &before)).unwrap();
        assert_eq!(restored.as_report(), before.as_report());
    }

    #[test]
    fn display_refuses_empty_rotation_unknown_codes_and_unrelated_writes() {
        let mut bytes = original().as_report().to_vec();
        bytes[6] = 10;
        bytes[10] = 1;
        bytes[0x19] = 10;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        for edits in [
            vec![change("display.page1", 0)],
            vec![change("display.flow-unit", 1)],
            vec![change("display.page-change", 2)],
            vec![change("display.page-change", 62)],
            vec![change("display.chart1.source", 7)],
            vec![change("display.chart1.interval", 5)],
            vec![change("display.chart2.interval", 50)],
            vec![change("display.page4", 1), change("display.page04", 0)],
            vec![
                change("display.page2", 1),
                change("sensor.external.offset", 125),
            ],
            vec![change("display.brightness", 2), change("alarm.flow", 1)],
        ] {
            assert!(apply(&before, &edits).is_err());
        }
        for interval in [1, 50, 100, 300, 600, 3000, 6000] {
            assert!(apply(&before, &[change("display.chart1.interval", interval)]).is_ok());
        }
    }

    #[test]
    fn calibration_and_undo_preserve_every_other_byte() {
        let before = original();
        let edits = [
            change("sensor.internal.offset", -1500),
            change("sensor.external.offset", 1500),
            change("flow.connector", 1),
            change("flow.coolant", 1),
            change("flow.point1.correction", -5000),
            change("flow.point10.correction", 5000),
            change("flow.point1.rate", 0),
            change("flow.point10.rate", 7500),
            change("water-quality.full-at", 140),
            change("water-quality.zero-at", 550),
        ];
        let after = apply(&before, &edits).unwrap();
        let mut expected = before.as_report().to_vec();
        expected[0x2b..0x33].copy_from_slice(&[0xfa, 0x24, 0x05, 0xdc, 1, 1, 0xec, 0x78]);
        expected[0x43..0x47].copy_from_slice(&[0x13, 0x88, 0, 0]);
        expected[0x57..0x59].copy_from_slice(&[0x1d, 0x4c]);
        expected[0x292..0x296].copy_from_slice(&[0, 140, 2, 38]);
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        let restored = apply(&after, &changes(&after, &before)).unwrap();
        assert_eq!(restored.as_report(), before.as_report());
    }

    #[test]
    fn flow_calibration_and_its_restore_need_the_alarm_off_in_both_reports() {
        let before = original();
        let mut alarm = before.clone();
        alarm.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        assert!(check_flow_calibration(&before, &alarm).is_ok());
        let points = CalibrationPoint::all().flat_map(|point| {
            [
                Setting::CalibrationRate(point),
                Setting::CalibrationCorrection(point),
            ]
        });
        for field in [Setting::Coolant, Setting::Connector]
            .into_iter()
            .chain(points)
        {
            let mut changed = before.clone();
            changed.set(field, before.get(field) + 1).unwrap();
            assert!(check_flow_calibration(&before, &changed).is_ok());
            assert!(check_flow_calibration(&changed, &before).is_ok());
            assert!(check_flow_calibration(&alarm, &changed).is_err());
            assert!(check_flow_calibration(&changed, &alarm).is_err());
            changed.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
            assert!(check_flow_calibration(&alarm, &changed).is_err());
        }
    }

    #[test]
    fn calibration_rejects_unsafe_or_unrelated_writes() {
        let mut before = original();
        for edits in [
            vec![],
            vec![change("flow.coolant", 0)],
            vec![
                change("alarm.flow", 1),
                change("sensor.internal.offset", 10),
            ],
            vec![change("flow.connector", 2)],
            vec![change("flow.point2.rate", 200)],
            vec![change("sensor.internal.offset", -1501)],
            vec![change("flow.point1.correction", 5001)],
            vec![change("water-quality.full-at", 500)],
            vec![
                change("flow.point1.rate", 126),
                change("flow.point1.rate", 135),
            ],
        ] {
            assert!(apply(&before, &edits).is_err());
        }
        before.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        assert!(apply(&before, &[change("flow.connector", 1)]).is_err());
        assert!(apply(&before, &[change("flow.point2.rate", 410)]).is_err());
        assert!(apply(&before, &[change("sensor.external.offset", 125)]).is_ok());
    }
}
