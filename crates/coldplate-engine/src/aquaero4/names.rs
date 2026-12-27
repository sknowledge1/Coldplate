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
    Command, Output, SETTINGS_LEN, Settings, StatusReport, StoredName, TEMPERATURES,
    USB_PRODUCT_ID, stored_name,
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

fn save_unsure() -> String {
    tr("The aquaero did not confirm the save. The change is active and may be lost without power.")
}

#[derive(Debug, Clone, Copy)]
pub struct Quiet(Instant);

impl Quiet {
    pub fn known() -> Self {
        Self(Instant::now())
    }

    pub(super) fn first(report: &StatusReport, now: Instant) -> Self {
        Self(now + report.relay_time())
    }

    pub fn note(&mut self, report: &StatusReport, now: Instant) {
        if report.alarm() {
            self.0 = self.0.max(now + report.alarm_wait());
        }
    }

    fn check(self, now: Instant) -> Result<(), String> {
        let left = self.0.saturating_duration_since(now);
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

struct Record {
    save_sent: bool,
    before: Settings,
    after: Settings,
}

impl Record {
    fn read(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        let (&state, blocks) = bytes.split_first()?;
        let (before, after) = blocks.split_at_checked(SETTINGS_LEN)?;
        Some(Self {
            save_sent: match state {
                0 => false,
                1 => true,
                _ => return None,
            },
            before: Settings::from_bytes(before)?,
            after: Settings::from_bytes(after)?,
        })
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let mut bytes = vec![u8::from(self.save_sent)];
        bytes.extend_from_slice(self.before.as_bytes());
        bytes.extend_from_slice(self.after.as_bytes());
        crate::profiles::write_whole(path, &bytes)?;
        fs::File::open(path)?.sync_all()?;
        fs::File::open(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
    }

    fn sensors(&self) -> impl Iterator<Item = usize> + '_ {
        (0..TEMPERATURES).filter(|&n| self.before.stored_name(n) != self.after.stored_name(n))
    }

    fn old_names(&self) -> Vec<(usize, StoredName)> {
        self.sensors()
            .map(|n| (n, self.before.stored_name(n)))
            .collect()
    }

    fn lost_in(&self, now: &Settings) -> bool {
        !now.holds(&self.after)
            && self
                .sensors()
                .all(|n| now.stored_name(n) == self.before.stored_name(n))
    }
}

fn shown(settings: &Settings, sensors: impl Iterator<Item = usize>) -> Vec<Aquaero4Rename> {
    sensors
        .map(|sensor| Aquaero4Rename {
            sensor,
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
            sensors: (0..TEMPERATURES).map(|n| now.name(n)).collect(),
            previous: standing
                .as_ref()
                .map(|record| shown(&record.before, record.sensors()))
                .unwrap_or_default(),
            lost: lost
                .map(|record| shown(&record.after, record.sensors()))
                .unwrap_or_default(),
            unsaved: standing.is_some_and(|record| !record.save_sent),
        }
    }

    fn stage(&self, report: &StatusReport, after: &Settings) -> io::Result<Record> {
        fs::create_dir_all(&self.0)?;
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
            save_sent: false,
            before,
            after: after.clone(),
        };
        record.write(&self.pending())?;
        Ok(record)
    }

    fn withdraw(&self) {
        let _ = fs::remove_file(self.pending());
    }

    fn save_sent(&self, record: Record) -> io::Result<()> {
        Record {
            save_sent: true,
            ..record
        }
        .write(&self.done())?;
        match fs::remove_file(self.pending()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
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
) -> Result<Vec<(usize, StoredName)>, String> {
    let mut names: Vec<(usize, StoredName)> = Vec::new();
    for rename in renames {
        if rename.sensor >= TEMPERATURES || names.iter().any(|(n, _)| *n == rename.sensor) {
            return Err(changed());
        }
        let name = stored_name(&rename.name).map_err(|error| error.to_string())?;
        if now.name(rename.sensor) != rename.name.trim() {
            names.push((rename.sensor, name));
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
        names: &[(usize, StoredName)],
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
        for _ in 0..LOOKS {
            let fresh = self.look()?;
            if !fresh.report.saving() {
                return Ok(fresh);
            }
        }
        Err(save_unsure())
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
    if records.describe(&now) != review.names {
        return unsent(&first, changed());
    }
    let standing = records.standing(&now);
    let names = match (change, &standing) {
        (Aquaero4Change::Rename(renames), _) => match new_names(renames, &now) {
            Ok(names) => names,
            Err(reason) => return unsent(&first, reason),
        },
        (Aquaero4Change::Restore, Some(record)) => record.old_names(),
        (Aquaero4Change::Save, Some(record)) if !record.save_sent => Vec::new(),
        _ => return unsent(&first, changed()),
    };

    let (active, record) = if let (Aquaero4Change::Save, Some(record)) = (change, standing) {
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
                return Ok(Answer::new(
                    &fresh.report,
                    &records,
                    Some(Unconfirmed),
                    unsure(),
                ));
            }
            (_, None) => return Err(Failure::new(Unconfirmed, unsure())),
        }
    };

    let sent = sender.send(Command::Save, &active, &[]);
    if let Err(error) = &sent
        && hidraw::sent_nothing(error)
    {
        let note = may_be_lost(&error.to_string());
        return Ok(Answer::new(&active.report, &records, Some(Changed), note));
    }
    let fresh = sender
        .settled()
        .map_err(|_| Failure::new(Unconfirmed, save_unsure()))?;
    let held = fresh.report.settings().holds(&record.after);
    let (outcome, note) = if sent.is_err() || !held {
        (Unconfirmed, save_unsure())
    } else if let Err(error) = records.save_sent(record) {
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
        loses_replies: bool,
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
                loses_replies: false,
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
            if self.loses_replies {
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

    #[test]
    fn a_refused_change_sends_nothing_and_says_why() {
        type Edit = fn(&mut [u8; 552]);
        let edits: [(&str, Edit); 11] = [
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
            ("too old", |_| ()),
        ];
        for look in [1, 2] {
            for (reason, edit) in edits {
                let folder = Folder::new();
                let mut unit = Unit::new();
                let review = folder.read(&mut unit);
                unit.at_look(look, edit);
                let slow = |_: bool| {
                    if reason == "too old" {
                        std::thread::sleep(OLDEST_STATUS + Duration::from_millis(5));
                    }
                    Ok(())
                };
                let answer = folder.reviewed(&mut unit, &review, &rename("New"), &slow);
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
    fn after_an_alarm_nothing_is_sent_until_the_relay_time_and_a_minute_are_over() {
        let mut report = made_up(1);
        report[0x12D] = 20;
        let calm = StatusReport::parse(&report).unwrap();
        report[0x1D9] = 1;
        let alarm = StatusReport::parse(&report).unwrap();
        let now = Instant::now();
        let after = |seconds| now + Duration::from_secs(seconds);
        let started = Quiet::first(&calm, now);
        assert!(started.check(after(19)).is_err() && started.check(after(20)).is_ok());
        let mut quiet = started;
        quiet.note(&alarm, now);
        quiet.note(&calm, after(1));
        assert!(quiet.check(after(79)).unwrap_err().contains("2 s"));
        assert!(quiet.check(after(80)).is_ok());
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
        unit.loses_replies = true;
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::Unconfirmed));
        assert_eq!(unit.commands(), [103, 102]);
        assert!(answer.names.unsaved);

        let folder = Folder::new();
        let mut unit = Unit::new();
        unit.loses_replies = true;
        unit.ignores = true;
        let answer = folder.job(&mut unit, &rename("New"));
        assert_eq!(answer.outcome, Some(Aquaero4Outcome::NotChanged));
        assert_eq!(unit.commands(), [103]);
        assert!(answer.names.previous.is_empty() && answer.names.lost.is_empty());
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
