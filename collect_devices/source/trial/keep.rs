use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream_xt::SECONDARY_REPORT;
use coldplate_proto::checksum::report_checksum_is_valid;
use coldplate_proto::octo::{self, SAVE_REPORT};
use serde::{Deserialize, Serialize};

use super::readings::reading;
use super::{AQUAERO, AQUASTREAM_XT, CONTROL, OCTO, SETUP, board, forms, seal};
use crate::record::{Answer, Fault, Link, Step, Time, Write};

pub(crate) const GAP: Duration = Duration::from_millis(500);
pub(crate) const RESTORE: &str = "COLDPLATE_COLLECT_RESTORE";
const UNIT: &str = "coldplate-collect-restore.service";
const AUTOSTART: &str = "coldplate-collect-restore.desktop";
const ROUNDS: usize = 3;
pub(crate) const BACK: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Baseline {
    pub product: u16,
    pub serial: String,
    pub firmware: u16,
    pub starts: Option<u32>,
    pub settings: Vec<u8>,
    pub names: Vec<u8>,
    pub overrides: Vec<u8>,
    pub safe: Vec<u8>,
    pub pumps: Vec<usize>,
    pub save_by_feature: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum What {
    Settings,
    Names,
    Overrides,
    Saved,
    Asked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Planned {
    pub what: What,
    pub report: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub baseline: Baseline,
    pub planned: Vec<Planned>,
    path: PathBuf,
}

impl Kept {
    pub fn asked(&self) -> bool {
        self.planned.iter().any(|p| p.what == What::Asked)
    }
}

pub(crate) struct Log {
    file: File,
}

impl Log {
    pub fn add(&mut self, what: What, report: &[u8]) -> Result<(), String> {
        let planned = Planned {
            what,
            report: report.to_vec(),
        };
        let mut line = serde_json::to_vec(&planned).map_err(|e| e.to_string())?;
        line.push(b'\n');
        self.file
            .write_all(&line)
            .and_then(|()| self.file.sync_data())
            .map_err(|e| cannot_keep(&e))
    }
}

fn cannot_keep(error: &dyn std::fmt::Display) -> String {
    trf(
        "The way back could not be saved, so nothing was changed: {0}",
        &[&error],
    )
}

fn sync(folder: &Path) -> std::io::Result<()> {
    File::open(folder)?.sync_all()
}

fn private(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

fn durable(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = private(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub(crate) fn stem(product: u16, serial: &str) -> String {
    let serial: String = serial.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("{product:04x}-{serial}")
}

#[derive(Clone, Debug)]
pub(crate) struct Keep {
    folder: PathBuf,
}

impl Keep {
    pub fn open() -> Result<Self, String> {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))
            .ok_or_else(|| cannot_keep(&"HOME"))?;
        Self::at(state.join("coldplate-collect"))
    }

    pub fn at(folder: PathBuf) -> Result<Self, String> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .map_err(|e| cannot_keep(&e))?;
        Ok(Self { folder })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn begin(&self, baseline: &Baseline) -> Result<Log, String> {
        let stem = stem(baseline.product, &baseline.serial);
        let path = self.folder.join(format!("{stem}.json"));
        let draft = self.folder.join(format!("{stem}.draft"));
        let changes = path.with_extension("changes");
        let bytes = serde_json::to_vec(baseline).map_err(|e| e.to_string())?;
        if path.exists() {
            return Err(unfinished());
        }
        let file = (|| {
            let file = private(&changes)?;
            file.sync_all()?;
            durable(&draft, &bytes)?;
            fs::hard_link(&draft, &path)?;
            fs::remove_file(&draft)?;
            sync(&self.folder)?;
            self.folder.parent().map_or(Ok(()), sync)?;
            Ok(file)
        })();
        let file = file.map_err(|e: std::io::Error| match e.kind() {
            ErrorKind::AlreadyExists => unfinished(),
            _ => cannot_keep(&e),
        })?;
        if fs::read(&path).ok().as_deref() != Some(&bytes[..]) {
            return Err(cannot_keep(&path.display()));
        }
        Ok(Log { file })
    }

    pub fn pending(&self) -> Vec<Kept> {
        let mut found: Vec<Kept> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|path| Self::read(&path))
            .collect();
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found
    }

    fn read(path: &Path) -> Option<Kept> {
        let baseline = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let lines = fs::read(path.with_extension("changes")).unwrap_or_default();
        let planned = lines
            .split(|&b| b == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect();
        Some(Kept {
            baseline,
            planned,
            path: path.to_path_buf(),
        })
    }

    pub fn waits(&self) -> bool {
        self.pending().iter().any(|kept| !kept.asked())
    }

    pub fn mark_asked(&self, kept: &Kept) -> Result<(), String> {
        let mut file = OpenOptions::new()
            .append(true)
            .open(kept.path.with_extension("changes"))
            .map_err(|e| cannot_keep(&e))?;
        file.write_all(b"\n").map_err(|e| cannot_keep(&e))?;
        Log { file }.add(What::Asked, &[])
    }

    pub fn find(&self, product: u16, serial: &str) -> Option<Kept> {
        Self::read(&self.folder.join(format!("{}.json", stem(product, serial))))
    }

    pub fn unfinished(&self, product: u16, serial: &str) -> bool {
        self.folder
            .join(format!("{}.json", stem(product, serial)))
            .exists()
    }

    pub fn settle(&self, product: u16, serial: &str) -> Result<(), String> {
        let path = self.folder.join(format!("{}.json", stem(product, serial)));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let done = |path: &Path, kind: &str| {
            path.with_file_name(format!("{}-{now}.{kind}.done", stem(product, serial)))
        };
        let changes = path.with_extension("changes");
        fs::rename(&path, done(&path, "baseline"))
            .and_then(|()| fs::rename(&changes, done(&changes, "changes")))
            .and_then(|()| sync(&self.folder))
            .map_err(|e| e.to_string())
    }
}

pub(crate) fn unfinished() -> String {
    tr("Tests on this device ended early. Restore its settings first.")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Program {
    pub path: PathBuf,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Login {
    pub config: PathBuf,
    pub systemd: bool,
    pub program: Program,
}

impl Login {
    fn unit(&self) -> PathBuf {
        self.config.join("systemd/user").join(UNIT)
    }

    fn wanted(&self) -> PathBuf {
        self.config
            .join("systemd/user/default.target.wants")
            .join(UNIT)
    }

    fn entry(&self) -> PathBuf {
        self.config.join("autostart").join(AUTOSTART)
    }

    fn command(&self) -> Vec<String> {
        std::iter::once(self.program.path.to_string_lossy().into_owned())
            .chain(self.program.arguments.iter().cloned())
            .collect()
    }

    pub fn add(&self, keep: &Keep) -> Result<(), String> {
        let state = keep.folder().parent().unwrap_or(keep.folder());
        self.write(&format!("XDG_STATE_HOME={}", state.display()))
            .map_err(|e| cannot_keep(&e))
    }

    fn write(&self, state: &str) -> std::io::Result<()> {
        if !self.systemd {
            let words: Vec<_> = std::iter::once(state.to_owned())
                .chain(self.command())
                .map(|w| {
                    let mut quoted = String::new();
                    for c in w.chars() {
                        match c {
                            '\\' => quoted.push_str("\\\\\\\\"),
                            '"' | '`' | '$' => {
                                quoted.push_str("\\\\");
                                quoted.push(c);
                            }
                            '%' => quoted.push_str("%%"),
                            _ => quoted.push(c),
                        }
                    }
                    format!("\"{quoted}\"")
                })
                .collect();
            let text = format!(
                "[Desktop Entry]\nType=Application\nName=Coldplate Device Collector\nTerminal=false\nExec=env {RESTORE}=1 {}\n",
                words.join(" ")
            );
            let path = self.entry();
            let folder = path.parent().unwrap_or(&self.config);
            fs::create_dir_all(folder)?;
            durable(&path, text.as_bytes())?;
            return sync(folder);
        }
        let quoted = |word: &str| {
            let word = word.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{}\"", word.replace('%', "%%"))
        };
        let words: Vec<_> = self
            .command()
            .iter()
            .map(|w| quoted(w).replace('$', "$$"))
            .collect();
        let text = format!(
            "[Unit]\nDescription=Coldplate Device Collector puts your settings back\n\n[Service]\nType=oneshot\nEnvironment={RESTORE}=1 {}\nExecStart={}\nTimeoutStartSec=10min\n\n[Install]\nWantedBy=default.target\n",
            quoted(state),
            words.join(" ")
        );
        let (unit, wanted) = (self.unit(), self.wanted());
        let folder = wanted.parent().unwrap_or(&self.config);
        fs::create_dir_all(folder)?;
        durable(&unit, text.as_bytes())?;
        match std::os::unix::fs::symlink(Path::new("..").join(UNIT), &wanted) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        sync(folder)?;
        unit.parent().map_or(Ok(()), sync)
    }

    pub fn remove(&self) {
        for path in [self.wanted(), self.unit(), self.entry()] {
            _ = fs::remove_file(path);
        }
    }

    #[cfg(test)]
    pub fn present(&self) -> bool {
        self.wanted().is_symlink() || self.entry().exists()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    PutBack,
    KeepNew,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Restored {
    Nothing,
    Done,
    Ask(Vec<String>),
    Standing,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct How {
    pub held: bool,
    pub by_hand: bool,
    pub choice: Option<Choice>,
}

pub(crate) fn standing() -> String {
    tr(
        "The pump did not start again. Switch the computer off now. Your settings are put back after the next login.",
    )
}

type Group = (u8, usize);

fn group(product: u16, at: usize) -> Option<Group> {
    if let Some(board) = board(product) {
        for (n, out) in board.outs.iter().enumerate() {
            if (out.setup..out.setup + SETUP).contains(&at)
                || (out.control..out.control + CONTROL).contains(&at)
            {
                return Some((0, n));
            }
        }
        let (first, count) = board.lights;
        if (first..first + 70 * count).contains(&at) {
            return Some((1, (at - first) / 70));
        }
    }
    (product == AQUAERO && (0x20C..0x20C + 240).contains(&at)).then(|| (0, (at - 0x20C) / 20))
}

struct Split {
    target: Vec<u8>,
    foreign: Vec<String>,
}

fn place(product: u16, names: bool, group: Option<Group>, at: usize) -> String {
    match group {
        Some((_, n)) if names => trf("name {0}", &[&(n + 1)]),
        Some((0, n)) if product == super::D5_NEXT => {
            if n == 0 {
                tr("fan output")
            } else {
                tr("pump")
            }
        }
        Some((0, n)) => trf("output {0}", &[&(n + 1)]),
        Some((_, n)) => trf("light controller {0}", &[&(n + 1)]),
        None => trf("setting at position {0}", &[&at]),
    }
}

fn split(kept: &Kept, what: What, now: &[u8], how: How) -> Split {
    let product = kept.baseline.product;
    let names = what == What::Names;
    let base = if names {
        &kept.baseline.names
    } else {
        &kept.baseline.settings
    };
    let mut tested: Vec<&[u8]> = kept
        .planned
        .iter()
        .filter(|p| p.what == what && p.report.len() == base.len())
        .map(|p| &p.report[..])
        .collect();
    if !names && kept.baseline.safe.len() == base.len() {
        tested.push(&kept.baseline.safe);
    }
    let sealed = forms(product).is_some_and(|f| f.sealed);
    let end = base.len() - if sealed { 2 } else { 0 };
    let untouched = !kept.asked() && tested.iter().any(|t| t[..end] == now[..end]);
    let by_itself = !kept.asked() && !how.by_hand;
    let mut target = now.to_vec();
    let mut foreign = Vec::new();
    let mut groups: Vec<(Option<Group>, Vec<usize>)> = Vec::new();
    for at in (0..end).filter(|&at| now[at] != base[at]) {
        let key = if names {
            (at >= 3).then(|| (2, (at - 3) / 24))
        } else {
            group(product, at)
        };
        match groups.iter_mut().find(|(k, places)| match key {
            Some(_) => *k == key,
            None => k.is_none() && places.last() == Some(&(at - 1)),
        }) {
            Some((_, places)) => places.push(at),
            None => groups.push((key, vec![at])),
        }
    }
    for (key, places) in groups {
        let same = |t: &&[u8]| places.iter().all(|&at| t[at] == now[at]);
        let ours = untouched || by_itself && tested.iter().any(same);
        if ours || how.choice == Some(Choice::PutBack) {
            for at in places {
                target[at] = base[at];
            }
        } else if how.choice.is_none() {
            foreign.push(place(product, names, key, places[0]));
        }
    }
    seal(product, &mut target);
    Split { target, foreign }
}

struct Mail<'a> {
    link: &'a mut dyn Link,
    time: &'a dyn Time,
    began: Duration,
    last: Option<Duration>,
    steps: Vec<Step>,
}

impl Mail<'_> {
    fn gap(&mut self) {
        if let Some(last) = self.last {
            let passed = self.time.now().saturating_sub(last);
            self.time.wait(GAP.saturating_sub(passed));
        }
    }

    fn read(&mut self, id: u8, len: usize, sealed: bool) -> Result<Vec<u8>, String> {
        let mut why = tr("The device does not answer.");
        for _ in 0..2 * ROUNDS {
            self.gap();
            let read = self.link.feature(id, len);
            self.last = Some(self.time.now());
            match read {
                Ok(report) if report.len() == len || !sealed => {
                    if !sealed || report_checksum_is_valid(&report) {
                        return Ok(report);
                    }
                    why = tr("The device sent a damaged report.");
                }
                Ok(_) => why = tr("The device sent a damaged report."),
                Err(Fault::Gone) => return Err(tr("The device is gone.")),
                Err(_) => {}
            }
        }
        Err(why)
    }

    fn send(&mut self, write: Write) -> Result<(), String> {
        self.gap();
        let at = self.time.now();
        let sent = match &write {
            Write::Feature(r) => self.link.set_feature(r),
            Write::Output(r) => self.link.output(r),
            Write::Bulk(r) => self.link.bulk(r),
        };
        let now = self.time.now();
        self.last = Some(now);
        let answer = match sent {
            Ok(()) => Answer::Ok,
            Err(Fault::Refused) => Answer::Refused,
            Err(Fault::Gone) => return Err(tr("The device is gone.")),
            Err(_) => Answer::None,
        };
        self.steps.push(Step {
            test: "restore",
            at: (at.saturating_sub(self.began)).as_millis() as u64,
            write,
            answer,
            took: now.saturating_sub(at).as_millis() as u64,
            read: None,
            status: Vec::new(),
        });
        Ok(())
    }

    fn status(&mut self, product: u16, wait: Duration) -> Option<Vec<u8>> {
        let end = self.time.now() + wait;
        loop {
            if forms(product).is_some_and(|f| f.answers_status) {
                self.gap();
                let read = self.link.feature(4, 66);
                self.last = Some(self.time.now());
                return read.ok();
            }
            while let Ok(Some(report)) = self.link.input(Duration::ZERO) {
                if reading(product, &report).is_some() {
                    return Some(report);
                }
            }
            if self.time.now() >= end {
                return None;
            }
            self.time.wait(Duration::from_millis(100));
        }
    }

    fn settings(&mut self, kept: &Kept, report: Vec<u8>) -> Result<(), String> {
        self.send(Write::Feature(report))?;
        if kept.baseline.product == AQUASTREAM_XT {
            self.send(Write::Feature(SECONDARY_REPORT.to_vec()))?;
        }
        Ok(())
    }

    fn pumps_turn(&mut self, kept: &Kept) -> Result<bool, String> {
        let base = &kept.baseline;
        while let Ok(Some(_)) = self.link.input(Duration::ZERO) {}
        let mut pushed = None;
        let mut turning = 0;
        while turning < 3 {
            let Some(status) = self.status(base.product, BACK) else {
                break;
            };
            let outs = reading(base.product, &status).unwrap_or_default().outs;
            if base
                .pumps
                .iter()
                .all(|&n| outs.get(n).is_none_or(|t| t.rpm > 0))
            {
                turning += 1;
                continue;
            }
            turning = 0;
            match pushed {
                None => {
                    self.settings(kept, base.safe.clone())?;
                    pushed = Some(self.time.now());
                }
                Some(since) if self.time.now().saturating_sub(since) >= BACK => return Ok(false),
                Some(_) => {}
            }
        }
        Ok(true)
    }
}

pub(crate) fn serial_in(product: u16, status: &[u8]) -> Option<String> {
    let known = matches!(
        product,
        super::OCTO | super::QUADRO | super::D5_NEXT | super::HIGH_FLOW | super::FARBWERK_360
    );
    known.then(|| {
        format!(
            "{:05}-{:05}",
            super::word(status, 3),
            super::word(status, 5)
        )
    })
}

pub(crate) fn restore(
    kept: &Kept,
    link: &mut dyn Link,
    time: &dyn Time,
    how: How,
) -> Result<(Restored, Vec<Step>), String> {
    let base = &kept.baseline;
    let mut mail = Mail {
        link,
        time,
        began: time.now(),
        last: None,
        steps: Vec::new(),
    };
    let forms = forms(base.product).ok_or_else(|| tr("This device cannot be restored."))?;
    let done = |what: What| kept.planned.iter().any(|p| p.what == what);
    let Some((id, len)) = forms.settings.filter(|_| !base.settings.is_empty()) else {
        return Ok((Restored::Nothing, Vec::new()));
    };
    let len = if forms.sealed {
        len
    } else {
        base.settings.len().max(len)
    };
    let mut restarted = false;
    if !how.held {
        let status = mail
            .status(base.product, Duration::from_secs(4))
            .ok_or_else(|| tr("The device sends no readings."))?;
        let now = reading(base.product, &status).unwrap_or_default();
        let other = serial_in(base.product, &status).is_some_and(|s| s != base.serial);
        if other || now.firmware != base.firmware {
            return Err(tr(
                "This is another device or another firmware. Nothing was changed.",
            ));
        }
        restarted = now.starts != base.starts;
    }
    if how.held && !base.pumps.is_empty() && !mail.pumps_turn(kept)? {
        return Ok((Restored::Standing, mail.steps));
    }
    let overridden = |status: &[u8]| {
        octo::Status::parse(status).map_or_else(
            |_| Vec::new(),
            |s| octo::override_packet(&s.overrides()).to_vec(),
        )
    };
    let mut wrote = false;
    let open = !restarted && !kept.asked();
    if base.product == OCTO && done(What::Overrides) && !base.overrides.is_empty() && open {
        for _ in 0..ROUNDS {
            let now = mail
                .status(base.product, Duration::from_secs(3))
                .map(|s| overridden(&s))
                .unwrap_or_default();
            let ours = kept
                .planned
                .iter()
                .any(|p| p.what == What::Overrides && p.report == now);
            if now == base.overrides || !how.held && !ours {
                break;
            }
            mail.send(Write::Bulk(base.overrides.clone()))?;
            mail.time.wait(Duration::from_millis(1_500));
            while let Ok(Some(_)) = mail.link.input(Duration::ZERO) {}
        }
    }
    let how = How {
        choice: how.choice.or(how.held.then_some(Choice::PutBack)),
        ..how
    };
    let mut foreign = Vec::new();
    let back = |mail: &mut Mail, foreign: &mut Vec<String>, what: What, id: u8, len: usize| {
        for round in 0..=ROUNDS {
            let now = mail.read(id, len, forms.sealed)?;
            let known = if what == What::Names {
                base.names.len()
            } else {
                base.settings.len()
            };
            if now.len() != known {
                return Err(tr("The report has another length. Nothing was changed."));
            }
            let split = split(kept, what, &now, how);
            if now == split.target {
                foreign.extend(split.foreign);
                return Ok(round > 0);
            }
            if round == ROUNDS {
                break;
            }
            if what == What::Names {
                mail.send(Write::Feature(split.target))?;
            } else {
                mail.settings(kept, split.target)?;
            }
        }
        Err(tr("The device did not take its old settings back."))
    };
    let unsaved_names = kept
        .planned
        .iter()
        .rev()
        .take_while(|p| p.what != What::Saved)
        .any(|p| p.what == What::Names);
    let by_itself = !how.by_hand && !kept.asked();
    wrote |= back(&mut mail, &mut foreign, What::Settings, id, len)?;
    if done(What::Names)
        && let Some((id, len)) = forms.names
    {
        let lost = unsaved_names && restarted && by_itself;
        if lost && mail.read(id, len, true)? != base.names {
            mail.send(Write::Feature(base.names.clone()))?;
        }
        wrote |= back(&mut mail, &mut foreign, What::Names, id, len)?;
        wrote |= unsaved_names && (by_itself || foreign.is_empty());
    }
    if forms.saves && (wrote || how.held && !kept.planned.is_empty()) {
        let report = SAVE_REPORT.to_vec();
        mail.send(if base.save_by_feature {
            Write::Feature(report)
        } else {
            Write::Output(report)
        })?;
        mail.time.wait(Duration::from_millis(1_500));
        back(&mut mail, &mut foreign, What::Settings, id, len)?;
        if done(What::Names)
            && let Some((id, len)) = forms.names
        {
            back(&mut mail, &mut foreign, What::Names, id, len)?;
        }
    }
    foreign.sort();
    foreign.dedup();
    let outcome = if !foreign.is_empty() {
        Restored::Ask(foreign)
    } else if wrote {
        Restored::Done
    } else {
        Restored::Nothing
    };
    Ok((outcome, mail.steps))
}
