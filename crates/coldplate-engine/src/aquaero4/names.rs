use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use coldplate_device::aquaero4::Aquaero4;
use coldplate_device::hidraw::{self, Found, Unsent};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{
    Aquaero4Change, Aquaero4Names, Aquaero4Outcome, Aquaero4Rename, Event, Request,
};
use coldplate_proto::aquaero4::{
    Command, NamedSensor, Output, SETTINGS_LEN, Settings, StatusReport, StoredName, USB_PRODUCT_ID,
    stored_name,
};

use super::NAME;
use crate::reviews::{Operation, Requests};

const REPORT_WAIT: Duration = Duration::from_secs(3);
const OLDEST_STATUS: Duration = Duration::from_secs(2);
const LOOKS: usize = 8;

fn changed() -> String {
    tr("The aquaero 4 changed or disconnected. Read its names again.")
}

fn busy() -> String {
    tr("This aquaero 4 is busy. Wait for it to finish and read its names again.")
}

fn may_be_lost(reason: &str) -> String {
    trf(
        "The change is active on the aquaero but not saved, and may be lost without power. {0}",
        &[&reason],
    )
}

fn nothing_sent(reason: &str) -> String {
    trf("Nothing was sent. {0}", &[&reason])
}

fn unsure() -> String {
    tr(
        "The aquaero did not confirm the change. Compare the names on its display before you change anything else.",
    )
}

fn save_unsure(active: bool) -> String {
    if active {
        tr(
            "The aquaero did not confirm the save. The change is active now and may be lost without power.",
        )
    } else {
        tr("The aquaero did not confirm the save. Compare the names on its display.")
    }
}

fn save_not_sent(reason: &str) -> String {
    trf("The save was not sent. {0}", &[&reason])
}

#[derive(Debug, Clone, Copy)]
pub struct Quiet {
    until: Instant,
    alarm: bool,
}

impl Quiet {
    pub fn known() -> Self {
        Self {
            until: Instant::now(),
            alarm: false,
        }
    }

    pub fn first(report: &StatusReport, now: Instant) -> Self {
        Self {
            until: now + report.alarm_wait(),
            alarm: report.alarm(),
        }
    }

    pub fn note(&mut self, report: &StatusReport, now: Instant) {
        if std::mem::replace(&mut self.alarm, report.alarm()) && !self.alarm {
            self.until = self.until.max(now + report.alarm_wait());
        }
    }

    pub(super) fn check(self, now: Instant) -> Result<(), String> {
        let left = self.until.saturating_duration_since(now);
        if left.is_zero() {
            return Ok(());
        }
        Err(trf(
            "An alarm may have just ended on the aquaero, and its relay may still switch. Try again in {0} s.",
            &[&(left.as_secs() + 1)],
        ))
    }
}

pub struct Fresh {
    pub report: StatusReport,
    pub received: Instant,
}

pub trait Port {
    fn next(&mut self) -> Result<Fresh, String>;

    fn send(
        &mut self,
        output: &Output,
        check: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()>;
}

pub(crate) fn open(node: &Path, write: bool) -> Result<Aquaero4, String> {
    Aquaero4::open_for_service(node, write)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

impl Port for Aquaero4 {
    fn next(&mut self) -> Result<Fresh, String> {
        self.drop_waiting_reports().map_err(|e| e.to_string())?;
        let until = Instant::now() + REPORT_WAIT;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Some(report) = self.next_report(left).map_err(|e| e.to_string())? else {
                break;
            };
            if report.is_empty() {
                return Err(changed());
            }
            if let Ok(report) = StatusReport::parse(&report) {
                return Ok(Fresh {
                    report,
                    received: Instant::now(),
                });
            }
        }
        Err(trf("{0} has stopped sending status reports.", &[&NAME]))
    }

    fn send(
        &mut self,
        output: &Output,
        check: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to write to an aquaero 4"
        )]
        Self::send(self, output, check)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Planned = 0,
    SaveSent = 1,
    Active = 2,
    SaveUnsure = 3,
}

struct Record {
    stage: Stage,
    before: Settings,
    after: Settings,
}

impl Record {
    fn read(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        let (&stage, blocks) = bytes.split_first()?;
        let (before, after) = blocks.split_at_checked(SETTINGS_LEN)?;
        Some(Self {
            stage: match stage {
                0 => Stage::Planned,
                1 => Stage::SaveSent,
                2 => Stage::Active,
                3 => Stage::SaveUnsure,
                _ => return None,
            },
            before: Settings::from_bytes(before)?,
            after: Settings::from_bytes(after)?,
        })
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let mut bytes = vec![self.stage as u8];
        bytes.extend_from_slice(self.before.as_bytes());
        bytes.extend_from_slice(self.after.as_bytes());
        crate::profiles::write_whole(path, &bytes)?;
        fs::File::open(path)?.sync_all()?;
        sync_parent(path)
    }

    fn not_saved(&self) -> bool {
        matches!(self.stage, Stage::Planned | Stage::Active)
    }

