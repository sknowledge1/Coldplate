use std::collections::VecDeque;
use std::io;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coldplate_device::aquaero::AquaeroFeed;
use coldplate_device::hidraw::Found;
use coldplate_ipc::aquaero::{Sent, check_status};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{SOFTWARE_SENSOR_COUNT, SoftwareValues};

use super::{Shown, Watch, changed, lock, still_connected};
use crate::readings::Source;
use crate::session::Session;

const PATIENCE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(5);
const REMEMBERED: usize = 8;

type Sending<S> = JoinHandle<Result<(S, Instant, SystemTime), String>>;

pub(super) trait Sender: Send + Sized + 'static {
    fn open(found: &Found) -> Result<Self, String>;
    fn send(&mut self, values: &SoftwareValues) -> io::Result<()>;
}

impl Sender for AquaeroFeed {
    fn open(found: &Found) -> Result<Self, String> {
        let node = found.node.as_ref().ok_or_else(changed)?;
        let sender = AquaeroFeed::open(node).map_err(|e| e.to_string())?;
        still_connected(found).then_some(sender).ok_or_else(changed)
    }

    fn send(&mut self, values: &SoftwareValues) -> io::Result<()> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to feed an aquaero"
        )]
        AquaeroFeed::send(self, values)
    }
}

pub(super) struct Feeder<S = AquaeroFeed> {
    sender: Option<S>,
    sending: Option<Sending<S>>,
    sent: VecDeque<SoftwareValues>,
    unconfirmed: Option<Instant>,
    lacking: Option<Instant>,
    retry: Option<Instant>,
    failure: Option<String>,
    problem: String,
    last: [Option<(Instant, u64)>; SOFTWARE_SENSOR_COUNT],
    ages: Vec<Option<Sent>>,
}

impl<S> Default for Feeder<S> {
    fn default() -> Self {
        Self {
            sender: None,
            sending: None,
            sent: VecDeque::new(),
            unconfirmed: None,
            lacking: None,
            retry: None,
            failure: None,
            problem: String::new(),
            last: Default::default(),
            ages: Vec::new(),
        }
    }
}

fn holds(shown: &SoftwareValues, sent: &SoftwareValues) -> bool {
    shown
        .iter()
        .zip(sent)
        .all(|(shown, sent)| sent.is_none() || shown == sent)
}

impl<S: Sender> Feeder<S> {
    fn collect(&mut self, now: Instant) {
        if self.sending.as_ref().is_none_or(|job| !job.is_finished()) {
            return;
        }
        let Some(job) = self.sending.take() else {
            return;
        };
        match job.join().unwrap_or_else(|_| Err(changed())) {
            Ok((sender, at, time)) => {
                self.sender = Some(sender);
                self.failure = None;
                self.unconfirmed.get_or_insert(now);
                let time = time
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                for (last, value) in self
                    .last
                    .iter_mut()
                    .zip(self.sent.back().into_iter().flatten())
                {
                    if value.is_some() {
                        *last = Some((at, time));
                    }
                }
            }
            Err(message) => {
                self.failure = Some(message);
                self.retry = Some(now + RETRY);
                self.unconfirmed = None;
                self.sent.clear();
            }
        }
    }

    pub(super) fn step(
        &mut self,
        found: &Found,
        shown: Option<&SoftwareValues>,
        values: Option<&SoftwareValues>,
        busy: bool,
        now: Instant,
    ) {
        self.collect(now);
        let Some(values) = values.filter(|v| v.iter().any(Option::is_some)) else {
            let sending = self.sending.take().filter(|job| !job.is_finished());
            *self = Self {
                sending,
                lacking: self.lacking,
                problem: std::mem::take(&mut self.problem),
                last: self.last,
                ages: std::mem::take(&mut self.ages),
                ..Self::default()
            };
            return;
        };
        let Some(shown) = shown else {
            self.unconfirmed = None;
            return;
        };
        if self.sent.iter().any(|sent| holds(shown, sent)) {
            self.unconfirmed = None;
        }
        if busy || self.sending.is_some() || self.retry.is_some_and(|at| now < at) {
            return;
        }
        self.retry = None;
        let (found, values) = (found.clone(), *values);
        let sender = self.sender.take();
        match crate::threads::spawn("aquaero-feed", move || {
            let mut sender = match sender {
                Some(sender) => sender,
                None => S::open(&found)?,
            };
            sender.send(&values).map_err(|e| e.to_string())?;
            Ok((sender, Instant::now(), SystemTime::now()))
        }) {
            Ok(job) => {
                self.sending = Some(job);
                self.sent.push_back(values);
                if self.sent.len() > REMEMBERED {
                    self.sent.pop_front();
                }
            }
            Err(error) => {
                self.failure = Some(crate::threads::problem(&error));
                self.retry = Some(now + RETRY);
            }
        }
    }

