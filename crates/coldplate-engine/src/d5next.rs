mod names;
mod profiles;
mod undo;

use std::cell::Cell;
use std::fs;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::d5next::D5Next;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::d5next::{
    Edit, Lighting, ProfileKeep, Snapshot, alarm_changes, display_changes, fan_changes,
    pump_changes, sensor_changes,
};
use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::{Event, HostSensorInfo, Unit};
use coldplate_proto::d5next::{
    AlarmField, Channel, DisplayField, FanField, SOFTWARE_SENSOR_COUNT, STATUS_REPORT_ID,
    SensorField, Settings, Status, USB_PRODUCT_ID,
};

use self::profiles::{described, fill_profiles, keep_profile, save_profile};
use self::undo::{
    confirm_pair, newest_pair, pair_matches, recovery_files, stage_pair, staged_transfer,
};
use crate::profiles::ProfileStore;
use crate::readings::{Slot, Source, SpeedInput};
use crate::reviews::{Devices, Operation, Requests};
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

impl Failure {
    fn of_write(error: coldplate_device::Error, unsure: &str) -> Self {
        match error {
            coldplate_device::Error::Unsent(error) => Self::Refused(error.to_string()),
            error => Self::Unconfirmed(format!("{unsure} {error}")),
        }
    }

    fn message(self) -> String {
        match self {
            Self::Refused(message) | Self::Unconfirmed(message) => message,
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Refused(message)
    }
}

pub(crate) enum Work {
    Read,
    Edit(Edit),
    Keep(ProfileKeep),
    ReadNames,
    Rename(names::Edit),
}

impl Work {
    fn read(&self) -> Option<u32> {
        match self {
            Self::Read | Self::ReadNames => None,
            Self::Edit(edit) => Some(edit.read()),
            Self::Keep(keep) => Some(keep.read),
            Self::Rename(edit) => Some(edit.read),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Folders<'a> {
    pub undo: &'a Path,
    pub profiles: &'a Path,
}

#[derive(Default)]
pub(crate) struct SettingsWorker {
    requests: Requests<Snapshot, Failure>,
    names: Requests<names::Snapshot, Failure>,
}

fn busy() -> String {
    tr("This D5 NEXT is busy. Wait for it to finish and read it again.")
}

fn may_start<T, W>(other: &Devices<T, W>, serial: &str, writing: bool) -> Result<(), String> {
    if other.writing(serial) || writing && other.busy(serial) {
        return Err(busy());
    }
    Ok(())
}

pub(crate) struct Connection {
    connected: Arc<AtomicBool>,
    stream: UnixStream,
}

impl Connection {
    pub(crate) fn new(connected: &Arc<AtomicBool>, stream: &UnixStream) -> Result<Self, String> {
        Ok(Self {
            connected: Arc::clone(connected),
            stream: stream.try_clone().map_err(|_| changed())?,
        })
    }

    fn check(&self, awake: &Weak<()>, sent: bool) -> Result<(), String> {
        if awake.strong_count() == 0 {
            return Err(changed());
        }
        if !sent && !self.active() {
            return Err(crate::reviews::closed("D5 NEXT"));
        }
        Ok(())
    }

    fn active(&self) -> bool {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        let mut socket = [PollFd::new(&self.stream, PollFlags::RDHUP)];
        matches!(poll(&mut socket, Some(&Timespec::default())), Ok(0))
            && self.connected.load(Ordering::Acquire)
    }
}

impl SettingsWorker {
    pub fn look(&mut self, nodes: &[Found]) {
        self.requests.look::<Status>(nodes);
        self.names.look::<Status>(nodes);
    }

    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        work: Work,
        folders: Folders,
        connection: Connection,
    ) -> Result<(), String> {
        let operation = Operation::settings(work.read().is_some());
        let writing = operation == Operation::Write;
        let found = D5Next::selected(Some(&serial))?;
        let names = match work {
            Work::ReadNames => Some(None),
            Work::Rename(ref edit) => Some(Some(edit.clone())),
            Work::Read | Work::Edit(_) | Work::Keep(_) => None,
        };
        if let Some(edit) = names {
            may_start(&self.requests, &serial, writing)?;
            let Some(mut request) = self.names.request(client, found, query, operation, busy)?
            else {
                return Ok(());
            };
            let write = edit
                .map(|edit| {
                    let (_, review) = request.review(edit.read).ok_or_else(changed)?;
                    let after = review.renamed(&edit.names)?;
                    Ok::<_, String>((review, after))
                })
                .transpose()?;
            let undo = folders.undo.to_owned();
            return request
                .spawn(move |found, awake| names::run(&found, &awake, &connection, &undo, write));
        }
        may_start(&self.names, &serial, writing)?;
        let Some(mut request) = self
            .requests
            .request(client, found, query, operation, busy)?
        else {
            return Ok(());
        };
        let review = match work.read() {
            Some(read) => Some(request.review(read).ok_or_else(changed)?.1),
            None => None,
        };
        if let (Work::Edit(edit), Some(old)) = (&work, &review) {
            edit.apply(old)?;
        }
        let (undo, profiles) = (folders.undo.to_owned(), folders.profiles.to_owned());
        let told = Arc::clone(&request.written);
        request.spawn(move |found, awake| {
            let folders = Folders {
                undo: &undo,
                profiles: &profiles,
            };
            match (work, review) {
                (Work::Edit(edit), Some(old)) => {
                    run(found, awake, &connection, folders, Some((old, edit)), &told)
                }
                (Work::Keep(keep), Some(old)) => {
                    keep_profile(&found, &awake, &connection, folders, &old, &keep)
                        .map_err(Failure::Refused)
                }
                _ => run(found, awake, &connection, folders, None, &told),
            }
        })
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.requests.answers(
            &mut answers,
            |serial, query, result| Event::D5NextSettings {
                serial,
                query,
                no_write: matches!(result, Err(Failure::Refused(_))),
                result: result.map(Box::new).map_err(Failure::message),
            },
            || Failure::Refused(changed()),
            || Failure::Unconfirmed(uncertain()),
        );
        self.names.answers(
            &mut answers,
            |serial, query, result| Event::D5NextNames {
                serial,
                query,
                no_write: matches!(result, Err(Failure::Refused(_))),
                result: result.map(Box::new).map_err(Failure::message),
            },
            || Failure::Refused(changed()),
            || Failure::Unconfirmed(names::uncertain()),
        );
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.requests.left(client);
        self.names.left(client);
    }

    pub fn invalidate(&mut self) {
        self.requests.invalidate();
        self.names.invalidate();
    }

    pub fn finish(&mut self) {
        self.requests.finish();
        self.names.finish();
    }
}

fn uncertain() -> String {
    tr(
        "The D5 NEXT save is unconfirmed. Check cooling and read the pump again before making another change.",
    )
}

fn uncertain_alarms() -> String {
    tr(
        "The D5 NEXT alarm change is unconfirmed. The new settings may be active and may persist after a restart. Check cooling and read the pump again before making another change.",
    )
}

fn check_cooling(live: &Status, settings: &Settings) -> Result<(), String> {
    Snapshot::new(live, settings)
        .check_coolant(settings)
        .map(|_| ())
}

fn check_queue(
    device: &D5Next,
    found: &Found,
    check: impl Fn(&Status) -> Result<(), String>,
) -> Result<(), String> {
    device.check_queued_status(
        |report| check(&Status::decode(report, &found.serial)?),
        changed,
    )
}

fn read(
    device: &mut D5Next,
    found: &Found,
    awake: &Weak<()>,
    check: impl Fn(&Status) -> Result<(), String>,
) -> Result<(Status, Settings, Instant), String> {
    let started = Instant::now();
    check_queue(device, found, check)?;
    let (report, received) = device
        .timed_status_report(started, Duration::from_secs(3))
        .map_err(|_| changed())?;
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
    Ok((status, settings, received))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Calibration,
    Alarms,
    Display,
    Fan,
    Pump,
    Lighting,
    Profile,
}

impl Group {
    const PAGES: [Self; 6] = [
        Self::Calibration,
        Self::Alarms,
        Self::Display,
        Self::Fan,
        Self::Pump,
        Self::Lighting,
    ];

