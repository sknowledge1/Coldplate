use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use coldplate_i18n::tr_later;

use crate::collect::Reader;
use crate::families::{self, Family};
use crate::folder::UNSTEADY;
use crate::record::{Fault, Kind, Missing, Recording};

pub(super) const SECONDS: u64 = 120;
const POLL: Duration = Duration::from_secs(1);
const QUIET: Duration = Duration::from_millis(1500);
const ENOUGH_TO_ASK: Duration = Duration::from_secs(8);
const TRIES: u8 = 3;

pub(super) struct Source {
    pub recording: Recording,
    pub reader: Option<Box<dyn Reader>>,
}

pub(super) fn why(fault: &Fault) -> String {
    match fault {
        Fault::Refused => tr_later("the device refused it").into(),
        Fault::NoAnswer => tr_later("the device did not answer").into(),
        Fault::Gone => tr_later("the device went away").into(),
        Fault::Other(why) => why.clone(),
    }
}

pub(super) fn playable(recording: &Recording) -> bool {
    families::of(recording).known() && !recording.stream.is_empty()
}

fn file(id: u8) -> String {
    format!("feature-{id:02x}.bin")
}

struct Wanted {
    id: u8,
    len: usize,
    tries: u8,
}

type Seen<'a> = Box<dyn FnOnce(&Recording) + Send + 'a>;

pub(super) struct Tap<'a> {
    reader: Box<dyn Reader>,
    recording: Recording,
    family: &'static Family,
    start: Instant,
    wanted: VecDeque<Wanted>,
    last: Instant,
    next_poll: Instant,
    seen: Option<Seen<'a>>,
}