    pub(super) fn told(&mut self, serial: &str, gap: String, now: Instant) -> bool {
        let waited = |since| now.saturating_duration_since(since) >= PATIENCE;
        if gap.is_empty() {
            self.lacking = None;
        } else {
            self.lacking.get_or_insert(now);
        }
        let name = || Source::aquaero_usb(serial, "aquaero").name;
        let problem = if let Some(failure) = &self.failure {
            trf(
                "Cannot send software sensors to {0}. Check USB access and close other programs using the interface. {1}",
                &[&name(), failure],
            )
        } else if self.unconfirmed.is_some_and(waited) {
            // i18n: {0} is the name of an aquaero
            trf(
                "{0} does not show the values sent to its software sensors. Its outputs may follow the fallback.",
                &[&name()],
            )
        } else if self.lacking.is_some_and(waited) {
            gap
        } else {
            String::new()
        };
        let ages: Vec<_> = self
            .last
            .iter()
            .map(|last| {
                last.map(|(at, time)| {
                    if waited(at) {
                        Sent::At(time)
                    } else {
                        Sent::Now
                    }
                })
            })
            .collect();
        let aged = self.ages != ages;
        self.ages = ages;
        let told = self.problem != problem;
        self.problem = problem;
        told || aged
    }
}

impl Watch {
    pub(crate) fn can_feed(&self, serial: &str, shown: &Shown) -> Result<(), String> {
        let status = match shown.status(serial) {
            Some(status) => status,
            None if shown.monitor(serial).is_some() => return Err(self.read_only()),
            None => {
                return Err(tr(
                    "Wait for live readings from this aquaero and try again.",
                ));
            }
        };
        check_status(status).map(|_| ())
    }