    fn takes_the_next_change(self) -> bool {
        matches!(self, Self::Display | Self::Lighting)
    }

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
            Self::Calibration => {
                reviewed.previous == current.previous
                    && reviewed.original == current.original
                    && reviewed.previous_sensors == current.previous_sensors
                    && reviewed.original_sensors == current.original_sensors
            }
            Self::Lighting => {
                reviewed.previous_lighting == current.previous_lighting
                    && reviewed.original_lighting == current.original_lighting
            }
            Self::Alarms => {
                reviewed.previous_alarms == current.previous_alarms
                    && reviewed.original_alarms == current.original_alarms
            }
            Self::Display => {
                reviewed.previous_display == current.previous_display
                    && reviewed.original_display == current.original_display
            }
            Self::Profile => reviewed.profiles == current.profiles,
        }
    }

    fn stem(self) -> &'static str {
        match self {
            Self::Calibration => "last",
            Self::Alarms => "alarm",
            Self::Display => "display",
            Self::Fan => "fan",
            Self::Pump => "pump",
            Self::Lighting => "lighting",
            Self::Profile => "profile",
        }
    }

    fn copy(self, from: &Settings, to: &mut Settings) -> Option<()> {
        match self {
            Self::Calibration => {
                for field in SensorField::ALL {
                    let value = field.get(from);
                    if field.get(to) != value {
                        *to = to.restoring_sensor(field, value).ok()?;
                    }
                }
            }
            Self::Alarms => {
                for field in AlarmField::ALL {
                    let value = field.get(from);
                    if field.get(to) != value {
                        *to = to.restoring_alarm(field, value).ok()?;
                    }
                }
            }
            Self::Display => {
                for field in DisplayField::all() {
                    let value = field.get(from);
                    if field.get(to) != value {
                        *to = to.with_display(field, value).ok()?;
                    }
                }
            }
            Self::Fan | Self::Pump => {
                let channel = if self == Self::Fan {
                    Channel::Fan
                } else {
                    Channel::Pump
                };
                for field in FanField::all(channel) {
                    let value = field.get_on(channel, from);
                    if field.get_on(channel, to) != value {
                        to.set_control(channel, field, value).ok()?;
                    }
                }
            }
            Self::Lighting => *to = Lighting::from(from).apply_to(to).ok()?,
            Self::Profile => *to = from.clone(),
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
    for other in Group::PAGES {
        if other != group && group != Group::Profile {
            other.copy(current, &mut check)?;
        }
    }
    (check == *current).then_some(before)
}

fn recall(dir: &Path, current: &Settings, snapshot: &mut Snapshot) {
    let undo = |group: Group| {
        newest_pair(dir, group.stem(), current.as_report().len(), |pair| {
            previous(pair, current, group)
        })
    };
    if let Some(old) = undo(Group::Calibration) {
        let offset = old.coolant_correction_centidegrees();
        snapshot.previous = (current.coolant_correction_centidegrees() != offset).then_some(offset);
        snapshot.previous_sensors = sensor_changes(current, &old);
    }
    if let Some(old) = undo(Group::Alarms) {
        let limit = old.alarm_coolant_limit_centidegrees();
        snapshot.previous_alarm_limit =
            (current.alarm_coolant_limit_centidegrees() != limit).then_some(limit);
        snapshot.previous_alarms = alarm_changes(current, &old);
    }
    if let Some(old) = undo(Group::Display) {
        snapshot.previous_display = display_changes(current, &old);
    }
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
        let limit = AlarmField::CoolantLimit;
        snapshot.original_alarm_limit = current
            .restoring_alarm(limit, limit.get(&old))
            .is_ok()
            .then(|| old.alarm_coolant_limit_centidegrees());
        let restores = |group: Group| group.copy(&old, &mut current.clone()).is_some();
        if restores(Group::Calibration) {
            snapshot.original_sensors = sensor_changes(current, &old);
        }
        if restores(Group::Alarms) {
            snapshot.original_alarms = alarm_changes(current, &old);
        }
        if restores(Group::Display) {
            snapshot.original_display = display_changes(current, &old);
        }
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
) -> std::io::Result<Vec<u8>> {
    crate::profiles::keep_found(folder, name, before.as_report())?;
    let dir = folder.join(name);
    let original = dir.join("original.bin");
    if !original.try_exists()? {
        crate::profiles::write_whole(&original, before.as_report())?;
    }
    Settings::from_report(&fs::read(&original)?).map_err(std::io::Error::other)?;
    stage_pair(
        &original,
        pending,
        [before.as_report(), after.as_report()],
        |pair| previous(pair, before, group).is_some(),
    )
}

fn confirm_edit(
    edit: &Edit,
    mut known: Snapshot,
    expected: &Settings,
    refresh: impl FnOnce() -> Result<(Status, Instant), String>,
) -> Result<Instant, String> {
    if edit.apply(&known)? != *expected {
        return Err(changed());
    }
    let (latest, received) = refresh()?;
    known.follow(&latest);
    if edit.apply(&known)? != *expected {
        return Err(changed());
    }
    Ok(received)
}

pub(crate) fn open(node: &Path, writing: bool) -> Result<D5Next, String> {
    D5Next::open_for_service(node, writing)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

fn device_name(found: &Found, firmware: u16) -> String {
    format!("d5next-{}-{firmware}", found.serial)
}

fn run(
    found: Found,
    awake: Weak<()>,
    connection: &Connection,
    folders: Folders,
    write: Option<(Snapshot, Edit)>,
    written: &AtomicBool,
) -> Result<Snapshot, Failure> {
    let sent = Cell::new(false);
    let active = || connection.check(&awake, sent.get());
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| tr("The D5 NEXT has no hidraw device file."))?;
    let mut device = open(node, write.is_some())?;
    let before_write = |live: &Status| {
        if let Some((review, edit)) = &write {
            if live.firmware != review.firmware || live.power_cycles != review.power_cycles {
                return Err(changed());
            }
            let mut checked = review.clone();
            checked.follow(live);
            edit.apply(&checked)?;
        }
        Ok(())
    };
    let (status, current, _) = read(&mut device, &found, &awake, before_write)?;
    let name = device_name(&found, status.firmware);
    let folder = folders.undo;
    let dir = folder.join(&name);
    let store = ProfileStore::new(folders.profiles, &name);
    let (status, current) = if let Some((review, edit)) = &write {
        let group = match edit {
            Edit::Calibration(_) | Edit::Sensors(_) => Group::Calibration,
            Edit::Alarms(_) => Group::Alarms,
            Edit::Display(_) => Group::Display,
            Edit::Fan(_) => Group::Fan,
            Edit::Pump(_) => Group::Pump,
            Edit::Lighting(_) => Group::Lighting,
            Edit::Profile(_) => Group::Profile,
        };
        let unsure: fn() -> String = if group == Group::Alarms {
            uncertain_alarms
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
        let reviewed_snapshot = |live: &Status, actual: &Settings, expected: &Snapshot| {
            check(live, actual, &before)?;
            let known = described(live, actual, &dir, &store);
            if !group.same_choices(expected, &known) {
                return Err(changed());
            }
            Ok(known)
        };
        let mut expected = reviewed_snapshot(&status, &current, review)?;
        let after = edit.apply(&expected)?;
        if !dir
            .join("original.bin")
            .try_exists()
            .map_err(|_| changed())?
        {
            expected.original = Some(before.coolant_correction_centidegrees());
        }
        let pair = keep(folder, &name, group, &pending, &before, &after).map_err(|e| {
            trf(
                "Could not back up the D5 NEXT settings. Nothing was written. {0}",
                &[&e],
            )
        })?;
        let followed = review.current().is_some() && !review.differs_from_profile();
        let written = staged_transfer(&pending, &pair, || {
            let staged = recovery_files(&dir, stem)?;
            let gate = || {
                if !pair_matches(&pending, &pair)
                    || recovery_files(&dir, stem).as_ref() != Ok(&staged)
                    || D5Next::selected(Some(&found.serial)).as_ref() != Ok(&found)
                {
                    return Err(std::io::Error::other(hidraw::Unsent(changed())));
                }
                active().map_err(|reason| std::io::Error::other(hidraw::Unsent(reason)))
            };
            let (live, actual, _) = read(&mut device, &found, &awake, before_write)?;
            let raised = live.alarm_word.unwrap_or_default();
            let known = reviewed_snapshot(&live, &actual, &expected)?;
            let checked = confirm_edit(edit, known, &after, || {
                let (latest, settings, received) = read(&mut device, &found, &awake, before_write)?;
                check(&latest, &settings, &before)?;
                Ok((latest, received))
            })?;
            let safe_to_save = |live: &Status, before_save: bool| {
                if live.firmware != review.firmware || live.power_cycles != review.power_cycles {
                    return Err(changed());
                }
                if matches!(group, Group::Alarms | Group::Profile) {
                    Snapshot::new(live, &after).check_written_alarms(
                        &before,
                        &after,
                        raised,
                        before_save,
                    )?;
                }
                if group != Group::Alarms {
                    check_cooling(live, &after)?;
                }
                Ok::<_, String>(())
            };
            let validate =
                |device: &D5Next,
                 received: Instant,
                 check: &dyn Fn(&Status) -> Result<(), String>| {
                    let refused = |reason| std::io::Error::other(hidraw::Unsent(reason));
                    gate()?;
                    check_queue(device, &found, check).map_err(refused)?;
                    if received.elapsed() >= Duration::from_secs(1) {
                        return Err(refused(changed()));
                    }
                    active().map_err(refused)
                };
            #[expect(
                clippy::disallowed_methods,
                reason = "the service's one way to write a D5 NEXT's settings"
            )]
            device
                .write_settings(&after, &|| validate(&device, checked, &before_write))
                .map_err(|error| Failure::of_write(error, &unsure()))?;
            sent.set(true);
            gate().map_err(|_| Failure::Unconfirmed(unsure()))?;
            if group.takes_the_next_change() {
                written.store(true, Ordering::Relaxed);
            }
            thread::sleep(coldplate_device::octo::SAVE_DELAY);
            let verify = |device: &mut D5Next, before_save: bool| {
                let (live, actual, received) = read(device, &found, &awake, |live| {
                    safe_to_save(live, before_save)
                })
                .map_err(|_| Failure::Unconfirmed(unsure()))?;
                check(&live, &actual, &after).map_err(|_| Failure::Unconfirmed(unsure()))?;
                safe_to_save(&live, before_save)
                    .map_err(|e| Failure::Unconfirmed(format!("{} {e}", unsure())))?;
                Ok::<_, Failure>(((live, actual), received))
            };
            let (_, checked) = verify(&mut device, true)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "the save that follows a D5 NEXT settings write"
            )]
            device
                .save(&|| validate(&device, checked, &|live| safe_to_save(live, true)))
                .map_err(|e| Failure::Unconfirmed(format!("{} {e}", unsure())))?;
            let (verified, received) = verify(&mut device, false)?;
            validate(&device, received, &|live| safe_to_save(live, false))
                .map_err(|_| Failure::Unconfirmed(unsure()))?;
            confirm_pair(&pending, &pair)
                .map_err(|error| Failure::Unconfirmed(format!("{} {error}", unsure())))?;
            Ok(verified)
        })?;
        if let Some(number) = after.profile().filter(|_| followed && after != before) {
            let _ = save_profile(&store, number, &after);
        }
        written
    } else {
        let _ = fill_profiles(&store, &current);
        (status, current)
    };
    Ok(described(&status, &current, &dir, &store))
}

#[cfg(test)]
mod tests;
