use std::fs;
use std::path::Path;
use std::sync::Weak;
use std::thread;
use std::time::Duration;

use coldplate_device::d5next::D5Next;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::d5next::{Edit, Lighting, Snapshot, fan_changes, pump_changes};
use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::{Event, HostSensorInfo, Unit};
use coldplate_proto::d5next::{
    Channel, FanField, SOFTWARE_SENSOR_COUNT, STATUS_REPORT_ID, Settings, Status, USB_PRODUCT_ID,
};

use crate::readings::{Slot, Source, SpeedInput};
use crate::reviews::{Operation, Requests};
use crate::usb_readings::{self, InputReport, Report};

impl Report for Status {
    type Feeder = ();
    const NAME: &'static str = "D5 NEXT";
    const PRODUCT: u16 = USB_PRODUCT_ID;
    type Input = coldplate_device::hidraw::Hidraw;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        D5Next::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        let status = Status::parse(report).map_err(|e| e.to_string())?;
        D5Next::confirm(serial, report)?;
        if status.firmware <= 1 {
            return Err(tr("Wait for the D5 NEXT to finish starting."));
        }
        Ok(status)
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

#[derive(Clone)]
enum Failure {
    Refused(String),
    Unconfirmed(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Refused(message)
    }
}

#[derive(Default)]
pub(crate) struct SettingsWorker {
    requests: Requests<Snapshot, Failure>,
}

impl SettingsWorker {
    pub fn look(&mut self, nodes: &[Found]) {
        self.requests.look::<Status>(nodes);
    }

    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        edit: Option<Edit>,
        folder: &Path,
    ) -> Result<(), String> {
        let found = D5Next::selected(Some(&serial))?;
        let Some(mut request) = self.requests.request(
            client,
            found,
            query,
            Operation::settings(edit.is_some()),
            || tr("This D5 NEXT is busy. Wait for it to finish and read it again."),
        )?
        else {
            return Ok(());
        };
        let write = if let Some(edit) = edit {
            let (_, old) = request.review(edit.read()).ok_or_else(changed)?;
            edit.apply(&old)?;
            Some((old, edit))
        } else {
            None
        };
        let folder = folder.to_owned();
        request.spawn(move |found, awake| run(found, awake, &folder, write))
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.requests.answers(
            &mut answers,
            |serial, query, result| Event::D5NextSettings {
                serial,
                query,
                no_write: matches!(result, Err(Failure::Refused(_))),
                result: result.map_err(|error| match error {
                    Failure::Refused(message) | Failure::Unconfirmed(message) => message,
                }),
            },
            || Failure::Refused(changed()),
            || Failure::Unconfirmed(uncertain()),
        );
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.requests.left(client);
    }

