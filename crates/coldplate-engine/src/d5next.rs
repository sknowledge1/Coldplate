use std::fs;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use coldplate_device::d5next::D5Next;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::d5next::{Edit, Snapshot, fan_changes};
use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::{Event, HostSensorInfo, Unit};
use coldplate_proto::d5next::{
    FanField, SOFTWARE_SENSOR_COUNT, STATUS_REPORT_ID, Settings, Status, USB_PRODUCT_ID,
};

use crate::readings::{Slot, Source, SpeedInput};
use crate::reviews::{Requests, Review};
use crate::usb_readings::{self, Report};

impl Report for Status {
    type Feeder = ();
    const NAME: &'static str = "D5 NEXT";
    const PRODUCT: u16 = USB_PRODUCT_ID;
    const ID: u8 = STATUS_REPORT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        D5Next::select(nodes, Some(serial))
    }

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        let status = Status::parse(report).map_err(|e| e.to_string())?;
        D5Next::confirm(serial, report)?;
        if status.firmware <= 1 {
            return Err(tr("Wait for the D5 NEXT to finish starting."));
        }
        Ok(status)
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 17] {
    let whole = |value: u16| Some(i64::from(value) * 100);
    let centi = |value: u16| Some(i64::from(value));
    [
        (
            "coolant",
            tr_later("Coolant temperature"),
            Unit::Celsius,
            s.coolant_centidegrees.map(i64::from),
        ),
        (
            "flow",
            tr_later("Flow"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour.map(|v| i64::from(v) * 10),
        ),
        (
            "pump/speed",
            tr_later("Pump speed"),
            Unit::Rpm,
            whole(s.pump.rpm),
        ),
        (
            "pump/output",
            tr_later("Pump output"),
            Unit::Percent,
            centi(s.pump.power_centipercent),
        ),
        (
            "pump/voltage",
            tr_later("Pump voltage"),
            Unit::Volt,
            centi(s.pump.voltage_centivolts),
        ),
        (
            "pump/current",
            tr_later("Pump current"),
            Unit::Milliampere,
            whole(s.pump.current_milliamps),
        ),
        (
            "pump/power",
            tr_later("Pump power"),
            Unit::Watt,
            centi(s.pump.power_centiwatts),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            whole(s.fan.rpm),
        ),
        (
            "fan/output",
            tr_later("Fan output"),
            Unit::Percent,
            centi(s.fan.power_centipercent),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            centi(s.fan.voltage_centivolts),
        ),
        (
            "fan/current",
            tr_later("Fan current"),
            Unit::Milliampere,
            whole(s.fan.current_milliamps),
        ),
        (
            "fan/power",
            tr_later("Fan power"),
            Unit::Watt,
            centi(s.fan.power_centiwatts),
        ),
        (
            "supply12",
            tr_later("12 V supply"),
            Unit::Volt,
            centi(s.supply_12v_centivolts),
        ),
        (
            "supply5",
            tr_later("5 V supply"),
            Unit::Volt,
            centi(s.supply_5v_centivolts),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            whole(s.firmware),
        ),
        (
            "starts",
            tr_later("Power-ups"),
            Unit::Number,
            Some(i64::from(s.power_cycles) * 100),
        ),
        (
            "alarms",
            tr_later("Alarm word"),
            Unit::Number,
            s.alarm_word.map(|v| i64::from(v) * 100),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::d5next(serial);
    let software: Vec<_> = (0..SOFTWARE_SENSOR_COUNT)
        .map(|n| source.info(Slot::Software(n)))
        .collect();
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
        .chain(software)
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
        .chain((0..SOFTWARE_SENSOR_COUNT).map(move |i| status?.software_sensors[i].map(i64::from)))
}

pub(crate) type Watch = usb_readings::Watch<Status>;

impl Watch {
    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn fresh(&self, serial: &str) -> bool {
        self.readers.get(serial).is_some_and(|r| {
            r.last.elapsed() <= Duration::from_secs(3)
                && r.status
                    .as_ref()
                    .is_some_and(|s| s.firmware >= coldplate_proto::versions::FIRST_RUNNING)
        })
    }

    pub fn sample(&mut self, host: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for serial in &self.listed {
            let Some(reader) = self.readers.get_mut(serial) else {
                continue;
            };
            let fresh = std::mem::take(&mut reader.fresh);
            let status = reader.current();
            host.extend(values(status));
            let id = crate::readings::serial_id(serial);
            for channel in coldplate_proto::d5next::Channel::ALL {
                let rpm = status
                    .filter(|_| fresh)
                    .map(|s| u32::from(s.channel(channel).rpm));
                speeds.push(SpeedInput::new(
                    format!("host/d5next/{id}/{}/speed", channel.key()),
                    rpm,
                ));
            }
        }
    }
}

fn changed() -> String {
    tr("The D5 NEXT changed or disconnected. Read its settings again.")
}

#[derive(Default)]
pub(crate) struct SettingsWorker {
    requests: Requests<Snapshot>,
    awake: Arc<()>,
}

impl SettingsWorker {
    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        edit: Option<Edit>,
        folder: &Path,
    ) -> Result<(), String> {
        if self.requests.busy(&serial) {
            return Err(tr(
                "This D5 NEXT is busy. Wait for it to finish and read it again.",
            ));
        }
        let found = D5Next::selected(Some(&serial))?;
        let review = self.requests.reviews.remove(&(client, serial.clone()));
        let write = if let Some(edit) = edit {
            let (_, old) = review
                .filter(|(read, old)| *read == edit.read() && old.found == found)
                .ok_or_else(changed)?;
            edit.apply(&old.snapshot)?;
            self.requests.reviews.retain(|(_, s), _| *s != serial);
            Some((old.snapshot, edit))
        } else {
            None
        };
        let awake = Arc::downgrade(&self.awake);
        let folder = folder.to_owned();
        self.requests
            .start(client, serial, query, write.is_some(), move || {
                run(found, awake, &folder, write)
            })
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.requests.answers(
            &mut answers,
            |serial, query, result| Event::D5NextSettings {
                serial,
                query,
                result,
            },
            changed,
            uncertain,
        );
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.requests.left(client);
    }

    pub fn invalidate(&mut self) {
        self.awake = Arc::new(());
        self.requests.reviews.clear();
    }

    pub fn finish(&mut self) {
        self.requests.finish();
    }
}

fn uncertain() -> String {
    tr(
        "The D5 NEXT save is unconfirmed. Check cooling and read the pump again before making another change.",
    )
}

fn read(
    device: &mut D5Next,
    found: &Found,
    awake: &Weak<()>,
) -> Result<(Status, Settings), String> {
    let report = device
        .fresh_status_report(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    let status = Status::decode(&report, &found.serial)?;
    let same =
        || awake.strong_count() > 0 && D5Next::selected(Some(&found.serial)).as_ref() == Ok(found);
    if !same() {
        return Err(changed());
    }
    let settings = device.read_settings().map_err(|e| e.to_string())?;
    if !same() {
        return Err(changed());
    }
    Ok((status, settings))
}

fn only_fan_changed(before: &Settings, after: &Settings) -> bool {
    let mut copy = before.clone();
    for field in FanField::all() {
        let value = field.get(after);
        if field.get(before) != value && copy.set_fan(field, value).is_err() {
            return false;
        }
    }
    copy == *after
}

fn only_offset_changed(before: &Settings, after: &Settings) -> bool {
    before == after
        || before
            .with_offset(after.coolant_correction_centidegrees())
            .as_ref()
            == Ok(after)
}

fn previous(bytes: &[u8], current: &Settings, fan: bool) -> Option<Settings> {
    let (before, after) = bytes.split_at_checked(current.as_report().len())?;
    let before = Settings::from_report(before).ok()?;
    let after = Settings::from_report(after).ok()?;
    let matches = if fan {
        only_fan_changed(&before, &after) && only_offset_changed(&after, current)
    } else {
        only_offset_changed(&before, &after) && only_fan_changed(&after, current)
    };
    (matches && before != after).then_some(before)
}

fn keep(
    folder: &Path,
    name: &str,
    pending: &Path,
    before: &Settings,
    after: &Settings,
) -> std::io::Result<()> {
    use crate::profiles::{keep_found, write_whole};
    keep_found(folder, name, before.as_report())?;
    let dir = folder.join(name);
    let original = dir.join("original.bin");
    if !original.try_exists()? {
        write_whole(&original, before.as_report())?;
    }
    Settings::from_report(&fs::read(original)?).map_err(std::io::Error::other)?;
    let pair = [before.as_report(), after.as_report()].concat();
    write_whole(pending, &pair)
}

fn run(
    found: Found,
    awake: Weak<()>,
    folder: &Path,
    write: Option<(Snapshot, Edit)>,
) -> Result<Review<Snapshot>, String> {
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| tr("The D5 NEXT has no hidraw device file."))?;
    let mut device = if write.is_some() {
        D5Next::open_read_write(node)
    } else {
        D5Next::open_read_only(node)
    }
    .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))?;
    let (status, current) = read(&mut device, &found, &awake)?;
    let name = format!("d5next-{}-{}", found.serial, status.firmware);
    let dir = folder.join(&name);
    let (status, current) = if let Some((review, edit)) = write {
        let stem = match edit {
            Edit::Calibration(_) => "last",
            Edit::Fan(_) => "fan",
        };
        let pending = dir.join(format!("{stem}.pending"));
        let check = |live: &Status, actual: &Settings, expected: &Settings| {
            if live.firmware != review.firmware
                || live.power_cycles != review.power_cycles
                || actual != expected
            {
                return Err(changed());
            }
            Ok(())
        };
        let before = review.current().ok_or_else(changed)?;
        check(&status, &current, &before)?;
        let after = edit.apply(&Snapshot::new(&status, &current))?;
        keep(folder, &name, &pending, &before, &after).map_err(|e| {
            trf(
                "Could not back up the D5 NEXT settings. Nothing was written. {0}",
                &[&e],
            )
        })?;
        let (live, actual) = read(&mut device, &found, &awake)?;
        check(&live, &actual, &before)?;
        edit.apply(&Snapshot::new(&live, &actual))?;
        device
            .write_settings(&after)
            .map_err(|e| format!("{} {e}", uncertain()))?;
        fs::rename(pending, dir.join(format!("{stem}.bin")))
            .map_err(|e| format!("{} {e}", uncertain()))?;
        thread::sleep(coldplate_device::octo::SAVE_DELAY);
        let verify = |device: &mut D5Next| {
            let (live, actual) = read(device, &found, &awake).map_err(|_| uncertain())?;
            check(&live, &actual, &after).map_err(|_| uncertain())?;
            Snapshot::new(&live, &actual)
                .check_coolant(&actual)
                .map_err(|e| format!("{} {e}", uncertain()))?;
            Ok::<_, String>((live, actual))
        };
        verify(&mut device)?;
        device.save().map_err(|e| format!("{} {e}", uncertain()))?;
        verify(&mut device)?
    } else {
        (status, current)
    };
    let mut snapshot = Snapshot::new(&status, &current);
    let undo = |stem: &str, fan| {
        ["bin", "pending"].into_iter().find_map(|ext| {
            previous(
                &fs::read(dir.join(format!("{stem}.{ext}"))).ok()?,
                &current,
                fan,
            )
        })
    };
    snapshot.previous = undo("last", false).map(|old| old.coolant_correction_centidegrees());
    if let Some(old) = undo("fan", true) {
        snapshot.previous_fan = fan_changes(&current, &old);
    }
    if let Some(old) = fs::read(dir.join("original.bin"))
        .ok()
        .and_then(|bytes| Settings::from_report(&bytes).ok())
    {
        snapshot.original = Some(old.coolant_correction_centidegrees());
        snapshot.original_fan = fan_changes(&current, &old);
    }
    Ok(Review { found, snapshot })
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    #[test]
    fn undo_only_offers_the_offset_from_a_matching_pair_of_reports() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        seal_report(&mut report);
        let before = Settings::from_report(&report)
            .unwrap()
            .with_offset(-45)
            .unwrap();
        let after = before.with_offset(100).unwrap();
        let mut pair = [before.as_report(), after.as_report()].concat();
        let mut fan = after.clone();
        fan.set_fan(FanField::Power, 5150).unwrap();
        let fan_pair = [after.as_report(), fan.as_report()].concat();
        assert_eq!(previous(&fan_pair, &fan, true), Some(after.clone()));
        assert_eq!(previous(&fan_pair, &after, true), None);
        assert_eq!(
            previous(&fan_pair, &fan.with_offset(25).unwrap(), true),
            Some(after.clone())
        );
        assert_eq!(previous(&fan_pair, &fan, false), None);
        assert_eq!(previous(&pair, &fan, false), Some(before.clone()));
        assert_eq!(previous(&pair, &after, false), Some(before.clone()));
        assert_eq!(previous(&pair, &after, true), None);
        assert_eq!(previous(&pair, &before, false), None);
        assert_eq!(previous(&pair[..40], &after, false), None);
        pair[300] ^= 8;
        assert_eq!(previous(&pair, &after, false), None);
        seal_report(&mut pair[..SETTINGS_REPORT_LEN]);
        assert_eq!(previous(&pair, &after, false), None);
    }
}
