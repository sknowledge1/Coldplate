mod profiles;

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
use crate::profiles::ProfileStore;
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

pub(crate) enum Work {
    Read,
    Edit(Edit),
    Keep(ProfileKeep),
}

impl Work {
    fn read(&self) -> Option<u32> {
        match self {
            Self::Read => None,
            Self::Edit(edit) => Some(edit.read()),
            Self::Keep(keep) => Some(keep.read),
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
        let found = D5Next::selected(Some(&serial))?;
        let Some(mut request) = self.requests.request(
            client,
            found,
            query,
            Operation::settings(work.read().is_some()),
            || tr("This D5 NEXT is busy. Wait for it to finish and read it again."),
        )?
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
        request.spawn(move |found, awake| {
            let folders = Folders {
                undo: &undo,
                profiles: &profiles,
            };
            match (work, review) {
                (Work::Edit(edit), Some(old)) => {
                    run(found, awake, &connection, folders, Some((old, edit)))
                }
                (Work::Keep(keep), Some(old)) => {
                    keep_profile(&found, &awake, &connection, folders, &old, &keep)
                        .map_err(Failure::Refused)
                }
                _ => run(found, awake, &connection, folders, None),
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
                result: result.map(Box::new).map_err(|error| match error {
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

fn uncertain_alarms() -> String {
    tr(
        "The D5 NEXT alarm change is unconfirmed. The new settings may be active and may persist after a restart. Check cooling and read the pump again before making another change.",
    )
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
        let stem = group.stem();
        ["pending", "interrupted", "bin"]
            .into_iter()
            .find_map(|ext| {
                let bytes = fs::read(dir.join(format!("{stem}.{ext}"))).ok()?;
                if ext == "interrupted" {
                    let mut pairs = bytes.chunks_exact(2 * current.as_report().len());
                    if !pairs.remainder().is_empty() {
                        return None;
                    }
                    pairs.find_map(|pair| previous(pair, current, group))
                } else {
                    previous(&bytes, current, group)
                }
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
    use crate::profiles::{keep_found, write_whole};
    keep_found(folder, name, before.as_report())?;
    let dir = folder.join(name);
    let original = dir.join("original.bin");
    if !original.try_exists()? {
        write_whole(&original, before.as_report())?;
    }
    Settings::from_report(&fs::read(&original)?).map_err(std::io::Error::other)?;
    if pending.try_exists()? {
        let prior = fs::read(pending)?;
        if previous(&prior, before, group).is_some() {
            let interrupted = pending.with_extension("interrupted");
            let mut history = prior;
            if interrupted.try_exists()? {
                let older = fs::read(&interrupted)?;
                let pairs = older.chunks_exact(history.len());
                if !pairs.remainder().is_empty() {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                for pair in pairs {
                    if previous(pair, before, group).is_none() {
                        history.extend_from_slice(pair);
                    }
                }
            }
            write_pair(&interrupted, &history)?;
        }
    }
    let pair = [before.as_report(), after.as_report()].concat();
    fs::File::open(original)?.sync_all()?;
    fs::File::open(dir)?.sync_all()?;
    fs::File::open(folder)?.sync_all()?;
    if let Some(parent) = folder.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::File::open(parent)?.sync_all()?;
    }
    if let Err(error) = write_pair(pending, &pair) {
        if pair_matches(pending, &pair) {
            let _ = discard_pair(pending);
        }
        return Err(error);
    }
    Ok(pair)
}

fn discard_pair(pending: &Path) -> std::io::Result<()> {
    fs::remove_file(pending)?;
    fs::File::open(pending.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?.sync_all()
}

fn write_pair(path: &Path, pair: &[u8]) -> std::io::Result<()> {
    crate::profiles::write_whole(path, pair)?;
    fs::File::open(path)?.sync_all()?;
    fs::File::open(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?.sync_all()
}

fn pair_matches(path: &Path, pair: &[u8]) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == pair.len() as u64)
        && fs::read(path).is_ok_and(|bytes| bytes == pair)
}

fn retire_pending(path: &Path, expected: &[u8]) -> std::io::Result<()> {
    let mut index = 0_u64;
    loop {
        let saved = path.with_extension(format!("conflict-{index}"));
        match fs::File::create_new(&saved) {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                index += 1;
                continue;
            }
            result => drop(result?),
        }
        if let Err(error) = fs::rename(path, &saved) {
            let _ = fs::remove_file(saved);
            if error.kind() == std::io::ErrorKind::NotFound {
                return Ok(());
            }
            return Err(error);
        }
        return if pair_matches(&saved, expected) {
            discard_pair(&saved)
        } else {
            fs::File::open(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?.sync_all()
        };
    }
}

fn staged_transfer<T>(
    pending: &Path,
    pair: &[u8],
    transfer: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    match transfer() {
        Ok(verified) => Ok(verified),
        Err(Failure::Refused(message)) => {
            if let Err(error) = retire_pending(pending, pair) {
                return Err(Failure::Refused(format!("{message} {error}")));
            }
            Err(Failure::Refused(message))
        }
        Err(Failure::Unconfirmed(message)) => {
            if !pair_matches(pending, pair)
                && let Err(error) =
                    retire_pending(pending, pair).and_then(|()| write_pair(pending, pair))
            {
                return Err(Failure::Unconfirmed(format!("{message} {error}")));
            }
            Err(Failure::Unconfirmed(message))
        }
    }
}

fn confirm_pair(pending: &Path, pair: &[u8]) -> std::io::Result<()> {
    if !pair_matches(pending, pair) {
        return Err(std::io::Error::other(changed()));
    }
    write_pair(&pending.with_extension("bin"), pair)?;
    let interrupted = pending.with_extension("interrupted");
    if interrupted.try_exists()? {
        discard_pair(&interrupted)?;
    }
    retire_pending(pending, pair)
}

#[derive(PartialEq, Eq)]
struct Revision {
    device: u64,
    inode: u64,
    seconds: i64,
    nanos: i64,
}

fn recovery_files(dir: &Path, stem: &str) -> Result<[Option<Revision>; 4], String> {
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
    let interrupted = revision(&dir.join(format!("{stem}.interrupted")))?;
    Ok([Some(original), Some(pending), previous, interrupted])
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
) -> Result<Snapshot, Failure> {
    let active = || awake.strong_count() > 0 && connection.active();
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
                    || !active()
                {
                    return Err(std::io::Error::other(hidraw::Unsent(changed())));
                }
                Ok(())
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
                let state = Snapshot::new(live, &after);
                if matches!(group, Group::Alarms | Group::Profile) {
                    state.check_written_alarms(&before, &after, raised, before_save)?;
                }
                if group != Group::Alarms {
                    state.check_coolant(&after)?;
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
                    if received.elapsed() >= Duration::from_secs(1) || !active() {
                        return Err(refused(changed()));
                    }
                    Ok(())
                };
            #[expect(
                clippy::disallowed_methods,
                reason = "the service's one way to write a D5 NEXT's settings"
            )]
            device
                .write_settings(&after, &|| validate(&device, checked, &before_write))
                .map_err(|error| match error {
                    coldplate_device::d5next::Error::Unsent(error) => {
                        Failure::Refused(error.to_string())
                    }
                    error => Failure::Unconfirmed(format!("{} {error}", unsure())),
                })?;
            gate().map_err(|_| Failure::Unconfirmed(unsure()))?;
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