    pub fn invalidate(&mut self) {
        self.requests.invalidate();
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

fn uncertain_limit() -> String {
    tr(
        "The D5 NEXT alarm limit change is unconfirmed. The new limit may be active and may persist after a restart. Check cooling and read the pump again before making another change.",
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
        || D5Next::selected(Some(&found.serial)).as_ref() == Ok(found) && awake.strong_count() > 0;
    if !same() {
        return Err(changed());
    }
    let settings = device.read_settings().map_err(|e| e.to_string())?;
    if !same() {
        return Err(changed());
    }
    Ok((status, settings))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Calibration,
    AlarmLimit,
    Fan,
    Pump,
    Lighting,
}

impl Group {
    const ALL: [Self; 5] = [
        Self::Calibration,
        Self::AlarmLimit,
        Self::Fan,
        Self::Pump,
        Self::Lighting,
    ];

    fn same_choices(self, reviewed: &Snapshot, current: &Snapshot) -> bool {
        match self {
            Self::Fan => {
                reviewed.previous_fan == current.previous_fan
                    && reviewed.original_fan == current.original_fan
            }
            Self::Pump => {
                reviewed.previous_pump == current.previous_pump
                    && reviewed.original_pump == current.original_pump
            }
            _ => true,
        }
    }

    fn stem(self) -> &'static str {
        match self {
            Self::Calibration => "last",
            Self::AlarmLimit => "alarm",
            Self::Fan => "fan",
            Self::Pump => "pump",
            Self::Lighting => "lighting",
        }
    }

    fn copy(self, from: &Settings, to: &mut Settings) -> Option<()> {
        match self {
            Self::Calibration => {
                let offset = from.coolant_correction_centidegrees();
                if to.coolant_correction_centidegrees() != offset {
                    *to = to.with_offset(offset).ok()?;
                }
            }
            Self::AlarmLimit => {
                let limit = from.alarm_coolant_limit_centidegrees();
                if to.alarm_coolant_limit_centidegrees() != limit {
                    *to = to.restoring_alarm_limit(limit).ok()?;
                }
            }
            Self::Fan | Self::Pump => {
                let channel = if self == Self::Fan {
                    Channel::Fan
                } else {
                    Channel::Pump
                };
                for field in FanField::all() {
                    let value = field.get_on(channel, from);
                    if field.get_on(channel, to) != value {
                        to.set_control(channel, field, value).ok()?;
                    }
                }
            }
            Self::Lighting => *to = Lighting::from(from).apply_to(to).ok()?,
        }
        Some(())
    }
}

fn previous(bytes: &[u8], current: &Settings, group: Group) -> Option<Settings> {
    let (before, after) = bytes.split_at_checked(current.as_report().len())?;
    let before = Settings::from_report(before).ok()?;
    let after = Settings::from_report(after).ok()?;
    let mut check = before.clone();
    group.copy(&after, &mut check)?;
    if before == after || check != after {
        return None;
    }
    for other in Group::ALL {
        if other != group {
            other.copy(current, &mut check)?;
        }
    }
    (check == *current).then_some(before)
}

fn recall(dir: &Path, current: &Settings, snapshot: &mut Snapshot) {
    let undo = |group: Group| {
        let stem = group.stem();
        ["pending", "bin"].into_iter().find_map(|ext| {
            previous(
                &fs::read(dir.join(format!("{stem}.{ext}"))).ok()?,
                current,
                group,
            )
        })
    };
    snapshot.previous = undo(Group::Calibration).map(|old| old.coolant_correction_centidegrees());
    snapshot.previous_alarm_limit =
        undo(Group::AlarmLimit).map(|old| old.alarm_coolant_limit_centidegrees());
    if let Some(old) = undo(Group::Fan) {
        snapshot.previous_fan = fan_changes(current, &old);
    }
    if let Some(old) = undo(Group::Pump) {
        snapshot.previous_pump = pump_changes(current, &old);
    }
    if let Some(old) = undo(Group::Lighting) {
        snapshot.previous_lighting = Lighting::recovery(current, &old);
    }
    if let Some(old) = fs::read(dir.join("original.bin"))
        .ok()
        .and_then(|bytes| Settings::from_report(&bytes).ok())
    {
        snapshot.original = Some(old.coolant_correction_centidegrees());
        let limit = old.alarm_coolant_limit_centidegrees();
        snapshot.original_alarm_limit = current.restoring_alarm_limit(limit).ok().map(|_| limit);
        snapshot.original_fan = fan_changes(current, &old);
        snapshot.original_pump = pump_changes(current, &old);
        snapshot.original_lighting = Lighting::recovery(current, &old);
    }
}

fn keep(
    folder: &Path,
    name: &str,
    group: Group,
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
    Settings::from_report(&fs::read(&original)?).map_err(std::io::Error::other)?;
    if pending.try_exists()? && previous(&fs::read(pending)?, before, group).is_some() {
        fs::rename(pending, pending.with_extension("bin"))?;
    }
    let pair = [before.as_report(), after.as_report()].concat();
    write_whole(pending, &pair)?;
    fs::File::open(original)?.sync_all()?;
    fs::File::open(pending)?.sync_all()?;
    fs::File::open(dir)?.sync_all()?;
    fs::File::open(folder)?.sync_all()?;
    if let Some(parent) = folder.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Revision {
    device: u64,
    inode: u64,
    seconds: i64,
    nanos: i64,
}

fn recovery_files(
    dir: &Path,
    stem: &str,
) -> Result<(Revision, Revision, Option<Revision>), String> {
    use std::os::unix::fs::MetadataExt;
    let revision = |path: &Path| match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(Revision {
            device: meta.dev(),
            inode: meta.ino(),
            seconds: meta.ctime(),
            nanos: meta.ctime_nsec(),
        })),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(changed()),
    };
    let original = revision(&dir.join("original.bin"))?.ok_or_else(changed)?;
    let pending = revision(&dir.join(format!("{stem}.pending")))?.ok_or_else(changed)?;
    let previous = revision(&dir.join(format!("{stem}.bin")))?;
    Ok((original, pending, previous))
}

fn confirm_edit(
    edit: &Edit,
    mut known: Snapshot,
    expected: &Settings,
    refresh: impl FnOnce() -> Result<Status, String>,
) -> Result<(), String> {
    if edit.apply(&known)? != *expected {
        return Err(changed());
    }
    let latest = refresh()?;
    known.coolant = latest.coolant_centidegrees;
    known.alarms = latest.alarm_word;
    if edit.apply(&known)? != *expected {
        return Err(changed());
    }
    Ok(())
}

pub(crate) fn open(node: &Path, writing: bool) -> Result<D5Next, String> {
    D5Next::open_for_service(node, writing)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

fn run(
    found: Found,
    awake: Weak<()>,
    folder: &Path,
    write: Option<(Snapshot, Edit)>,
) -> Result<Snapshot, Failure> {
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| tr("The D5 NEXT has no hidraw device file."))?;
    let mut device = open(node, write.is_some())?;
    let (status, current) = read(&mut device, &found, &awake)?;
    let name = format!("d5next-{}-{}", found.serial, status.firmware);
    let dir = folder.join(&name);
    let (status, current) = if let Some((review, edit)) = write {
        let group = match edit {
            Edit::Calibration(_) => Group::Calibration,
            Edit::AlarmLimit(_) => Group::AlarmLimit,
            Edit::Fan(_) => Group::Fan,
            Edit::Pump(_) => Group::Pump,
            Edit::Lighting(_) => Group::Lighting,
        };
        let unsure: fn() -> String = if group == Group::AlarmLimit {
            uncertain_limit
        } else {
            uncertain
        };
        let stem = group.stem();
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
        let reviewed_snapshot = |live: &Status, actual: &Settings| {
            check(live, actual, &before)?;
            let mut known = Snapshot::new(live, actual);
            recall(&dir, actual, &mut known);
            if !group.same_choices(&review, &known) {
                return Err(changed());
            }
            Ok(known)
        };
        let after = edit.apply(&reviewed_snapshot(&status, &current)?)?;
        keep(folder, &name, group, &pending, &before, &after).map_err(|e| {
            trf(
                "Could not back up the D5 NEXT settings. Nothing was written. {0}",
                &[&e],
            )
        })?;
        let staged = recovery_files(&dir, stem)?;
        let (live, actual) = read(&mut device, &found, &awake)?;
        let known = reviewed_snapshot(&live, &actual)?;
        confirm_edit(&edit, known, &after, || {
            let (latest, settings) = read(&mut device, &found, &awake)?;
            check(&latest, &settings, &before)?;
            Ok(latest)
        })?;
        if recovery_files(&dir, stem)? != staged
            || D5Next::selected(Some(&found.serial)).as_ref() != Ok(&found)
            || awake.strong_count() == 0
        {
            return Err(changed().into());
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to write a D5 NEXT's settings"
        )]
        device
            .write_settings(&after)
            .map_err(|e| Failure::Unconfirmed(format!("{} {e}", unsure())))?;
        fs::rename(pending, dir.join(format!("{stem}.bin")))
            .and_then(|_| fs::File::open(&dir)?.sync_all())
            .map_err(|e| Failure::Unconfirmed(format!("{} {e}", unsure())))?;
        thread::sleep(coldplate_device::octo::SAVE_DELAY);
        let verify = |device: &mut D5Next, before_save: bool| {
            let (live, actual) =
                read(device, &found, &awake).map_err(|_| Failure::Unconfirmed(unsure()))?;
            check(&live, &actual, &after).map_err(|_| Failure::Unconfirmed(unsure()))?;
            let state = Snapshot::new(&live, &actual);
            if group == Group::AlarmLimit {
                state.check_alarm_state(&actual).and_then(|coolant| {
                    if before_save {
                        Snapshot::check_alarm_margin(
                            coolant,
                            before.alarm_coolant_limit_centidegrees(),
                            actual.alarm_coolant_limit_centidegrees(),
                        )?;
                    }
                    Ok(())
                })
            } else {
                state.check_coolant(&actual).map(|_| ())
            }
            .map_err(|e| Failure::Unconfirmed(format!("{} {e}", unsure())))?;
            Ok::<_, Failure>((live, actual))
        };
        verify(&mut device, true)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the save that follows a D5 NEXT settings write"
        )]
        device
            .save()
            .map_err(|e| Failure::Unconfirmed(format!("{} {e}", unsure())))?;
        verify(&mut device, false)?
    } else {
        (status, current)
    };
    let mut snapshot = Snapshot::new(&status, &current);
    recall(&dir, &current, &mut snapshot);
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    #[test]
    fn alarm_undo_keeps_the_latest_matching_pair_across_failed_writes() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("demo");
        fs::create_dir(&dir).unwrap();
        let pending = dir.join("alarm.pending");
        let saved = dir.join("alarm.bin");
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let pair = |limit| {
            let from = current.with_alarm_limit(limit).unwrap();
            [from.as_report(), current.as_report()].concat()
        };
        let recalled = || {
            let mut snapshot = Snapshot::new(&Status::default(), &current);
            snapshot.firmware = 1019;
            snapshot.alarms = Some(0);
            snapshot.coolant = Some(3200);
            recall(&dir, &current, &mut snapshot);
            snapshot
        };
        fs::write(&saved, pair(4000)).unwrap();
        fs::write(&pending, pair(5000)).unwrap();
        let snapshot = recalled();
        assert_eq!(snapshot.previous_alarm_limit, Some(5000));
        let next = current.with_alarm_limit(4700).unwrap();
        keep(
            root.path(),
            "demo",
            Group::AlarmLimit,
            &pending,
            &current,
            &next,
        )
        .unwrap();
        assert_eq!(fs::read(&saved).unwrap(), pair(5000));
        assert_eq!(recalled().previous_alarm_limit, Some(5000));
        let previous = coldplate_ipc::d5next::LimitSource::Previous;
        snapshot.alarm_limit(5000, previous).unwrap();
        fs::remove_file(saved).unwrap();
        assert!(recalled().alarm_limit(5000, previous).is_err());
        assert_eq!(recalled().original_alarm_limit, Some(4500));
        bytes[0x324..0x326].copy_from_slice(&i16::MAX.to_be_bytes());
        seal_report(&mut bytes);
        fs::write(dir.join("original.bin"), bytes).unwrap();
        let original = recalled();
        assert_eq!(original.original_alarm_limit, None);
        assert_eq!(original.original, Some(0));
    }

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
        assert_eq!(previous(&fan_pair, &fan, Group::Fan), Some(after.clone()));
        assert_eq!(previous(&fan_pair, &after, Group::Fan), None);
        assert_eq!(
            previous(&fan_pair, &fan.with_offset(25).unwrap(), Group::Fan),
            Some(after.clone())
        );
        assert_eq!(previous(&fan_pair, &fan, Group::Calibration), None);
        assert_eq!(
            previous(&pair, &fan, Group::Calibration),
            Some(before.clone())
        );
        assert_eq!(
            previous(&pair, &after, Group::Calibration),
            Some(before.clone())
        );
        assert_eq!(previous(&pair, &after, Group::Fan), None);
        assert_eq!(previous(&pair, &before, Group::Calibration), None);
        assert_eq!(previous(&pair[..40], &after, Group::Calibration), None);
        let mut light = Lighting::from(&fan);
        light.enabled = false;
        light.brightness = 157;
        let dim = light.apply_to(&fan).unwrap();
        let lights = [fan.as_report(), dim.as_report()].concat();
        let mut later = dim.with_offset(25).unwrap();
        later.set_fan(FanField::Power, 5550).unwrap();
        assert_eq!(previous(&pair, &dim, Group::Calibration), Some(before));
        assert_eq!(previous(&fan_pair, &dim, Group::Fan), Some(after.clone()));
        assert_eq!(
            previous(&lights, &later, Group::Lighting),
            Some(fan.clone())
        );
        assert_eq!(previous(&lights, &fan, Group::Lighting), None);
        assert_eq!(previous(&lights, &dim, Group::Fan), None);
        let mixed = [after.as_report(), dim.as_report()].concat();
        assert_eq!(previous(&mixed, &dim, Group::Lighting), None);
        let mut unrelated = later.as_report().to_vec();
        unrelated[239] ^= 4;
        seal_report(&mut unrelated);
        assert_eq!(
            previous(
                &lights,
                &Settings::from_report(&unrelated).unwrap(),
                Group::Lighting
            ),
            None
        );
        pair[300] ^= 8;
        assert_eq!(previous(&pair, &after, Group::Calibration), None);
        seal_report(&mut pair[..SETTINGS_REPORT_LEN]);
        assert_eq!(previous(&pair, &after, Group::Calibration), None);
    }

    #[test]
    fn a_new_recovery_choice_invalidates_only_its_own_output_review() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let mut reviewed = Snapshot::new(&Status::default(), &current);
        bytes[0x43] = 100;
        bytes[0x98] = 100;
        seal_report(&mut bytes);
        let saved = Settings::from_report(&bytes).unwrap();
        reviewed.original_fan = fan_changes(&current, &saved);
        reviewed.original_pump = pump_changes(&current, &saved);
        reviewed.previous_fan = reviewed.original_fan.clone();
        reviewed.previous_pump = reviewed.original_pump.clone();
        for group in [Group::Fan, Group::Pump] {
            assert!(group.same_choices(&reviewed, &reviewed));
            for channel in [Group::Fan, Group::Pump] {
                for previous in [false, true] {
                    let mut changed = reviewed.clone();
                    match (channel, previous) {
                        (Group::Fan, false) => changed.original_fan.clear(),
                        (Group::Fan, true) => changed.previous_fan.clear(),
                        (Group::Pump, false) => changed.original_pump.clear(),
                        (Group::Pump, true) => changed.previous_pump.clear(),
                        _ => unreachable!(),
                    }
                    assert_eq!(group.same_choices(&reviewed, &changed), group != channel);
                }
            }
        }
    }

    #[test]
    fn original_temperature_controls_need_the_same_source_on_their_own_channel() {
        let dir = tempfile::tempdir().unwrap();
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        let status = Status {
            firmware: 1019,
            coolant_centidegrees: Some(2800),
            ..Default::default()
        };
        for base in [0x41, 0x96] {
            report[base + 4] = 3;
            report[base + 5..base + 7].copy_from_slice(&3200_i16.to_be_bytes());
            for point in 0..16 {
                let index = base + 0x15 + 2 * point;
                report[index..index + 2]
                    .copy_from_slice(&(2000 + 100 * point as i16).to_be_bytes());
            }
        }
        for mode in [0, 1, 2] {
            report[0x41] = mode;
            report[0x96] = mode;
            seal_report(&mut report);
            fs::write(dir.path().join("original.bin"), report).unwrap();
            for (fan, pump) in [(1, 1), (1, 3), (3, 1), (3, 3)] {
                let mut live = report;
                live[0x41] = 0;
                live[0x96] = 0;
                live[0x45] = fan;
                live[0x9a] = pump;
                live[0x43] = 100;
                live[0x98] = 100;
                seal_report(&mut live);
                let current = Settings::from_report(&live).unwrap();
                let mut snapshot = Snapshot::new(&status, &current);
                recall(dir.path(), &current, &mut snapshot);
                for (base, source, changes, restored) in [
                    (
                        0x41,
                        fan,
                        &snapshot.original_fan,
                        snapshot.fan(&snapshot.original_fan),
                    ),
                    (
                        0x96,
                        pump,
                        &snapshot.original_pump,
                        snapshot.pump(&snapshot.original_pump),
                    ),
                ] {
                    if mode != 0 && source != 3 {
                        assert!(changes.is_empty());
                        assert!(restored.is_err());
                    } else {
                        let mut expected = live;
                        expected[base] = mode;
                        expected[base + 2] = 0;
                        seal_report(&mut expected);
                        assert_eq!(restored.unwrap().as_report(), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn a_clear_last_sample_cannot_excuse_an_unsafe_pump_edit() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        report[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
        report[0x321] = 4;
        report[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut report);
        let before = Settings::from_report(&report).unwrap();
        let edit = Edit::Pump(coldplate_ipc::d5next::PumpEdit {
            read: 1,
            confirm_pump: true,
            changes: vec![coldplate_ipc::SettingChange {
                name: "power".into(),
                value: 4500,
            }],
        });
        let status = |alarm, coolant| Status {
            firmware: 1019,
            alarm_word: Some(alarm),
            coolant_centidegrees: coolant,
            ..Status::default()
        };
        let clear = || status(0, Some(3000));
        let known = Snapshot::new(&clear(), &before);
        let after = edit.apply(&known).unwrap();
        confirm_edit(&edit, known.clone(), &after, || Ok(clear())).unwrap();
        for bad in [
            status(16, Some(3000)),
            status(0, None),
            status(0, Some(4500)),
        ] {
            let unsafe_sample = Snapshot::new(&bad, &before);
            assert!(confirm_edit(&edit, unsafe_sample, &after, || Ok(clear())).is_err());
            assert!(confirm_edit(&edit, known.clone(), &after, || Ok(bad)).is_err());
        }
    }

    #[test]
    fn a_replaced_original_expires_the_staged_recovery_files() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let original = dir.join("original.bin");
        fs::write(&original, b"original").unwrap();
        fs::write(dir.join("pump.pending"), b"pair").unwrap();
        let staged = recovery_files(dir, "pump").unwrap();
        fs::write(dir.join("fan.bin"), b"fan").unwrap();
        assert!(staged == recovery_files(dir, "pump").unwrap());
        fs::write(dir.join("new"), b"replaced").unwrap();
        fs::rename(dir.join("new"), &original).unwrap();
        assert!(staged != recovery_files(dir, "pump").unwrap());
        fs::remove_file(dir.join("pump.pending")).unwrap();
        assert!(recovery_files(dir, "pump").is_err());
    }

    #[test]
    fn pump_undo_restores_its_own_bytes_and_stays_apart_from_the_fan() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("demo");
        fs::create_dir(&dir).unwrap();
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
        report[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        report[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
        seal_report(&mut report);
        let first = Settings::from_report(&report).unwrap();
        let mut pumped = first.clone();
        pumped
            .set_control(Channel::Pump, FanField::Power, 4500)
            .unwrap();
        pumped
            .set_control(Channel::Pump, FanField::Fallback, 2500)
            .unwrap();
        let pending = dir.join("pump.pending");
        keep(root.path(), "demo", Group::Pump, &pending, &first, &pumped).unwrap();
        fs::rename(&pending, dir.join("pump.bin")).unwrap();
        let mut fanned = pumped.clone();
        fanned.set_fan(FanField::Power, 5150).unwrap();
        let fan_pending = dir.join("fan.pending");
        keep(
            root.path(),
            "demo",
            Group::Fan,
            &fan_pending,
            &pumped,
            &fanned,
        )
        .unwrap();
        let recalled = |current: &Settings| {
            let mut snapshot = Snapshot::new(&Status::default(), current);
            snapshot.firmware = 1019;
            snapshot.alarms = Some(0);
            snapshot.coolant = Some(3000);
            recall(&dir, current, &mut snapshot);
            snapshot
        };
        let state = recalled(&fanned);
        assert_eq!(
            state.previous_pump,
            coldplate_ipc::d5next::pump_changes(&fanned, &first)
        );
        assert_eq!(state.previous_fan, fan_changes(&fanned, &pumped));
        assert_eq!(state.original_pump, state.previous_pump);
        let mut back = state.pump(&state.previous_pump).unwrap();
        assert_eq!(back.as_report()[..0x41], first.as_report()[..0x41]);
        assert_eq!(back.as_report()[0x96..807], first.as_report()[0x96..807]);
        back.set_fan(FanField::Power, 0).unwrap();
        assert_eq!(back, first);
        let fan_back = state.fan(&state.previous_fan).unwrap();
        assert_eq!(fan_back, pumped);
        let unpumped = state.pump(&state.previous_pump).unwrap();
        let after_undo = recalled(&unpumped);
        assert_eq!(after_undo.previous_fan, fan_changes(&unpumped, &first));
        assert!(after_undo.previous_pump.is_empty());
        assert_eq!(
            previous(
                &fs::read(dir.join("pump.bin")).unwrap(),
                &fanned,
                Group::Fan
            ),
            None
        );
        assert_eq!(
            previous(
                &fs::read(dir.join("pump.bin")).unwrap(),
                &fanned,
                Group::Pump
            ),
            Some(first)
        );
        let mut moved = fanned.as_report().to_vec();
        moved[0x99] ^= 1;
        seal_report(&mut moved);
        assert_eq!(
            previous(
                &fs::read(dir.join("pump.bin")).unwrap(),
                &Settings::from_report(&moved).unwrap(),
                Group::Pump
            ),
            None
        );
    }

    #[test]
    fn alarm_limit_undo_stays_apart_from_the_other_groups() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x324..0x326].copy_from_slice(&7000_i16.to_be_bytes());
        seal_report(&mut report);
        let before = Settings::from_report(&report).unwrap();
        let after = before.with_alarm_limit(4000).unwrap();
        let pair = [before.as_report(), after.as_report()].concat();
        assert_eq!(
            previous(&pair, &after, Group::AlarmLimit),
            Some(before.clone())
        );
        assert_eq!(previous(&pair, &after, Group::Calibration), None);
        assert_eq!(previous(&pair, &before, Group::AlarmLimit), None);
        assert_eq!(
            previous(
                &pair,
                &after.with_alarm_limit(4100).unwrap(),
                Group::AlarmLimit
            ),
            None
        );
        let mut unknown = after.as_report().to_vec();
        unknown[0x322] ^= 1;
        seal_report(&mut unknown);
        assert_eq!(
            previous(
                &pair,
                &Settings::from_report(&unknown).unwrap(),
                Group::AlarmLimit
            ),
            None
        );
        let calibrated = after.with_offset(75).unwrap();
        assert_eq!(
            previous(&pair, &calibrated, Group::AlarmLimit),
            Some(before)
        );
        let offsets = [after.as_report(), calibrated.as_report()].concat();
        assert_eq!(
            previous(&offsets, &calibrated, Group::Calibration),
            Some(after.clone())
        );
        assert_eq!(previous(&offsets, &calibrated, Group::AlarmLimit), None);
        assert_eq!(
            previous(
                &offsets,
                &calibrated.with_alarm_limit(4500).unwrap(),
                Group::Calibration
            ),
            Some(after.clone())
        );
        let mut fan = after.clone();
        fan.set_fan(FanField::Power, 5150).unwrap();
        let fans = [after.as_report(), fan.as_report()].concat();
        assert_eq!(
            previous(&fans, &fan.with_alarm_limit(4500).unwrap(), Group::Fan),
            Some(after.clone())
        );
        let mut light = Lighting::from(&after);
        light.enabled = false;
        light.brightness = 157;
        let dim = light.apply_to(&after).unwrap();
        let lights = [after.as_report(), dim.as_report()].concat();
        assert_eq!(
            previous(
                &lights,
                &dim.with_alarm_limit(4500).unwrap(),
                Group::Lighting
            ),
            Some(after)
        );
    }
}
