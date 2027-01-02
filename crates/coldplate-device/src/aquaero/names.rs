use std::hash::{BuildHasher as _, RandomState};
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquaero::{
    NAME_BLOCKS, NAME_PAGES, NAMES_REPORT_ID, NamePages, NamePlace, Status, StoredName,
    StoredNames, names_request,
};

use super::{Aquaero, only_a_6};
use crate::hidraw;

/// The Windows software asks again after 2.1 s without an answer. Coldplate stops instead.
const ANSWER: Duration = Duration::from_secs(2);
const BETWEEN: Duration = Duration::from_millis(500);
/// The Windows software sends its next report this long after a name.
const AFTER_NAME: Duration = Duration::from_millis(300);

impl Aquaero {
    /// Reads every name an aquaero 6 keeps, or none.
    pub fn read_names(
        &mut self,
        status: Status,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<StoredNames, String> {
        only_a_6(status)?;
        self.hid.hold().map_err(|e| e.to_string())?;
        read(self, &check)
    }

    /// Sends names one by one and reads all names after each. `before` was read on this
    /// connection. A sent name that does not show yet is no error, because it is not known
    /// whether a real aquaero shows it before it is saved.
    pub fn write_names(
        &mut self,
        status: Status,
        before: &StoredNames,
        changes: &[(NamePlace, StoredName)],
        check: impl Fn() -> Result<(), String>,
    ) -> Result<StoredNames, String> {
        only_a_6(status)?;
        self.hid.hold().map_err(|e| e.to_string())?;
        write(self, before, changes, &check)
    }
}

trait NamePort {
    const PAUSE: bool = true;

    fn send(&mut self, report: &[u8], check: impl FnMut() -> io::Result<()>) -> io::Result<()>;
    fn page(&mut self, wait: Duration) -> io::Result<Option<Vec<u8>>>;
}

impl NamePort for Aquaero {
    fn send(&mut self, report: &[u8], check: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        self.hid.write_checked_output_report(report, check)
    }

    fn page(&mut self, wait: Duration) -> io::Result<Option<Vec<u8>>> {
        let until = Instant::now() + wait;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.hid.read_input_report(left)? {
                Some(report) if report.first() == Some(&NAMES_REPORT_ID) => {
                    return Ok(Some(report));
                }
                Some(report) if !report.is_empty() => {}
                _ => break,
            }
        }
        Ok(None)
    }
}

fn pause<P: NamePort>(time: Duration) {
    if P::PAUSE {
        thread::sleep(time);
    }
}

fn not_read(reason: impl std::fmt::Display) -> String {
    // i18n: {0} is the reason
    trf(
        "The names on the aquaero could not be read. {0}",
        &[&reason],
    )
}

fn checked<P: NamePort>(
    port: &mut P,
    report: &[u8],
    check: &impl Fn() -> Result<(), String>,
) -> io::Result<()> {
    port.send(report, || {
        check().map_err(|message| io::Error::other(hidraw::Unsent(message)))
    })
}

fn read<P: NamePort>(
    port: &mut P,
    check: &impl Fn() -> Result<(), String>,
) -> Result<StoredNames, String> {
    let mut pages = NamePages::default();
    for block in 0..NAME_BLOCKS {
        if block > 0 {
            pause::<P>(BETWEEN);
        }
        let number = RandomState::new().hash_one(block) as u16;
        checked(port, &names_request(block, number), check).map_err(not_read)?;
        for _ in 0..NAME_PAGES {
            let page = port
                .page(ANSWER)
                .map_err(not_read)?
                .ok_or_else(|| not_read(tr("It did not answer in time.")))?;
            pages.take(&page, number).map_err(not_read)?;
        }
    }
    let names = pages.names().map_err(not_read)?;
    check()?;
    Ok(names)
}

fn unconfirmed(reason: impl std::fmt::Display) -> String {
    // i18n: {0} is the reason
    trf(
        "A new name was sent to the aquaero but not saved, and it is not known whether the aquaero took it. Read the names again before you change anything else, because the next save keeps them as they are then. {0}",
        &[&reason],
    )
}