    pub(crate) fn feed(&mut self, session: &mut Session) -> bool {
        let now = Instant::now();
        let mut changed = false;
        for (serial, reader) in &mut self.followed {
            let shown = lock(&reader.latest)
                .as_ref()
                .filter(|r| r.fresh() && r.readings.status.writable_model().is_ok())
                .map(|r| r.readings.software_sensors);
            reader.feeder.step(
                &reader.found,
                shown.as_ref(),
                session.aquaero_values(serial),
                self.settings.writing(serial) || reader.saver.busy(),
                now,
            );
            let before = reader.feeder.problem.clone();
            if reader
                .feeder
                .told(serial, session.aquaero_feed_gap(serial), now)
            {
                if !reader.feeder.problem.is_empty() && reader.feeder.problem != before {
                    session.note(&reader.feeder.problem);
                }
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn software_sent(&self, serial: &str) -> Vec<Option<Sent>> {
        self.followed
            .get(serial)
            .map(|reader| reader.feeder.ages.clone())
            .filter(|ages| ages.iter().any(Option::is_some))
            .unwrap_or_default()
    }

    pub(crate) fn feed_problem(&self, serial: &str) -> String {
        self.followed
            .get(serial)
            .map(|reader| reader.feeder.problem.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::tests::unit;
    use super::*;

    static LOG: Mutex<Vec<(String, &'static str, SoftwareValues)>> = Mutex::new(Vec::new());

    struct StandIn(String);

    impl Sender for StandIn {
        fn open(found: &Found) -> Result<Self, String> {
            if found.serial.ends_with("denied") {
                return Err("denied".into());
            }
            note(&found.serial, "open", SoftwareValues::default());
            Ok(Self(found.serial.clone()))
        }

        fn send(&mut self, values: &SoftwareValues) -> io::Result<()> {
            note(&self.0, "send", *values);
            if self.0.ends_with("gone") {
                return Err(io::ErrorKind::NotConnected.into());
            }
            Ok(())
        }
    }

    fn note(serial: &str, what: &'static str, values: SoftwareValues) {
        LOG.lock().unwrap().push((serial.into(), what, values));
    }

    fn log(serial: &str) -> Vec<(&'static str, SoftwareValues)> {
        let log = LOG.lock().unwrap();
        log.iter()
            .filter(|(s, ..)| s == serial)
            .map(|&(_, what, values)| (what, values))
            .collect()
    }

    fn values(first: i16) -> SoftwareValues {
        let mut values = SoftwareValues::default();
        values[5] = Some(first);
        values
    }

    struct Bench {
        feeder: Feeder<StandIn>,
        found: Found,
        gap: &'static str,
        now: Instant,
    }

    impl Bench {
        fn new(serial: &str) -> Self {
            Self {
                feeder: Feeder::default(),
                found: unit(serial, "1-1"),
                gap: "",
                now: Instant::now(),
            }
        }

        fn step(
            &mut self,
            shown: Option<SoftwareValues>,
            values: Option<SoftwareValues>,
            busy: bool,
        ) -> String {
            self.feeder
                .step(&self.found, shown.as_ref(), values.as_ref(), busy, self.now);
            while self
                .feeder
                .sending
                .as_ref()
                .is_some_and(|job| !job.is_finished())
            {
                std::thread::yield_now();
            }
            let before = self.feeder.problem.clone();
            let ages = self.feeder.ages.clone();
            let told = self
                .feeder
                .told(&self.found.serial, self.gap.into(), self.now);
            assert_eq!(
                told,
                before != self.feeder.problem || ages != self.feeder.ages
            );
            self.now += Duration::from_secs(1);
            self.feeder.problem.clone()
        }
    }

    #[test]
    fn values_go_out_every_second_over_one_connection_and_are_confirmed_by_the_status_report() {
        let mut bench = Bench::new("12345-confirmed");
        let mut shown = values(5000);
        shown[0] = Some(100);
        for n in 0..12 {
            assert_eq!(bench.step(Some(shown), Some(values(n)), false), "");
            shown[5] = Some(n);
        }
        let log = log("12345-confirmed");
        assert_eq!(log[0].0, "open");
        assert_eq!(log.len(), 13);
        for (n, entry) in log[1..].iter().enumerate() {
            assert_eq!(*entry, ("send", values(n as i16)));
        }
    }

    #[test]
    fn a_value_the_aquaero_never_shows_is_reported_and_still_sent() {
        let mut bench = Bench::new("12345-ignored");
        let fallback = values(5000);
        for _ in 0..6 {
            assert_eq!(bench.step(Some(fallback), Some(values(1639)), false), "");
        }
        let problem = bench.step(Some(fallback), Some(values(1639)), false);
        assert!(problem.contains("fallback"), "{problem}");
        assert_eq!(log("12345-ignored").len(), 8);
        assert_eq!(
            bench.step(Some(values(1639)), Some(values(1639)), false),
            ""
        );
    }

    #[test]
    fn nothing_is_sent_during_an_edit_without_live_readings_or_without_a_value() {
        let mut bench = Bench::new("12345-paused");
        let shown = Some(values(5000));
        bench.step(shown, Some(values(1)), true);
        bench.step(None, Some(values(1)), false);
        bench.step(shown, None, false);
        bench.step(shown, Some(SoftwareValues::default()), false);
        assert!(log("12345-paused").is_empty());
        bench.step(shown, Some(values(1)), false);
        assert_eq!(log("12345-paused").len(), 2);
    }

    #[test]
    fn a_source_without_a_value_is_reported_once_it_stays_away() {
        let mut bench = Bench::new("12345-lacking");
        let shown = Some(values(5000));
        bench.gap = "No value";
        for _ in 0..5 {
            assert_eq!(bench.step(shown, None, false), "");
        }
        assert_eq!(bench.step(shown, None, false), "No value");
        bench.gap = "";
        assert_eq!(bench.step(shown, None, false), "");
        bench.gap = "No value";
        assert_eq!(bench.step(shown, None, false), "");
    }

    #[test]
    fn the_time_of_the_last_value_stays_after_sending_stops() {
        let mut bench = Bench::new("12345-aged");
        let shown = Some(values(5000));
        bench.step(shown, Some(values(1)), false);
        assert!(bench.feeder.ages.iter().all(Option::is_none));
        bench.step(shown, None, false);
        assert_eq!(bench.feeder.ages[5], Some(Sent::Now));
        for _ in 0..5 {
            bench.step(shown, None, false);
        }
        assert!(matches!(bench.feeder.ages[5], Some(Sent::At(time)) if time > 0));
        assert!(bench.feeder.ages[0].is_none());
    }

    #[test]
    fn a_refused_connection_is_reported_and_tried_again_after_a_while() {
        for (serial, sends) in [("12345-denied", 0), ("12345-gone", 1)] {
            let mut bench = Bench::new(serial);
            let shown = Some(values(5000));
            assert_eq!(bench.step(shown, Some(values(1)), false), "");
            for _ in 0..5 {
                let problem = bench.step(shown, Some(values(1)), false);
                assert!(problem.contains("Cannot send"), "{problem}");
            }
            let sent = |serial| {
                log(serial)
                    .iter()
                    .filter(|(what, _)| *what == "send")
                    .count()
            };
            assert_eq!(sent(serial), sends);
            bench.step(shown, Some(values(1)), false);
            assert_eq!(sent(serial), 2 * sends);
            assert_eq!(bench.step(shown, None, false), "");
        }
    }
}