impl<'a> Tap<'a> {
    pub fn new(
        mut recording: Recording,
        reader: Box<dyn Reader>,
        seen: impl FnOnce(&Recording) + Send + 'a,
    ) -> Self {
        let family = families::of(&recording);
        let polled = |id: u8| family.status == Some((Kind::Feature, id));
        let mut listed: Vec<(u8, usize)> = Vec::new();
        for (&number, reports) in &recording.reports {
            for &(kind, id, len) in reports.iter().filter(|r| r.0 == Kind::Feature) {
                let reason = if number != recording.interface {
                    tr_later("it belongs to another part of the device")
                } else if !family.reads(id) {
                    tr_later("a command, so it was not requested")
                } else if polled(id) {
                    continue;
                } else {
                    listed.push((id, usize::from(len)));
                    continue;
                };
                recording.missing.push(Missing {
                    what: format!("{} 0x{id:02x}", kind.text()),
                    why: reason.into(),
                });
            }
        }
        let names = family.names.map(|names| names.report);
        listed.sort_by_key(|&(id, _)| (family.settings != Some(id), names != Some(id), id));
        let now = Instant::now();
        Self {
            reader,
            recording,
            family,
            start: now,
            wanted: listed
                .into_iter()
                .map(|(id, len)| Wanted { id, len, tries: 0 })
                .collect(),
            last: now,
            next_poll: now,
            seen: Some(Box::new(seen)),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    fn store(&mut self, report: &[u8]) {
        let ms = self.start.elapsed().as_millis() as u64;
        self.recording.stream.push((ms, report.to_vec()));
        self.last = Instant::now();
    }

    fn poll(&mut self, id: u8) {
        self.next_poll = Instant::now() + POLL;
        let listed = self.recording.reports.get(&self.recording.interface);
        let len = listed.and_then(|all| {
            all.iter()
                .find(|r| (r.0, r.1) == (Kind::Feature, id))
                .map(|r| usize::from(r.2))
        });
        if let Some(Ok(report)) = len.map(|len| self.reader.feature(id, len))
            && report.first() == Some(&id)
        {
            self.store(&report);
        }
    }

    fn fetch(&mut self) {
        let Some(mut wanted) = self.wanted.pop_front() else {
            return;
        };
        self.last = Instant::now();
        let name = file(wanted.id);
        let picture = self
            .family
            .withheld
            .iter()
            .any(|w| (w.kind, w.id) == (Kind::Feature, wanted.id));
        wanted.tries += 1;
        let again = match self.reader.feature(wanted.id, wanted.len) {
            Ok(report) if report.first() == Some(&wanted.id) => {
                let old = self.recording.files.insert(name, report.clone());
                if picture || old.as_ref() == Some(&report) {
                    return;
                }
                tr_later("two reads differed, the last one is kept").to_owned()
            }
            Ok(_) => tr_later("the device answered with something else").to_owned(),
            Err(fault) => why(&fault),
        };
        if wanted.tries < TRIES {
            self.wanted.push_back(wanted);
        } else {
            let what = format!("feature 0x{:02x}", wanted.id);
            let kept = self.recording.files.contains_key(&file(wanted.id));
            self.recording.missing.push(Missing {
                what: if kept {
                    format!("{UNSTEADY}{what}")
                } else {
                    what
                },
                why: again,
            });
        }
    }

    fn tell(&mut self) {
        let asked = |id: Option<u8>| {
            id.is_none_or(|id| !self.wanted.iter().any(|w| w.id == id && w.tries == 0))
        };
        let ready = asked(self.family.names.map(|n| n.report)) && !self.recording.stream.is_empty();
        if (ready || self.start.elapsed() > ENOUGH_TO_ASK)
            && let Some(seen) = self.seen.take()
        {
            seen(&self.recording);
        }
    }

    pub fn finish(mut self, limit: Duration) -> Recording {
        while !self.wanted.is_empty() && self.start.elapsed() < limit {
            self.fetch();
        }
        for wanted in std::mem::take(&mut self.wanted) {
            if !self.recording.files.contains_key(&file(wanted.id)) {
                self.recording.missing.push(Missing {
                    what: format!("feature 0x{:02x}", wanted.id),
                    why: tr_later("the time ran out").into(),
                });
            }
        }
        let status = self.family.status.map_or(1, |(_, id)| id);
        if !self
            .recording
            .stream
            .iter()
            .any(|(_, r)| r.first() == Some(&status))
        {
            self.recording.missing.push(Missing {
                what: "status".into(),
                why: tr_later("none arrived").into(),
            });
        }
        let first = self.recording.stream.first().map_or(0, |(at, _)| *at);
        for (at, _) in &mut self.recording.stream {
            *at -= first;
        }
        self.recording
    }

    pub fn lost(&mut self) {
        let seconds = self.start.elapsed().as_secs();
        self.recording.missing.push(Missing {
            what: format!("status after {seconds} seconds"),
            why: why(&Fault::Gone),
        });
        self.wanted.clear();
    }
}

impl Reader for &mut Tap<'_> {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        let status = self.family.status;
        let mut arrived = false;
        if let Some((Kind::Feature, id)) = status
            && Instant::now() >= self.next_poll
        {
            self.poll(id);
            arrived = true;
        }
        let report = self.reader.input()?;
        if let Some(report) = &report
            && let Some(&id) = report.first()
            && status != Some((Kind::Feature, id))
        {
            self.store(report);
            arrived |= status == Some((Kind::Input, id));
        }
        if arrived || self.last.elapsed() > QUIET {
            self.fetch();
        }
        self.tell();
        Ok(report)
    }

    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        match self.recording.files.get(&file(id)) {
            Some(report) => Ok(report.clone()),
            None => self.reader.feature(id, len),
        }
    }

    fn kernel(&self) -> BTreeMap<String, i32> {
        self.reader.kernel()
    }
}