fn write<P: NamePort>(
    port: &mut P,
    before: &StoredNames,
    changes: &[(NamePlace, StoredName)],
    check: &impl Fn() -> Result<(), String>,
) -> Result<StoredNames, String> {
    let mut now = before.clone();
    for (turn, (place, name)) in changes.iter().enumerate() {
        checked(port, &place.report(name), check).map_err(|e| {
            if turn == 0 && hidraw::sent_nothing(&e) {
                e.to_string()
            } else {
                unconfirmed(e)
            }
        })?;
        pause::<P>(AFTER_NAME);
        now = read(port, check).map_err(unconfirmed)?;
        if !now.follows(before, &changes[..=turn]) {
            return Err(unconfirmed(tr(
                "Another name on the aquaero changed as well.",
            )));
        }
    }
    Ok(now)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::VecDeque;

    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    enum Fault {
        None,
        Silent,
        Late,
        Damaged,
        AnotherSlot,
        NotShown,
    }

    struct StandIn {
        names: StoredNames,
        answers: VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
        fault: Fault,
    }

    impl StandIn {
        fn new(fault: Fault) -> Self {
            Self {
                names: StoredNames::sample("Name"),
                answers: VecDeque::new(),
                sent: Vec::new(),
                fault,
            }
        }

        fn kinds(&self) -> Vec<u8> {
            self.sent.iter().map(|report| report[0]).collect()
        }
    }

    impl NamePort for StandIn {
        const PAUSE: bool = false;

        fn send(
            &mut self,
            report: &[u8],
            mut check: impl FnMut() -> io::Result<()>,
        ) -> io::Result<()> {
            check()?;
            self.sent.push(report.to_vec());
            if report[0] == 0x0A {
                if self.fault != Fault::NotShown {
                    self.names.take_report(report);
                }
                if self.fault == Fault::AnotherSlot {
                    let mut other = report.to_vec();
                    other[2] += 1;
                    self.names.take_report(&other);
                }
                return Ok(());
            }
            let block = usize::from(report[3] - 9) * 16 + usize::from(report[4] >> 4) - 4;
            let number = u16::from_be_bytes([report[1034], report[1035]]);
            let mut pages: Vec<_> = self.names.pages(block, number).collect();
            match self.fault {
                Fault::Silent => pages.clear(),
                Fault::Late if block == 1 => pages.truncate(2),
                Fault::Damaged if block == 2 => pages[3][500] ^= 1,
                _ => {}
            }
            self.answers.extend(pages);
            Ok(())
        }

        fn page(&mut self, _: Duration) -> io::Result<Option<Vec<u8>>> {
            Ok(self.answers.pop_front())
        }
    }

    const FINE: fn() -> Result<(), String> = || Ok(());

    fn change(key: &str, name: &str) -> (NamePlace, StoredName) {
        (
            NamePlace::from_key(key).unwrap(),
            StoredName::new(name).unwrap(),
        )
    }

    #[test]
    fn the_names_are_read_with_three_requests_and_nothing_else() {
        let mut port = StandIn::new(Fault::None);
        assert_eq!(read(&mut port, &FINE), Ok(port.names.clone()));
        assert_eq!(port.kinds(), [9, 9, 9]);
        let addresses: Vec<_> = port.sent.iter().map(|r| r[2..6].to_vec()).collect();
        assert_eq!(
            addresses,
            [[0, 9, 0x40, 0], [0, 9, 0x50, 0], [0, 9, 0x60, 0]]
        );
    }

    #[test]
    fn a_missing_or_damaged_answer_ends_the_read_and_nothing_more_is_sent() {
        for (fault, requests) in [(Fault::Silent, 1), (Fault::Late, 2), (Fault::Damaged, 3)] {
            let mut port = StandIn::new(fault);
            assert!(read(&mut port, &FINE).is_err());
            assert_eq!(port.kinds(), vec![9; requests]);
        }
    }

    #[test]
    fn a_name_is_sent_once_and_the_old_bytes_bring_it_back() {
        let mut port = StandIn::new(Fault::None);
        let first = port.names.clone();
        let (place, name) = change("fan3", "Radiator €");
        let old = first.name(place);
        let after = write(&mut port, &first, &[(place, name)], &FINE).unwrap();
        assert_eq!(port.kinds(), [0x0A, 9, 9, 9]);
        assert_eq!(after.name(place).text(), "Radiator €");
        let back = write(&mut port, &after, &[(place, old)], &FINE).unwrap();
        assert_eq!(back, first);
    }

    #[test]
    fn a_name_that_does_not_show_yet_is_no_error() {
        let mut port = StandIn::new(Fault::NotShown);
        let first = port.names.clone();
        let changes = [change("fan3", "Radiator"), change("soft1", "GPU")];
        assert_eq!(write(&mut port, &first, &changes, &FINE), Ok(first.clone()));
        assert_eq!(port.kinds(), [0x0A, 9, 9, 9, 0x0A, 9, 9, 9]);
    }

    #[test]
    fn another_changed_name_stops_the_rest() {
        let mut port = StandIn::new(Fault::AnotherSlot);
        let first = port.names.clone();
        let changes = [change("fan3", "Radiator"), change("soft1", "GPU")];
        let error = write(&mut port, &first, &changes, &FINE).unwrap_err();
        assert!(error.contains("Another name"), "{error}");
        assert_eq!(port.kinds(), [0x0A, 9, 9, 9]);
    }

    #[test]
    fn a_closed_window_stops_before_the_next_report() {
        let calls = Cell::new(0);
        let check = |last: usize| {
            calls.set(0);
            let calls = &calls;
            move || {
                calls.set(calls.get() + 1);
                if calls.get() > last {
                    Err("closed".to_owned())
                } else {
                    Ok(())
                }
            }
        };
        let changes = [change("fan3", "Radiator")];
        let mut port = StandIn::new(Fault::None);
        let first = port.names.clone();
        assert_eq!(
            write(&mut port, &first, &changes, &check(0)),
            Err("closed".to_owned())
        );
        assert!(port.sent.is_empty());
        let error = write(&mut port, &first, &changes, &check(1)).unwrap_err();
        assert!(error.contains("not saved"), "{error}");
        assert_eq!(port.kinds(), [0x0A]);
    }
}