    fn sensors(&self) -> impl Iterator<Item = NamedSensor> + '_ {
        NamedSensor::all().filter(|&n| self.before.stored_name(n) != self.after.stored_name(n))
    }

    fn old_names(&self) -> Vec<(NamedSensor, StoredName)> {
        self.sensors()
            .map(|n| (n, self.before.stored_name(n)))
            .collect()
    }

    fn lost_in(&self, now: &Settings) -> bool {
        self.stage != Stage::Planned
            && !now.holds(&self.after)
            && self
                .sensors()
                .all(|n| now.stored_name(n) == self.before.stored_name(n))
    }
}

fn sync_parent(path: &Path) -> io::Result<()> {
    fs::File::open(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
}

fn shown(settings: &Settings, sensors: impl Iterator<Item = NamedSensor>) -> Vec<Aquaero4Rename> {
    sensors
        .map(|sensor| Aquaero4Rename {
            sensor: sensor.number(),
            name: settings.name(sensor),
        })
        .collect()
}

struct Records(PathBuf);

impl Records {
    fn new(folder: &Path, serial: &str) -> Self {
        Self(folder.join(format!("aquaero4-{serial}")))
    }

    fn pending(&self) -> PathBuf {
        self.0.join("names.pending")
    }

    fn done(&self) -> PathBuf {
        self.0.join("names.bin")
    }

    fn both(&self) -> impl Iterator<Item = Record> {
        [self.pending(), self.done()]
            .into_iter()
            .filter_map(|path| Record::read(&path))
    }

    fn standing(&self, now: &Settings) -> Option<Record> {
        self.both().find(|record| now.holds(&record.after))
    }

    fn describe(&self, now: &Settings) -> Aquaero4Names {
        let standing = self.standing(now);
        let lost = self.both().next().filter(|record| record.lost_in(now));
        Aquaero4Names {
            sensors: NamedSensor::all().map(|n| now.name(n)).collect(),
            previous: standing
                .as_ref()
                .map(|record| shown(&record.before, record.sensors()))
                .unwrap_or_default(),
            lost: lost
                .map(|record| shown(&record.after, record.sensors()))
                .unwrap_or_default(),
            unsaved: standing.as_ref().is_some_and(Record::not_saved),
            save_unsure: standing.is_some_and(|record| record.stage == Stage::SaveUnsure),
            settings_mark: now.mark(),
        }
    }

    fn stage(&self, report: &StatusReport, after: &Settings) -> io::Result<Record> {
        if !self.0.try_exists()? {
            fs::create_dir_all(&self.0)?;
            sync_parent(&self.0)?;
        }
        let original = self.0.join("original.bin");
        if !original.try_exists()? {
            crate::profiles::write_whole(&original, report.as_report())?;
            fs::File::open(&original)?.sync_all()?;
        }
        let before = report.settings();
        if Record::read(&self.pending()).is_some_and(|record| before.holds(&record.after)) {
            fs::rename(self.pending(), self.done())?;
        }
        let record = Record {
            stage: Stage::Planned,
            before,
            after: after.clone(),
        };
        record.write(&self.pending())?;
        Ok(record)
    }

    fn withdraw(&self) {
        let pending = self.pending();
        let _ = fs::remove_file(&pending).and_then(|()| sync_parent(&pending));
    }

    fn reached(&self, record: &mut Record, stage: Stage) -> io::Result<()> {
        record.stage = stage;
        record.write(&self.pending())
    }

    fn save_sent(&self, record: &mut Record) -> io::Result<()> {
        self.reached(record, Stage::SaveSent)?;
        fs::rename(self.pending(), self.done())?;
        sync_parent(&self.done())
    }
}

#[derive(Clone)]
pub struct Answer {
    report: StatusReport,
    pub names: Aquaero4Names,
    pub outcome: Option<Aquaero4Outcome>,
    pub note: String,
}

impl Answer {
    fn new(
        report: &StatusReport,
        records: &Records,
        outcome: Option<Aquaero4Outcome>,
        note: String,
    ) -> Self {
        Self {
            report: report.clone(),
            names: records.describe(&report.settings()),
            outcome,
            note,
        }
    }

    pub fn event(self, serial: String, query: u32) -> Event {
        Event::Aquaero4Names {
            serial,
            query,
            outcome: self.outcome,
            note: self.note,
            names: Some(Box::new(self.names)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Failure {
    outcome: Option<Aquaero4Outcome>,
    note: String,
}

impl Failure {
    fn new(outcome: Aquaero4Outcome, note: String) -> Self {
        Self {
            outcome: Some(outcome),
            note,
        }
    }

    pub fn unread(note: String) -> Self {
        Self::new(Aquaero4Outcome::NotChanged, note)
    }

    pub fn event(self, serial: String, query: u32) -> Event {
        Event::Aquaero4Names {
            serial,
            query,
            outcome: self.outcome,
            note: self.note,
            names: None,
        }
    }
}

pub fn read(port: &mut impl Port, serial: &str, folder: &Path) -> Result<Answer, Failure> {
    let failed = |note| Failure {
        outcome: None,
        note,
    };
    let fresh = port.next().map_err(failed)?;
    if fresh.report.status.serial_text().as_deref() != Some(serial) {
        return Err(failed(changed()));
    }
    let records = Records::new(folder, serial);
    Ok(Answer::new(&fresh.report, &records, None, String::new()))
}

fn new_names(
    renames: &[Aquaero4Rename],
    now: &Settings,
) -> Result<Vec<(NamedSensor, StoredName)>, String> {
    let mut names: Vec<(NamedSensor, StoredName)> = Vec::new();
    for rename in renames {
        let sensor = NamedSensor::new(rename.sensor)
            .filter(|sensor| names.iter().all(|(n, _)| n != sensor))
            .ok_or_else(changed)?;
        let name = stored_name(&rename.name).map_err(|error| error.to_string())?;
        if now.name(sensor) != rename.name.trim() {
            names.push((sensor, name));
        }
    }
    if names.is_empty() {
        return Err(tr("The aquaero already has these names."));
    }
    Ok(names)
}

struct Sender<'a, P> {
    port: &'a mut P,
    review: &'a StatusReport,
    quiet: Quiet,
    begun: bool,
    connected: &'a dyn Fn(bool) -> Result<(), String>,
}

impl<P: Port> Sender<'_, P> {
    fn look(&mut self) -> Result<Fresh, String> {
        let fresh = self.port.next()?;
        self.quiet.note(&fresh.report, Instant::now());
        if !fresh.report.status.same_unit(&self.review.status) {
            return Err(changed());
        }
        Ok(fresh)
    }

    fn may_send(&self, fresh: &Fresh) -> Result<(), String> {
        if fresh.report.settings().profile() != self.review.settings().profile() {
            return Err(tr("The aquaero switched to another profile."));
        }
        fresh.report.may_send().map_err(|e| e.to_string())?;
        self.quiet.check(Instant::now())
    }

    fn send(
        &mut self,
        command: Command,
        fresh: &Fresh,
        names: &[(NamedSensor, StoredName)],
    ) -> io::Result<()> {
        let unsent = |reason: String| io::Error::other(Unsent(reason));
        self.may_send(fresh).map_err(unsent)?;
        let output = Output::new(command, &fresh.report, names)
            .map_err(|refusal| unsent(refusal.to_string()))?;
        let quiet = self.quiet;
        let begun = self.begun;
        let connected = self.connected;
        let mut check = || {
            quiet.check(Instant::now()).map_err(unsent)?;
            connected(begun).map_err(unsent)?;
            if fresh.received.elapsed() > OLDEST_STATUS {
                return Err(unsent(tr(
                    "The aquaero’s last status report is too old. Try again.",
                )));
            }
            Ok(())
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place that changes or saves an aquaero 4's names"
        )]
        self.port.send(&output, &mut check)
    }

    fn arrived(&mut self, after: &Settings) -> (bool, Option<Fresh>) {
        let mut last = None;
        for _ in 0..LOOKS {
            let Ok(fresh) = self.look() else {
                return (false, None);
            };
            if fresh.report.settings().holds(after) {
                return (true, Some(fresh));
            }
            last = Some(fresh);
        }
        (false, last)
    }

    fn settled(&mut self) -> Result<Fresh, String> {
        self.look()?;
        let mut fresh = self.look()?;
        for _ in 1..LOOKS {
            if !fresh.report.saving() {
                break;
            }
            fresh = self.look()?;
        }
        Ok(fresh)
    }
}

pub fn change(
    port: &mut impl Port,
    serial: &str,
    review: &Answer,
    change: &Aquaero4Change,
    folder: &Path,
    quiet: Quiet,
    connected: &dyn Fn(bool) -> Result<(), String>,
) -> Result<Answer, Failure> {
    use Aquaero4Outcome::{Changed, NotChanged, SaveSent, Unconfirmed};

    let records = Records::new(folder, serial);
    let refused =
        |fresh: &Fresh, note| Ok(Answer::new(&fresh.report, &records, Some(NotChanged), note));
    let unsent = |fresh: &Fresh, reason: String| {
        let still_unsaved =
            *change == Aquaero4Change::Save && records.describe(&fresh.report.settings()).unsaved;
        let (outcome, note) = if still_unsaved {
            (Changed, may_be_lost(&reason))
        } else {
            (NotChanged, nothing_sent(&reason))
        };
        Ok(Answer::new(&fresh.report, &records, Some(outcome), note))
    };
    let mut sender = Sender {
        port,
        review: &review.report,
        quiet,
        begun: false,
        connected,
    };
    let first = sender.look().map_err(Failure::unread)?;
    if let Err(reason) = sender.may_send(&first) {
        return unsent(&first, reason);
    }
    let now = first.report.settings();
    let asked = Aquaero4Names {
        settings_mark: now.mark(),
        ..review.names.clone()
    };
    if records.describe(&now) != asked {
        return unsent(&first, changed());
    }
    let standing = records.standing(&now);
    let names = match (change, &standing) {
        (Aquaero4Change::Rename(renames), _) => match new_names(renames, &now) {
            Ok(names) => names,
            Err(reason) => return unsent(&first, reason),
        },
        (Aquaero4Change::Restore, Some(record)) => record.old_names(),
        (Aquaero4Change::Save, Some(record)) if record.not_saved() => Vec::new(),
        _ => return unsent(&first, changed()),
    };

    let (active, mut record) = if let (Aquaero4Change::Save, Some(record)) = (change, standing) {
        (first, record)
    } else {
        let after = now.renamed(&names);
        let record = match records.stage(&first.report, &after) {
            Ok(record) => record,
            Err(error) => {
                return unsent(
                    &first,
                    trf("Coldplate could not keep the old name. {0}", &[&error]),
                );
            }
        };
        let before = sender.look().map_err(|reason| {
            records.withdraw();
            Failure::unread(reason)
        })?;
        let sent = if before.report.settings().holds(&record.before) {
            sender.send(Command::Use, &before, &names)
        } else {
            let reason = sender.may_send(&before).err().unwrap_or_else(changed);
            Err(io::Error::other(Unsent(reason)))
        };
        if let Err(error) = &sent
            && hidraw::sent_nothing(error)
        {
            records.withdraw();
            return unsent(&before, error.to_string());
        }
        sender.begun = true;
        match sender.arrived(&record.after) {
            (true, Some(fresh)) => (fresh, record),
            (_, Some(fresh)) if fresh.report.settings().holds(&record.before) => {
                records.withdraw();
                return refused(
                    &fresh,
                    tr("The aquaero did not take the change. It still has the old name."),
                );
            }
            (_, Some(fresh)) => {
                let note = match sender.may_send(&fresh) {
                    Err(reason) => format!("{reason} {}", unsure()),
                    Ok(()) => unsure(),
                };
                return Ok(Answer::new(
                    &fresh.report,
                    &records,
                    Some(Unconfirmed),
                    note,
                ));
            }
            (_, None) => return Err(Failure::new(Unconfirmed, unsure())),
        }
    };

    if let Err(reason) = sender.may_send(&active) {
        let _ = records.reached(&mut record, Stage::Active);
        let note = may_be_lost(&reason);
        return Ok(Answer::new(&active.report, &records, Some(Changed), note));
    }
    if let Err(error) = records.reached(&mut record, Stage::SaveUnsure) {
        let _ = records.reached(&mut record, Stage::Active);
        let note = may_be_lost(&trf(
            "Coldplate could not note the save, so it did not send it. {0}",
            &[&error],
        ));
        return Ok(Answer::new(&active.report, &records, Some(Changed), note));
    }
    let fresh = match sender.look() {
        Ok(fresh) => fresh,
        Err(reason) => {
            let _ = records.reached(&mut record, Stage::Active);
            return Err(Failure::new(Unconfirmed, save_not_sent(&reason)));
        }
    };
    let active = fresh.report.settings().holds(&record.after);
    let sent = if active {
        sender.send(Command::Save, &fresh, &[])
    } else {
        let reason = sender.may_send(&fresh).err().unwrap_or_else(changed);
        Err(io::Error::other(Unsent(reason)))
    };
    if let Err(error) = &sent
        && hidraw::sent_nothing(error)
    {
        let _ = records.reached(&mut record, Stage::Active);
        let (outcome, note) = if active {
            (Changed, may_be_lost(&error.to_string()))
        } else {
            (Unconfirmed, save_not_sent(&error.to_string()))
        };
        return Ok(Answer::new(&fresh.report, &records, Some(outcome), note));
    }
    let fresh = sender
        .settled()
        .map_err(|_| Failure::new(Unconfirmed, save_unsure(false)))?;
    let active = fresh.report.settings().holds(&record.after);
    let (outcome, note) = if sent.is_err() || !active || fresh.report.saving() {
        (Unconfirmed, save_unsure(active))
    } else if let Err(error) = records.save_sent(&mut record) {
        let note = trf(
            "The save was sent, but Coldplate could not note it down. {0}",
            &[&error],
        );
        (SaveSent, note)
    } else {
        (SaveSent, String::new())
    };
    Ok(Answer::new(&fresh.report, &records, Some(outcome), note))
}

fn units() -> Vec<Found> {
    let mut nodes = hidraw::nodes(coldplate_proto::devices::USB_VENDOR_ID).unwrap_or_default();
    nodes.retain(|found| found.product_id == USB_PRODUCT_ID);
    nodes
}

fn same(unit: &Found, node: &Found) -> bool {
    unit.node == node.node && unit.hid == node.hid && unit.usb_interface == node.usb_interface
}

#[derive(Default)]
pub(crate) struct Worker {
    requests: Requests<Answer, Failure>,
}

impl Worker {
    pub fn look(&mut self, nodes: &[Found]) {
        self.requests
            .retain(|unit| nodes.iter().any(|node| same(unit, node)));
    }

    pub fn start(
        &mut self,
        client: u64,
        watch: &super::Watch,
        request: &Request,
        folder: &Path,
        connected: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let (serial, query, edit) = match request {
            Request::ReadAquaero4Names { serial, query } => (serial, *query, None),
            Request::SetAquaero4Names {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.clone())),
            _ => return Err(changed()),
        };
        let (found, quiet) = watch.unit(serial)?;
        let units = units();
        if edit.is_some() {
            watch.alone(&units)?;
        }
        let found = Found {
            serial: serial.to_owned(),
            ..found
        };
        let operation = Operation::settings(edit.is_some());
        let Some(mut request) = self
            .requests
            .request(client, found, query, operation, busy)?
        else {
            return Ok(());
        };
        let write = edit
            .map(|edit| {
                let (_, review) = request.review(edit.read).ok_or_else(changed)?;
                Ok::<_, String>((review, edit.change))
            })
            .transpose()?;
        let folder = folder.to_owned();
        request.spawn(move |found, awake| {
            run(&found, &awake, &units, &connected, &folder, quiet, write)
        })
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.requests.answers(
            &mut answers,
            |serial, query, result| match result {
                Ok(answer) => answer.event(serial, query),
                Err(failure) => failure.event(serial, query),
            },
            || Failure {
                outcome: None,
                note: changed(),
            },
            || Failure::new(Aquaero4Outcome::Unconfirmed, unsure()),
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

fn run(
    found: &Found,
    awake: &Weak<()>,
    present: &[Found],
    window: &AtomicBool,
    folder: &Path,
    quiet: Quiet,
    write: Option<(Answer, Aquaero4Change)>,
) -> Result<Answer, Failure> {
    let failed = |note| Failure {
        outcome: write.is_some().then_some(Aquaero4Outcome::NotChanged),
        note,
    };
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| failed(trf("{0} has no hidraw device file.", &[&NAME])))?;
    let mut device = open(node, write.is_some()).map_err(failed)?;
    let Some((review, edit)) = &write else {
        return read(&mut device, &found.serial, folder);
    };
    let connected = |begun: bool| {
        if awake.strong_count() == 0 || units() != present {
            return Err(changed());
        }
        if !begun && !window.load(Ordering::Acquire) {
            return Err(crate::reviews::closed(NAME));
        }
        Ok(())
    };
    change(
        &mut device,
        &found.serial,
        review,
        edit,
        folder,
        quiet,
        &connected,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicU32;

    use coldplate_proto::aquaero4::{OUTPUT_REPORT_LEN, STATUS_REPORT_LEN, made_up};

    use super::*;

    const SERIAL: &str = "12345-00001";

    type Event = Box<dyn FnOnce(&mut [u8; STATUS_REPORT_LEN])>;

    struct Unit {
        ram: [u8; STATUS_REPORT_LEN],
        stored: [u8; SETTINGS_LEN],
        sent: Vec<[u8; OUTPUT_REPORT_LEN]>,
        drops_saves: bool,
        ignores: bool,
        loses_reply_to: Vec<u8>,
        looks: usize,
        before_look: VecDeque<Option<Event>>,
    }

    impl Unit {
        fn new() -> Self {
            let ram = made_up(12345 << 16 | 1);
            Self {
                ram,
                stored: std::array::from_fn(|n| ram[n]),
                sent: Vec::new(),
                drops_saves: false,
                ignores: false,
                loses_reply_to: Vec::new(),
                looks: 0,
                before_look: VecDeque::new(),
            }
        }

        fn lose_power(&mut self) {
            self.ram[..SETTINGS_LEN].copy_from_slice(&self.stored);
        }

        fn at_look(&mut self, look: usize, event: impl FnOnce(&mut [u8; 552]) + 'static) {
            self.before_look.extend((1..look).map(|_| None));
            self.before_look.push_back(Some(Box::new(event)));
        }

        fn commands(&self) -> Vec<u8> {
            self.sent.iter().map(|report| report[0]).collect()
        }

        fn sensor(&self) -> Vec<u8> {
            self.ram[0x037..0x042].to_vec()
        }
    }

    impl Port for Unit {
        fn next(&mut self) -> Result<Fresh, String> {
            self.looks += 1;
            if let Some(event) = self.before_look.pop_front().flatten() {
                event(&mut self.ram);
            }
            Ok(Fresh {
                report: StatusReport::parse(&self.ram).map_err(|e| e.to_string())?,
                received: Instant::now(),
            })
        }

        fn send(
            &mut self,
            output: &Output,
            check: &mut dyn FnMut() -> io::Result<()>,
        ) -> io::Result<()> {
            check()?;
            let report = *output.as_report();
            self.sent.push(report);
            match report[0] {
                103 if !self.ignores => self.ram[..SETTINGS_LEN].copy_from_slice(&report[1..]),
                102 if !self.drops_saves => self.stored.copy_from_slice(&report[1..]),
                _ => {}
            }
            if self.loses_reply_to.contains(&report[0]) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Ok(())
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!(
                "coldplate-aquaero4-names-{}-{number}",
                std::process::id()
            )))
        }

        fn read(&self, unit: &mut Unit) -> Answer {
            read(unit, SERIAL, &self.0).unwrap()
        }

        fn job(&self, unit: &mut Unit, what: &Aquaero4Change) -> Answer {
            let review = self.read(unit);
            self.reviewed(unit, &review, what, &|_| Ok(()))
        }

        fn reviewed(
            &self,
            unit: &mut Unit,
            review: &Answer,
            what: &Aquaero4Change,
            connected: &dyn Fn(bool) -> Result<(), String>,
        ) -> Answer {
            let quiet = Quiet::known();
            change(unit, SERIAL, review, what, &self.0, quiet, connected).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn rename(name: &str) -> Aquaero4Change {
        Aquaero4Change::Rename(vec![Aquaero4Rename {
            sensor: 0,
            name: name.into(),
        }])
    }

    #[test]
    fn a_saved_name_survives_a_power_cut_and_restore_brings_the_old_bytes_back() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.ram[0x037..0x042].copy_from_slice(b"Old\0\x80left\xFF ");
        unit.lose_power();
        unit.ram[0x037..0x042].copy_from_slice(b"Old\0\x80left\xFF ");
        unit.ram[0x0A1] = 7;
        let before = unit.ram;
        let answer = folder.job(&mut unit, &rename("Kühler"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::SaveSent));
        assert_eq!(answer.note, "");
        assert_eq!(unit.commands(), [103, 102]);
        for report in &unit.sent {
            for (n, (new, old)) in report[1..].iter().zip(&before).enumerate() {
                assert!(new == old || (0x037..0x042).contains(&n), "{n:#x}");
            }
        }
        unit.lose_power();
        let after = folder.read(&mut unit);
        assert_eq!(after.names.sensors[0], "Kühler");
        assert_eq!(after.names.previous[0].name, "Old");
        assert!(!after.names.unsaved && after.names.lost.is_empty());

        unit.ram[0x0A1] = 9;
        assert!(folder.read(&mut unit).names.previous.is_empty());
        unit.ram[0x0A1] = 7;
        let restored = folder.job(&mut unit, &Aquaero4Change::Restore);
        assert_eq!(restored.outcome, Some(Aquaero4Outcome::SaveSent));
        unit.lose_power();
        assert_eq!(unit.ram, before);
    }

    #[test]
    fn a_dropped_save_shows_after_the_power_cut() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.drops_saves = true;
        folder.job(&mut unit, &rename("New"));
        unit.lose_power();
        let names = folder.read(&mut unit).names;
        assert_eq!(names.sensors[0], "Water cold");
        assert_eq!(names.lost[0].name, "New");
        assert!(names.previous.is_empty() && !names.unsaved);
    }

    type Edit = fn(&mut [u8; 552]);
    const REFUSED: [(&str, Edit); 10] = [
        ("device command", |r| r[0x175] = 2),
        ("pump", |r| r[0x12C] = 41),
        ("Fan 2", |r| r[0x0CD] = 8),
        ("menu", |r| r[0x176] = 0),
        ("display", |r| r[0x176] = 255),
        ("relay switches", |r| {
            r[0x117..0x11C].copy_from_slice(&[12, 35, 0, 3, 10]);
        }),
        ("cannot read", |r| r[0x11A] = 11),
        ("alarm: Temperature", |r| r[0x1D9] = 1 << 4),
        ("profile", |r| r[0x082] = 1),
        ("names again", |r| r[0x037] = b'X'),
    ];

    fn late(begun_only: bool) -> impl Fn(bool) -> Result<(), String> {
        move |begun| {
            if begun || !begun_only {
                std::thread::sleep(OLDEST_STATUS + Duration::from_millis(5));
            }
            Ok(())
        }
    }

    #[test]
    fn a_refused_change_sends_nothing_and_says_why() {
        for look in [1, 2] {
            for (reason, edit) in REFUSED {
                let folder = Folder::new();
                let mut unit = Unit::new();
                let review = folder.read(&mut unit);
                unit.at_look(look, edit);
                let answer = folder.reviewed(&mut unit, &review, &rename("New"), &|_| Ok(()));
                assert_eq!(answer.outcome, Some(Aquaero4Outcome::NotChanged));
                assert!(answer.note.starts_with("Nothing was sent. "));
                assert!(answer.note.contains(reason), "{}", answer.note);
                assert!(unit.sent.is_empty());
                assert!(answer.names.lost.is_empty() && answer.names.previous.is_empty());
            }
        }
        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        let answer = folder.reviewed(&mut unit, &review, &rename("New"), &late(false));
        assert!(answer.note.contains("too old"), "{}", answer.note);
        assert!(unit.sent.is_empty());
    }

    #[test]
    fn after_the_change_the_same_states_hold_back_the_save_and_are_named() {
        for look in [3, 4] {
            for (reason, edit) in REFUSED {
                let folder = Folder::new();
                let mut unit = Unit::new();
                let review = folder.read(&mut unit);
                unit.at_look(look, edit);
                let answer = folder.reviewed(&mut unit, &review, &rename("New"), &|_| Ok(()));
                assert_eq!(unit.commands(), [103], "{reason}");
                let active = matches!(reason, "menu" | "display" | "alarm: Temperature");
                let outcome = if active {
                    Aquaero4Outcome::Changed
                } else {
                    Aquaero4Outcome::Unconfirmed
                };
                assert_eq!(answer.outcome, Some(outcome), "{reason}");
                assert_eq!(answer.note.contains("is active"), active, "{reason}");
                assert_eq!(answer.names.unsaved, active, "{reason}");
                assert!(!answer.names.save_unsure, "{reason}");
                if (look, reason) != (3, "names again") {
                    assert!(answer.note.contains(reason), "{}", answer.note);
                }
            }
        }
        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        let answer = folder.reviewed(&mut unit, &review, &rename("New"), &late(true));
        assert!(answer.note.contains("too old"), "{}", answer.note);
        assert_eq!(unit.commands(), [103]);
    }

    #[test]
    fn a_review_belongs_to_one_unit() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        let gone = folder.reviewed(&mut unit, &review, &rename("New"), &|_| Err(changed()));
        assert_eq!(gone.outcome, Some(Aquaero4Outcome::NotChanged));
        let mut other = Unit::new();
        other.ram[0x20B] = 9;
        let replaced = change(
            &mut other,
            SERIAL,
            &review,
            &rename("New"),
            &folder.0,
            Quiet::known(),
            &|_| Ok(()),
        );
        assert!(replaced.is_err());
        assert!(unit.sent.is_empty() && other.sent.is_empty());
    }

    #[test]
    fn after_a_start_or_an_alarm_nothing_is_sent_for_the_relay_time_and_a_minute() {
        let mut report = made_up(1);
        report[0x12D] = 20;
        let calm = StatusReport::parse(&report).unwrap();
        report[0x1D9] = 1;
        let alarm = StatusReport::parse(&report).unwrap();
        let now = Instant::now();
        let after = |seconds| now + Duration::from_secs(seconds);
        let mut quiet = Quiet::first(&calm, now);
        assert!(quiet.check(after(79)).unwrap_err().contains("2 s"));
        assert!(quiet.check(after(80)).is_ok());
        quiet.note(&alarm, after(100));
        quiet.note(&alarm, after(200));
        quiet.note(&calm, after(210));
        quiet.note(&calm, after(230));
        assert!(quiet.check(after(289)).is_err() && quiet.check(after(290)).is_ok());

        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        let ago = |seconds| Instant::now() - Duration::from_secs(seconds);
        let mut try_with = |quiet| {
            let what = rename("New");
            let answer = change(&mut unit, SERIAL, &review, &what, &folder.0, quiet, &|_| {
                Ok(())
            })
            .unwrap();
            (answer, unit.commands())
        };
        let (answer, sent) = try_with(Quiet::first(&review.report, ago(66)));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::NotChanged));
        assert!(answer.note.contains("alarm may have just ended"));
        assert!(sent.is_empty());
        let mut heard = Quiet::first(&review.report, ago(500));
        heard.note(&alarm, ago(100));
        let (answer, sent) = try_with(heard);
        assert!(
            answer.note.contains("Try again in 68 s."),
            "{}",
            answer.note
        );
        assert!(sent.is_empty());
        let (_, sent) = try_with(Quiet::first(&review.report, ago(69)));
        assert_eq!(sent, [103, 102]);
    }

    #[test]
    fn what_the_aquaero_changed_since_the_review_goes_back_as_it_is_now() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        unit.at_look(2, |r| {
            r[0x12E] = 7;
            r[0x140] = 8;
            r[0x173] = 57;
        });
        unit.at_look(2, |r| r[0x140] = 9);
        folder.reviewed(&mut unit, &review, &rename("New"), &|_| Ok(()));
        let sent = |n: usize, at: usize| unit.sent[n][1 + at];
        assert_eq!([sent(0, 0x12E), sent(0, 0x140), sent(0, 0x173)], [7, 8, 57]);
        assert_eq!([sent(1, 0x12E), sent(1, 0x140), sent(1, 0x173)], [7, 9, 57]);
    }

    #[test]
    fn a_window_closed_after_the_change_does_not_stop_its_save() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        let open = std::cell::Cell::new(true);
        let closes = |begun: bool| match open.replace(false) || begun {
            true => Ok(()),
            false => Err("closed".into()),
        };
        let answer = folder.reviewed(&mut unit, &review, &rename("New"), &closes);
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::SaveSent));
        assert_eq!(unit.commands(), [103, 102]);
    }

    #[test]
    fn a_save_refused_after_the_change_can_be_repeated_alone() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        let review = folder.read(&mut unit);
        unit.at_look(3, |r| r[0x176] = 0);
        let answer = folder.reviewed(&mut unit, &review, &rename("New"), &|_| Ok(()));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Changed));
        assert!(answer.note.contains("may be lost without power"));
        assert!(answer.names.unsaved && !answer.names.previous.is_empty());
        let answer = folder.job(&mut unit, &Aquaero4Change::Save);
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Changed));
        assert!(answer.note.contains("may be lost without power"));
        assert!(answer.note.contains("menu"));
        assert_eq!(unit.commands(), [103]);
        unit.ram[0x176] = 1;
        let review = folder.read(&mut unit);
        let closed = |begun: bool| if begun { Ok(()) } else { Err("closed".into()) };
        let answer = folder.reviewed(&mut unit, &review, &Aquaero4Change::Save, &closed);
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Changed));
        assert_eq!(unit.commands(), [103]);
        let answer = folder.job(&mut unit, &Aquaero4Change::Save);
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::SaveSent));
        assert_eq!(unit.commands(), [103, 102]);
        unit.lose_power();
        assert!(unit.sensor().starts_with(b"New\0"));
    }

    #[test]
    fn a_lost_reply_is_read_again_and_never_sent_again() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.loses_reply_to = vec![103];
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::SaveSent));
        assert_eq!(unit.commands(), [103, 102]);

        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.loses_reply_to = vec![102];
        unit.at_look(7, |r| r[0x037] = b'X');
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(unit.looks, 7);
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Unconfirmed));
        assert!(!answer.note.contains("is active"), "{}", answer.note);
        assert_eq!(answer.names.sensors[0], "Xew");
        assert_eq!(unit.commands(), [103, 102]);

        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.loses_reply_to = vec![103];
        unit.ignores = true;
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::NotChanged));
        assert_eq!(unit.commands(), [103]);
        assert!(answer.names.previous.is_empty() && answer.names.lost.is_empty());
    }

    #[test]
    fn an_unconfirmed_save_stays_unconfirmed_when_the_names_are_read_again() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.loses_reply_to = vec![102];
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Unconfirmed));
        assert!(answer.note.contains("is active now"));
        for _ in 0..2 {
            let names = folder.read(&mut unit).names;
            assert!(names.save_unsure && !names.unsaved);
            assert_eq!(names.previous[0].name, "Water cold");
        }
        let again = folder.job(&mut unit, &Aquaero4Change::Save);
        assert_eq!(again.outcome, Some(Aquaero4Outcome::NotChanged));
        assert_eq!(unit.commands(), [103, 102]);
        unit.stored[0x037..0x042].copy_from_slice(b"Water cold\0");
        unit.lose_power();
        let names = folder.read(&mut unit).names;
        assert!(names.lost[0].name == "New" && !names.save_unsure);
    }

    #[test]
    fn a_save_counts_only_once_the_memory_is_no_longer_busy() {
        for (free, outcome) in [
            (9, Aquaero4Outcome::SaveSent),
            (99, Aquaero4Outcome::Unconfirmed),
        ] {
            let folder = Folder::new();
            let mut unit = Unit::new();
            unit.at_look(6, |r| r[0x177] = 1 << 5);
            unit.at_look(free - 6, |r| r[0x177] = 0);
            let answer = folder.job(&mut unit, &rename("New"));
            assert_eq!(answer.outcome, Some(outcome));
            assert_eq!(unit.looks, free.min(14));
            let unsure = outcome == Aquaero4Outcome::Unconfirmed;
            assert_eq!(folder.read(&mut unit).names.save_unsure, unsure);
        }
    }

    #[test]
    fn a_save_that_cannot_be_noted_first_is_not_sent() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        let gone = folder.0.clone();
        unit.at_look(4, move |_| fs::remove_dir_all(gone).unwrap());
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Changed));
        assert!(answer.note.contains("could not note the save"));
        assert_eq!(unit.commands(), [103]);
    }

    #[test]
    fn a_change_planned_before_a_crash_was_not_lost() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        let report = folder.read(&mut unit).report;
        let name = stored_name("New").unwrap();
        let after = report
            .settings()
            .renamed(&[(NamedSensor::new(0).unwrap(), name)]);
        Records::new(&folder.0, SERIAL)
            .stage(&report, &after)
            .unwrap();
        let names = folder.read(&mut unit).names;
        assert!(names.lost.is_empty() && names.previous.is_empty() && !names.unsaved);
    }

    #[test]
    fn a_name_the_aquaero_cannot_hold_or_already_has_is_refused() {
        let folder = Folder::new();
        let mut unit = Unit::new();
        for (name, reason) in [
            ("Twelve chars", "11"),
            ("Ångström", "Å"),
            ("Water cold ", "already"),
        ] {
            let answer = folder.job(&mut unit, &rename(name));
            assert!(answer.note.contains(reason), "{}", answer.note);
        }
        assert!(unit.sent.is_empty());
    }
}