#[cfg(any(windows, test))]
pub(crate) fn compared(recording: &Recording) -> Vec<u8> {
    let family = families::of(recording);
    let listed = recording.reports.get(&recording.interface);
    let reports = listed
        .into_iter()
        .flatten()
        .map(|report| (report.0, report.1));
    reports
        .filter(|&(kind, id)| {
            kind == Kind::Feature
                && family.reads(id)
                && family.status != Some((kind, id))
                && !family.withheld.iter().any(|w| (w.kind, w.id) == (kind, id))
        })
        .map(|(_, id)| id)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    struct Fake {
        input: Option<Vec<u8>>,
        asked: Arc<Mutex<Vec<u8>>>,
    }

    impl Reader for Fake {
        fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
            Ok(self.input.clone())
        }

        fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
            let mut asked = self.asked.lock().unwrap();
            asked.push(id);
            match id {
                5 => Err(Fault::Refused),
                7 => Ok([vec![7; len - 1], vec![asked.len() as u8]].concat()),
                _ => Ok([vec![id], vec![0; len - 1]].concat()),
            }
        }
    }

    fn recorded(
        product: u16,
        reports: &[(Kind, u8, u16)],
        input: Option<Vec<u8>>,
    ) -> (Recording, Vec<u8>) {
        let recording = Recording {
            product,
            interface: 1,
            reports: BTreeMap::from([(1, reports.to_vec())]),
            ..Recording::default()
        };
        let asked = Arc::new(Mutex::new(Vec::new()));
        let fake = Fake {
            input,
            asked: asked.clone(),
        };
        let mut seen = None;
        let mut tap = Tap::new(recording, Box::new(fake), |r| seen = Some(r.clone()));
        for _ in 0..20 {
            (&mut tap).input().unwrap();
        }
        let recording = tap.finish(Duration::from_secs(5));
        assert!(seen.is_some_and(|seen| !seen.stream.is_empty()));
        let asked = asked.lock().unwrap().clone();
        (recording, asked)
    }

    fn missing(recording: &Recording) -> Vec<&str> {
        recording.missing.iter().map(|m| m.what.as_str()).collect()
    }

    #[test]
    fn reports_are_read_twice_and_commands_never() {
        let listed = [
            (Kind::Input, 1, 327),
            (Kind::Feature, 2, 11),
            (Kind::Feature, 3, 1631),
            (Kind::Feature, 5, 20),
            (Kind::Feature, 7, 12),
            (Kind::Feature, 8, 1013),
        ];
        let (recording, asked) = recorded(0xf011, &listed, Some(vec![1; 327]));
        let times = |id: u8| asked.iter().filter(|&&n| n == id).count();
        assert_eq!(asked[..2], [3, 8]);
        assert_eq!([2, 3, 5, 7, 8].map(times), [0, 2, 3, 3, 2]);
        assert_eq!(
            missing(&recording),
            ["feature 0x02", "feature 0x05", "a steady feature 0x07"]
        );
        assert_eq!(recording.files["feature-08.bin"].len(), 1013);
        assert_eq!(recording.stream.len(), 20);
        assert_eq!(recording.stream[0].0, 0);
    }

    #[test]
    fn a_picture_is_read_once_and_a_silent_device_is_requested() {
        let listed = [(Kind::Input, 1, 164), (Kind::Feature, 0x0C, 1025)];
        let (_, asked) = recorded(0xf012, &listed, Some(vec![1; 164]));
        assert_eq!(asked, [0x0C]);
        let listed = [(Kind::Feature, 4, 66), (Kind::Feature, 6, 51)];
        let (recording, asked) = recorded(0xf0b6, &listed, None);
        assert_eq!(asked, [4, 6, 6]);
        assert_eq!(recording.stream.len(), 1);
        assert!(!recording.files.contains_key("feature-04.bin"));
        assert!(missing(&recording).is_empty());
    }

    #[test]
    fn a_display_that_changes_is_no_changed_setting() {
        let mut recording = Recording {
            product: 0xf001,
            product_name: "aquaero".into(),
            interface: 2,
            reports: [(
                2,
                vec![
                    (Kind::Input, 1, 903),
                    (Kind::Output, 7, 17),
                    (Kind::Feature, 8, 2113),
                    (Kind::Feature, 0x0B, 2707),
                ],
            )]
            .into(),
            ..Recording::default()
        };
        assert_eq!(compared(&recording), [0x0B]);
        recording.product = 0xf00d;
        recording.product_name = "QUADRO".into();
        recording.reports = [(2, vec![(Kind::Feature, 3, 961), (Kind::Feature, 8, 1013)])].into();
        assert_eq!(compared(&recording), [3, 8]);
    }
}
