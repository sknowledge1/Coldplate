use std::collections::hash_map::RandomState;
use std::fs::{File, OpenOptions};
use std::hash::BuildHasher;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use coldplate_i18n::trf;

use super::CONTROL_SPACING;
use super::reservation::lock;

const LINE: libc::off_t = 2;
const GATE_STEP: libc::off_t = 1 << 40;
const DONE: libc::off_t = 5 * GATE_STEP;
const DONE_SPAN: u128 = 1 << 39;
const GATES: usize = 4;
const COARSE: Duration = Duration::from_millis(10);
const POLL: Duration = Duration::from_millis(2);
const KERNEL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Unsent(pub String);

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsent {}

pub fn sent_nothing(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Unsent>())
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) wait: Duration,
    pub(super) stuck: Duration,
    pub(super) pause: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        let stuck = KERNEL_TIMEOUT + Duration::from_secs(1);
        Self {
            wait: Duration::from_secs(7),
            stuck,
            pause: stuck - KERNEL_TIMEOUT,
        }
    }
}

#[derive(Default)]
pub(super) struct Clock {
    shared: Shared,
    state: State,
}

#[derive(Default)]
enum Shared {
    #[default]
    Untried,
    On(File),
    Off,
}

#[derive(Default)]
struct State {
    mine: Option<SystemTime>,
    stamped: bool,
    done: Option<libc::off_t>,
    gate: Option<(libc::off_t, Instant)>,
    stuck: Vec<Holder>,
    watched: [Option<(Holder, Instant)>; GATES],
    #[cfg(test)]
    naps: usize,
    #[cfg(test)]
    slept: Duration,
    #[cfg(test)]
    refused: Option<i32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Holder {
    gate: libc::off_t,
    id: libc::off_t,
}

enum Scan {
    Take(libc::off_t),
    Busy,
    Blocked,
}

impl Clock {
    pub(super) fn open(&mut self, device: RawFd, path: &Path) {
        let _ = self.shared.file(device, path);
    }

    pub(super) fn begin(&mut self, device: RawFd, path: &Path, limits: Limits) -> io::Result<()> {
        let Self { shared, state } = self;
        let Some(file) = shared.file(device, path) else {
            return Ok(());
        };
        let stamped = state
            .begin(file, path, limits)
            .and_then(|()| match state.stamp(file) {
                Ok(()) => {
                    state.stamped = true;
                    Ok(None)
                }
                Err(error) if !state.stamped && denied(&error) => Ok(Some(error)),
                Err(error) => Err(unshared(path, &error)),
            });
        match stamped {
            Ok(None) => Ok(()),
            Ok(Some(error)) => {
                state.gate = None;
                alone(path, &error);
                *shared = Shared::Off;
                Ok(())
            }
            Err(error) => {
                state.gate = None;
                let _ = lock(file, libc::F_OFD_SETLK, libc::F_UNLCK, LINE, 0);
                Err(error)
            }
        }
    }

    pub(super) fn again_if_paused(
        &mut self,
        device: RawFd,
        path: &Path,
        limits: Limits,
    ) -> io::Result<()> {
        let Self { shared, state } = self;
        let (Shared::On(file), Some((gate, taken))) = (&*shared, state.gate) else {
            return Ok(());
        };
        if taken.elapsed() < limits.pause {
            return Ok(());
        }
        state.gate = None;
        release(file, gate);
        self.begin(device, path, limits)
    }

    pub(super) fn end(&mut self) {
        let Self { shared, state } = self;
        let (Shared::On(file), Some((gate, _))) = (&*shared, state.gate.take()) else {
            return;
        };
        state.mine = state.stamp(file).and_then(|()| stamp_of(file)).ok();
        let done = state.mine.map(done_at);
        if let Some(done) = done.filter(|&done| state.done != Some(done)) {
            let _ = take(file, done, 1);
        }
        if let Some(old) = state.done.filter(|&old| done != Some(old)) {
            let _ = lock(file, libc::F_OFD_SETLK, libc::F_UNLCK, old, 1);
        }
        state.done = done;
        release(file, gate);
    }
}

impl Shared {
    fn file(&mut self, device: RawFd, path: &Path) -> Option<&File> {
        if matches!(self, Self::Untried) {
            *self = match OpenOptions::new()
                .write(true)
                .open(format!("/proc/self/fd/{device}"))
            {
                Ok(file) => Self::On(file),
                Err(error) => {
                    alone(path, &error);
                    Self::Off
                }
            };
        }
        match self {
            Self::On(file) => Some(file),
            Self::Untried | Self::Off => None,
        }
    }
}

impl State {
    fn begin(&mut self, file: &File, path: &Path, limits: Limits) -> io::Result<()> {
        let unshared = |error: io::Error| unshared(path, &error);
        let until = Instant::now() + limits.wait;
        let mut seen: Option<(SystemTime, Duration, Instant)> = None;
        let mut waiting = false;
        let (gate, taken) = loop {
            let gate = match self.scan(file, limits.stuck).map_err(unshared)? {
                Scan::Take(gate) => gate,
                Scan::Blocked => {
                    leave_line(file, waiting);
                    return Err(all_stuck(path));
                }
                Scan::Busy => {
                    if Instant::now() >= until {
                        leave_line(file, waiting);
                        return Err(kept_busy(path, limits.wait));
                    }
                    waiting = waiting || join_line(file).map_err(unshared)?;
                    self.nap(POLL);
                    continue;
                }
            };
            let taken = Instant::now();
            let stamp = stamp_of(file).map_err(unshared)?;
            let spacing = if Some(stamp) != self.mine {
                CONTROL_SPACING + COARSE
            } else if others_waiting(file).map_err(unshared)? {
                CONTROL_SPACING + 2 * COARSE
            } else {
                break (gate, taken);
            };
            let ready = match seen {
                Some((last, was, ready)) if last == stamp && was == spacing => ready,
                _ => {
                    let open = Some(stamp) != self.mine
                        && unfinished(stamp, limits.stuck)
                        && !finished(file, stamp).map_err(unshared)?;
                    let ready = taken
                        + if open {
                            spacing
                        } else {
                            remaining(stamp, spacing)
                        };
                    seen = Some((stamp, spacing, ready));
                    ready
                }
            };
            let now = Instant::now();
            if now >= ready {
                break (gate, taken);
            }
            release(file, gate);
            if ready > until {
                leave_line(file, waiting);
                return Err(kept_busy(path, limits.wait));
            }
            waiting = waiting || join_line(file).map_err(unshared)?;
            self.nap(ready - now);
        };
        leave_line(file, waiting);
        self.gate = Some((gate, taken));
        Ok(())
    }

    fn stamp(&self, file: &File) -> io::Result<()> {
        #[cfg(test)]
        if let Some(code) = self.refused {
            return Err(io::Error::from_raw_os_error(code));
        }
        touch(file)
    }

    fn scan(&mut self, file: &File, stuck_after: Duration) -> io::Result<Scan> {
        let mut free = None;
        let mut busy = false;
        for (index, gate) in gates().enumerate() {
            let holder = holder_of(file, gate)?;
            self.stuck
                .retain(|stuck| stuck.gate != gate || Some(*stuck) == holder);
            let Some(holder) = holder else {
                self.watched[index] = None;
                free = free.or(Some(gate));
                continue;
            };
            if self.stuck.contains(&holder) {
                continue;
            }
            match self.watched[index] {
                Some((watched, since)) if watched == holder => {
                    if since.elapsed() >= stuck_after {
                        self.stuck.push(holder);
                    } else {
                        busy = true;
                    }
                }
                _ => {
                    self.watched[index] = Some((holder, Instant::now()));
                    busy = true;
                }
            }
        }
        let Some(gate) = free.filter(|_| !busy) else {
            return Ok(if busy { Scan::Busy } else { Scan::Blocked });
        };
        if !take(file, gate, identity())? {
            return Ok(Scan::Busy);
        }
        for other in gates().filter(|&other| other != gate) {
            if holder_of(file, other)?.is_some_and(|holder| !self.stuck.contains(&holder)) {
                release(file, gate);
                return Ok(Scan::Busy);
            }
        }
        Ok(Scan::Take(gate))
    }

    fn nap(&mut self, time: Duration) {
        #[cfg(test)]
        {
            self.naps += 1;
            self.slept += time;
        }
        thread::sleep(time);
    }
}

fn gates() -> impl Iterator<Item = libc::off_t> {
    (1..=GATES as libc::off_t).map(|number| number * GATE_STEP)
}

fn identity() -> libc::off_t {
    let random = RandomState::new().hash_one(0_u8) % u64::from(u32::MAX);
    libc::off_t::try_from(random).unwrap_or(0) + 1
}

fn take(file: &File, start: libc::off_t, len: libc::off_t) -> io::Result<bool> {
    match lock(file, libc::F_OFD_SETLK, libc::F_WRLCK, start, len) {
        Ok(_) => Ok(true),
        Err(error) if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)) => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn holder_of(file: &File, gate: libc::off_t) -> io::Result<Option<Holder>> {
    let found = lock(file, libc::F_OFD_GETLK, libc::F_WRLCK, gate, 1)?;
    Ok(
        (found.l_type != libc::F_UNLCK as libc::c_short).then_some(Holder {
            gate,
            id: found.l_len,
        }),
    )
}

fn release(file: &File, gate: libc::off_t) {
    let _ = lock(file, libc::F_OFD_SETLK, libc::F_UNLCK, gate, GATE_STEP - 1);
}

fn others_waiting(file: &File) -> io::Result<bool> {
    let found = lock(
        file,
        libc::F_OFD_GETLK,
        libc::F_WRLCK,
        LINE,
        GATE_STEP - LINE,
    )?;
    Ok(found.l_type != libc::F_UNLCK as libc::c_short)
}

fn join_line(file: &File) -> io::Result<bool> {
    take(file, LINE + identity(), 1)
}

fn leave_line(file: &File, waiting: bool) {
    if waiting {
        let _ = lock(
            file,
            libc::F_OFD_SETLK,
            libc::F_UNLCK,
            LINE,
            GATE_STEP - LINE,
        );
    }
}

fn done_at(stamp: SystemTime) -> libc::off_t {
    let nanos = stamp
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    DONE + libc::off_t::try_from(nanos % DONE_SPAN).unwrap_or(0)
}

fn finished(file: &File, stamp: SystemTime) -> io::Result<bool> {
    let found = lock(file, libc::F_OFD_GETLK, libc::F_WRLCK, done_at(stamp), 1)?;
    Ok(found.l_type != libc::F_UNLCK as libc::c_short)
}

fn unfinished(stamp: SystemTime, longest: Duration) -> bool {
    SystemTime::now()
        .duration_since(stamp)
        .map_or(true, |age| age < longest + CONTROL_SPACING + COARSE)
}

fn stamp_of(file: &File) -> io::Result<SystemTime> {
    file.metadata()?.modified()
}

fn remaining(stamp: SystemTime, spacing: Duration) -> Duration {
    (stamp + spacing)
        .duration_since(SystemTime::now())
        .map_or(Duration::ZERO, |left| left.min(spacing))
}

fn touch(file: &File) -> io::Result<()> {
    // SAFETY: a null `times` pointer asks the kernel to set both timestamps
    // of the open file to the current time; nothing is read from user memory.
    if unsafe { libc::futimens(file.as_raw_fd(), std::ptr::null()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn denied(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EPERM | libc::EACCES | libc::EROFS)
    )
}

fn alone(path: &Path, error: &io::Error) {
    #[expect(
        clippy::print_stderr,
        reason = "once per handle: this program alone no longer keeps the spacing with others"
    )]
    {
        eprintln!(
            "{}",
            // i18n: a warning on standard error; {0} is a device file such as /dev/hidraw3, {1} the reason
            trf(
                "{0}: cannot keep 200 ms between Coldplate programs, so this program keeps its own 200 ms only: {1}",
                &[&path.display(), error],
            )
        );
    }
}

fn unshared(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        Unsent(
            // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason; nothing was sent to the device
            trf(
                "cannot keep 200 ms between Coldplate programs on {0}, so nothing was sent: {1}",
                &[&path.display(), error],
            ),
        ),
    )
}

fn all_stuck(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        Unsent(
            // i18n: {0} is a device file such as /dev/hidraw3; a stopped or hung Coldplate program holds every turn
            trf(
                "a stopped Coldplate program holds every turn on {0}, so nothing was sent",
                &[&path.display()],
            ),
        ),
    )
}

fn kept_busy(path: &Path, limit: Duration) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        Unsent(
            // i18n: {0} is a device file such as /dev/hidraw3, {1} a number of seconds
            trf(
                "another Coldplate program kept {0} busy for {1} s, so nothing was sent",
                &[&path.display(), &limit.as_secs()],
            ),
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::super::Hidraw;
    use super::super::tests::StandIn;
    use super::*;

    const FIRST: libc::off_t = GATE_STEP;
    const SECOND: libc::off_t = 2 * GATE_STEP;

    fn stand_in(name: &str) -> StandIn {
        let path = StandIn::new(&format!("clock-{name}"));
        other_program(&path)
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        path
    }

    fn other_program(path: &Path) -> File {
        OpenOptions::new().write(true).open(path).unwrap()
    }

    fn open(path: &Path) -> Hidraw {
        Hidraw::open_read_only(path).unwrap()
    }

    fn with_limits(path: &Path, stuck: Duration, wait: Duration) -> Hidraw {
        let mut device = open(path);
        device.pacing.limits = Limits {
            wait,
            stuck,
            pause: stuck,
        };
        device
    }

    fn read(device: &Hidraw) -> Instant {
        let _ = device.get_feature_report(3, 8);
        Instant::now()
    }

    fn started(device: &Hidraw) -> Instant {
        sent(device).unwrap()
    }

    fn sent(device: &Hidraw) -> io::Result<Instant> {
        let mut started = None;
        let result = device.set_feature_report_once(&[3, 0], || {
            started = Some(Instant::now());
            Ok(())
        });
        started.ok_or_else(|| result.unwrap_err())
    }

    fn output(device: &mut Hidraw) -> Instant {
        device.write_output_report(&[2, 0]).unwrap();
        Instant::now()
    }

    fn hold_for(path: &Path, gate: libc::off_t, time: Duration, stamp_at_end: bool) -> Instant {
        let file = other_program(path);
        assert!(take(&file, gate, identity()).unwrap());
        touch(&file).unwrap();
        thread::sleep(time);
        if stamp_at_end {
            touch(&file).unwrap();
        }
        let ended = Instant::now();
        drop(file);
        ended
    }

    fn naps(device: &Hidraw) -> usize {
        device.pacing.state.lock().unwrap().1.state.naps
    }

    fn slept(device: &Hidraw) -> Duration {
        device.pacing.state.lock().unwrap().1.state.slept
    }

    #[test]
    fn requests_from_two_handles_start_the_spacing_apart_in_every_order() {
        let path = stand_in("two-handles");
        let mut first = Hidraw::open_read_write(&*path).unwrap();
        let second = open(&path);
        let starts = [
            read(&second),
            started(&first),
            read(&second),
            started(&first),
            started(&second),
            output(&mut first),
            read(&second),
        ];
        for pair in starts.windows(2) {
            assert!(
                pair[1] - pair[0] >= CONTROL_SPACING,
                "{:?}",
                pair[1] - pair[0]
            );
        }
    }

    #[test]
    fn a_handle_opened_just_after_another_request_waits() {
        let path = stand_in("new-handle");
        let sent = started(&open(&path));
        let next = read(&open(&path));
        assert!(next - sent >= CONTROL_SPACING, "{:?}", next - sent);
    }

    #[test]
    fn a_crashed_holder_spaces_the_next_request_but_does_not_block_it() {
        let path = stand_in("crashed");
        let ended = hold_for(&path, FIRST, Duration::ZERO, true);
        let next = started(&open(&path));
        assert!(next - ended >= CONTROL_SPACING, "{:?}", next - ended);
        assert!(next - ended < Duration::from_secs(1), "{:?}", next - ended);
    }

    #[test]
    fn a_holder_killed_during_a_request_spaces_a_later_arrival_from_its_end() {
        for time in [150, 400] {
            let path = stand_in(&format!("killed-before-{time}"));
            let ended = hold_for(&path, FIRST, Duration::from_millis(time), false);
            let next = started(&open(&path));
            assert!(
                next - ended >= CONTROL_SPACING,
                "{time} ms: {:?}",
                next - ended
            );
        }
    }

    #[test]
    fn a_holder_killed_late_in_its_longest_request_spaces_the_next_from_its_end() {
        for (age, watched) in [(5_300, false), (5_800, false), (5_400, true)] {
            let path = stand_in(&format!("killed-late-{age}"));
            let device = open(&path);
            let hold = || {
                let file = other_program(&path);
                assert!(take(&file, FIRST, identity()).unwrap());
                file.set_modified(SystemTime::now() - Duration::from_millis(age))
                    .unwrap();
                thread::sleep(Duration::from_millis(100));
                let ended = Instant::now();
                drop(file);
                ended
            };
            let (ended, next) = if watched {
                thread::scope(|scope| {
                    let killed = scope.spawn(hold);
                    thread::sleep(Duration::from_millis(50));
                    let next = started(&device);
                    (killed.join().unwrap(), next)
                })
            } else {
                let ended = hold();
                (ended, started(&device))
            };
            assert!(
                next.checked_duration_since(ended)
                    .is_some_and(|gap| gap >= CONTROL_SPACING),
                "{age} ms: {:?}",
                next.checked_duration_since(ended)
            );
        }
    }

    #[test]
    fn a_live_senders_finished_request_costs_the_next_sender_no_extra_wait() {
        let path = stand_in("healthy");
        let first = open(&path);
        let second = open(&path);
        started(&first);
        thread::sleep(Duration::from_millis(150));
        started(&second);
        assert!(slept(&second) < CONTROL_SPACING / 2, "{:?}", slept(&second));
    }

    #[test]
    fn a_holder_killed_during_a_request_spaces_the_next_from_its_end() {
        let path = stand_in("killed");
        let device = open(&path);
        let (ended, next) = thread::scope(|scope| {
            let killed = scope.spawn(|| hold_for(&path, FIRST, Duration::from_millis(150), false));
            thread::sleep(Duration::from_millis(50));
            let next = started(&device);
            (killed.join().unwrap(), next)
        });
        assert!(
            next - ended >= CONTROL_SPACING,
            "{:?}",
            next.checked_duration_since(ended)
        );
    }

    #[test]
    fn a_request_on_another_gate_is_waited_for() {
        let path = stand_in("other-gate");
        let device = open(&path);
        let (ended, next) = thread::scope(|scope| {
            let other = scope.spawn(|| hold_for(&path, SECOND, Duration::from_millis(400), true));
            thread::sleep(Duration::from_millis(100));
            let next = started(&device);
            (other.join().unwrap(), next)
        });
        assert!(
            next - ended >= CONTROL_SPACING,
            "{:?}",
            next.checked_duration_since(ended)
        );
    }

    #[test]
    fn the_clock_is_stamped_before_a_request_goes_out() {
        let path = stand_in("stamped-first");
        let device = open(&path);
        let mut stamp = None;
        let _ = device.set_feature_report_once(&[3, 0], || {
            stamp = Some(fs::metadata(&*path)?.modified()?);
            Ok(())
        });
        assert!(stamp.unwrap() > SystemTime::UNIX_EPOCH + Duration::from_secs(86_400));
    }

    #[test]
    fn the_spacing_counts_from_the_end_of_a_slow_request() {
        let path = stand_in("slow");
        let slow = open(&path);
        let next = open(&path);
        let (finished, started_next) = thread::scope(|scope| {
            let finished = scope.spawn(|| {
                let mut finished = None;
                let _ = slow.set_feature_report_once(&[3, 0], || {
                    thread::sleep(Duration::from_millis(300));
                    finished = Some(Instant::now());
                    Ok(())
                });
                finished.unwrap()
            });
            thread::sleep(Duration::from_millis(50));
            let started_next = started(&next);
            (finished.join().unwrap(), started_next)
        });
        assert!(
            started_next - finished >= CONTROL_SPACING,
            "{:?}",
            started_next.checked_duration_since(finished)
        );
    }

    #[test]
    fn a_request_soon_after_a_slow_one_is_spaced_from_its_end() {
        let path = stand_in("after-slow");
        let slow = open(&path);
        let mut ended = None;
        let _ = slow.set_feature_report_once(&[3, 0], || {
            thread::sleep(Duration::from_millis(300));
            ended = Some(Instant::now());
            Ok(())
        });
        let ended = ended.unwrap();
        thread::sleep(Duration::from_millis(50));
        let next = started(&open(&path));
        assert!(next - ended >= CONTROL_SPACING, "{:?}", next - ended);
    }

    #[test]
    fn a_stamp_in_the_future_delays_a_request_by_the_spacing_at_most() {
        for marked in [false, true] {
            let path = stand_in(&format!("future-{marked}"));
            let future = SystemTime::now() + Duration::from_secs(3600);
            let writer = other_program(&path);
            writer.set_modified(future).unwrap();
            if marked {
                assert!(take(&writer, done_at(stamp_of(&writer).unwrap()), 1).unwrap());
            }
            let device = with_limits(&path, Duration::from_secs(6), Duration::from_secs(5));
            let asked = Instant::now();
            let sent = started(&device);
            assert!(
                sent - asked < Duration::from_secs(2),
                "{marked}: {:?}",
                sent - asked
            );
        }
    }

    #[test]
    fn a_waiting_handle_leaves_the_gates_free_while_it_sleeps() {
        let path = stand_in("sleeping");
        let other = other_program(&path);
        touch(&other).unwrap();
        let device = open(&path);
        let free = thread::scope(|scope| {
            let sent = scope.spawn(|| started(&device));
            thread::sleep(Duration::from_millis(100));
            let free = gates().all(|gate| holder_of(&other, gate).unwrap().is_none());
            sent.join().unwrap();
            free
        });
        assert!(free);
    }

    #[test]
    fn a_holder_that_never_lets_go_delays_one_request_and_no_later_one() {
        let path = stand_in("stuck");
        let stuck = other_program(&path);
        assert!(take(&stuck, FIRST, identity()).unwrap());
        let device = with_limits(&path, Duration::from_secs(1), Duration::from_secs(3));
        let asked = Instant::now();
        let first = started(&device);
        let waited = first - asked;
        let naps_before = naps(&device);
        started(&device);
        assert!(waited >= Duration::from_secs(1), "{waited:?}");
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        assert_eq!(naps(&device), naps_before);
    }

    #[test]
    fn a_request_fails_at_once_when_every_held_gate_is_stuck() {
        let path = stand_in("all-stuck");
        let holders: Vec<File> = gates()
            .map(|gate| {
                let file = other_program(&path);
                assert!(take(&file, gate, identity()).unwrap());
                file
            })
            .collect();
        let device = with_limits(&path, Duration::from_millis(300), Duration::from_secs(5));
        let asked = Instant::now();
        let first = sent(&device).unwrap_err();
        let waited = asked.elapsed();
        let naps_before = naps(&device);
        let second = sent(&device).unwrap_err();
        drop(holders);
        assert_eq!(first.kind(), io::ErrorKind::TimedOut);
        assert_eq!(second.kind(), io::ErrorKind::TimedOut);
        assert!(sent_nothing(&first) && sent_nothing(&second));
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        assert_eq!(naps(&device), naps_before);
    }

    #[test]
    fn the_wait_limit_passes_one_stuck_holder_and_no_more() {
        let limits = Limits::default();
        let turn = CONTROL_SPACING + 2 * COARSE;
        assert!(limits.stuck + 2 * turn <= limits.wait);
        assert!(limits.wait <= limits.stuck + Duration::from_secs(1));
        assert_eq!(limits.pause + KERNEL_TIMEOUT, limits.stuck);
    }

    #[test]
    fn two_stuck_holders_cost_one_wait_together() {
        let path = stand_in("two-stuck");
        let stuck = [other_program(&path), other_program(&path)];
        assert!(take(&stuck[0], FIRST, identity()).unwrap());
        assert!(take(&stuck[1], SECOND, identity()).unwrap());
        let device = with_limits(&path, Duration::from_millis(600), Duration::from_secs(1));
        assert!(sent(&device).is_ok());
    }

    #[test]
    fn a_new_holder_on_a_gate_marked_stuck_is_waited_for() {
        let path = stand_in("new-holder");
        let stuck = other_program(&path);
        assert!(take(&stuck, FIRST, identity()).unwrap());
        let device = with_limits(&path, Duration::from_millis(1500), Duration::from_secs(3));
        started(&device);
        drop(stuck);
        let holding = Arc::new(AtomicBool::new(false));
        let mut during = None;
        thread::scope(|scope| {
            scope.spawn(|| {
                let file = other_program(&path);
                assert!(take(&file, FIRST, identity()).unwrap());
                holding.store(true, Ordering::SeqCst);
                touch(&file).unwrap();
                thread::sleep(Duration::from_millis(800));
                touch(&file).unwrap();
                holding.store(false, Ordering::SeqCst);
            });
            while !holding.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(1));
            }
            let _ = device.set_feature_report_once(&[3, 0], || {
                during = Some(holding.load(Ordering::SeqCst));
                Ok(())
            });
        });
        assert_eq!(during, Some(false));
    }

    #[test]
    fn a_slow_request_from_another_program_is_waited_for() {
        let path = stand_in("slow-other");
        let holding = Arc::new(AtomicBool::new(false));
        let mut during = None;
        thread::scope(|scope| {
            scope.spawn(|| {
                let file = other_program(&path);
                assert!(take(&file, FIRST, identity()).unwrap());
                holding.store(true, Ordering::SeqCst);
                touch(&file).unwrap();
                thread::sleep(Duration::from_millis(600));
                touch(&file).unwrap();
                holding.store(false, Ordering::SeqCst);
            });
            while !holding.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(1));
            }
            let device = with_limits(&path, Duration::from_secs(1), Duration::from_secs(3));
            let _ = device.set_feature_report_once(&[3, 0], || {
                during = Some(holding.load(Ordering::SeqCst));
                Ok(())
            });
        });
        assert_eq!(during, Some(false));
    }

    #[test]
    fn a_request_that_finds_no_gate_within_the_limit_fails_unsent() {
        let path = stand_in("no-gate");
        let holders: Vec<File> = gates()
            .map(|gate| {
                let file = other_program(&path);
                assert!(take(&file, gate, identity()).unwrap());
                file
            })
            .collect();
        let device = with_limits(&path, Duration::from_secs(60), Duration::from_millis(300));
        let asked = Instant::now();
        let refused = sent(&device).unwrap_err();
        let waited = asked.elapsed();
        drop(holders);
        assert_eq!(refused.kind(), io::ErrorKind::TimedOut);
        assert!(sent_nothing(&refused));
        assert!(waited < Duration::from_secs(5), "{waited:?}");
    }

    #[test]
    fn a_request_whose_wait_would_pass_the_limit_fails_unsent_at_once() {
        let path = stand_in("past-limit");
        touch(&other_program(&path)).unwrap();
        let device = with_limits(&path, Duration::from_secs(60), Duration::from_millis(50));
        let asked = Instant::now();
        let refused = sent(&device).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::TimedOut);
        assert!(sent_nothing(&refused));
        assert!(
            asked.elapsed() < Duration::from_secs(1),
            "{:?}",
            asked.elapsed()
        );
        assert_eq!(naps(&device), 0);
    }

    #[test]
    fn a_handle_lets_a_waiting_one_go_first_after_its_own_request() {
        let path = stand_in("yield");
        let device = open(&path);
        started(&device);
        let stamp = fs::metadata(&*path).unwrap().modified().unwrap();
        let waiter = other_program(&path);
        assert!(join_line(&waiter).unwrap());
        started(&device);
        let after = SystemTime::now().duration_since(stamp).unwrap();
        assert!(
            after >= CONTROL_SPACING + 2 * COARSE - Duration::from_millis(2),
            "{after:?}"
        );
    }

    #[test]
    fn a_steady_sender_lets_a_waiting_handle_in() {
        let path = stand_in("steady-sender");
        let steady = open(&path);
        let waiting = open(&path);
        let (served, asked) = thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..15 {
                    started(&steady);
                }
            });
            thread::sleep(3 * CONTROL_SPACING);
            let asked = Instant::now();
            (started(&waiting), asked)
        });
        assert!(
            served - asked < Duration::from_millis(1200),
            "{:?}",
            served - asked
        );
    }

    #[test]
    fn a_handles_own_steady_requests_wait_for_nothing_else() {
        let path = stand_in("steady");
        let device = open(&path);
        for _ in 0..4 {
            read(&device);
        }
        assert_eq!(naps(&device), 0);
    }

    #[test]
    fn a_paused_holder_takes_its_turn_again_before_sending() {
        let path = stand_in("paused");
        let paused = with_limits(&path, Duration::from_millis(400), Duration::from_secs(3));
        let other = with_limits(&path, Duration::from_millis(400), Duration::from_secs(3));
        let (other_ended, paused_sent) = thread::scope(|scope| {
            let late = scope.spawn(|| {
                let _ = paused.set_feature_report_once(&[3, 0], || {
                    thread::sleep(Duration::from_millis(700));
                    Ok(())
                });
                Instant::now()
            });
            thread::sleep(Duration::from_millis(50));
            let mut ended = None;
            let _ = other.set_feature_report_once(&[3, 0], || {
                thread::sleep(Duration::from_millis(300));
                ended = Some(Instant::now());
                Ok(())
            });
            (ended.unwrap(), late.join().unwrap())
        });
        assert!(
            paused_sent - other_ended >= CONTROL_SPACING,
            "{:?}",
            paused_sent.checked_duration_since(other_ended)
        );
    }

    #[test]
    fn a_holder_that_paused_past_its_check_takes_its_turn_again() {
        let path = stand_in("paused-briefly");
        let mut device = open(&path);
        device.pacing.limits = Limits {
            wait: Duration::from_secs(3),
            stuck: Duration::from_secs(1),
            pause: Duration::from_millis(300),
        };
        let mut woke = None;
        let _ = device.set_feature_report_once(&[3, 0], || {
            thread::sleep(Duration::from_millis(500));
            woke = Some(Instant::now());
            Ok(())
        });
        let sent = Instant::now();
        let woke = woke.unwrap();
        assert!(sent - woke >= CONTROL_SPACING, "{:?}", sent - woke);
    }

    #[test]
    fn a_handle_that_may_write_keeps_the_shared_clock_when_access_goes_later() {
        let path = stand_in("opened-early");
        let device = Hidraw::open_read_write(&*path).unwrap();
        fs::set_permissions(&*path, fs::Permissions::from_mode(0o444)).unwrap();
        started(&device);
        let state = device.pacing.state.lock().unwrap();
        assert!(matches!(state.1.shared, Shared::On(_)));
    }

    #[test]
    fn a_handle_that_cannot_reopen_the_device_file_keeps_its_own_spacing() {
        let path = stand_in("unwritable");
        fs::set_permissions(&*path, fs::Permissions::from_mode(0o444)).unwrap();
        let device = open(&path);
        let first = started(&device);
        let second = started(&device);
        assert!(second - first >= CONTROL_SPACING, "{:?}", second - first);
    }

    #[test]
    fn a_handle_whose_first_stamp_is_refused_keeps_its_own_spacing() {
        for code in [libc::EPERM, libc::EACCES, libc::EROFS] {
            let path = stand_in(&format!("first-stamp-{code}"));
            let device = open(&path);
            device.pacing.state.lock().unwrap().1.state.refused = Some(code);
            let first = started(&device);
            let second = started(&device);
            assert!(second - first >= CONTROL_SPACING, "{:?}", second - first);
            let other = other_program(&path);
            for gate in gates() {
                assert!(holder_of(&other, gate).unwrap().is_none());
            }
            let state = device.pacing.state.lock().unwrap();
            assert!(matches!(state.1.shared, Shared::Off));
        }
    }

    #[test]
    fn a_refused_stamp_after_an_earlier_one_fails_that_request_unsent() {
        let path = stand_in("later-stamp");
        let device = open(&path);
        started(&device);
        device.pacing.state.lock().unwrap().1.state.refused = Some(libc::EPERM);
        let refused = sent(&device).unwrap_err();
        assert!(sent_nothing(&refused));
        let other = other_program(&path);
        for gate in gates() {
            assert!(holder_of(&other, gate).unwrap().is_none());
        }
        let state = device.pacing.state.lock().unwrap();
        assert!(matches!(state.1.shared, Shared::On(_)));
    }

    #[test]
    fn a_failing_clock_fails_that_request_unsent_and_stays_shared() {
        let path = stand_in("failing");
        let device = open(&path);
        let asked = Instant::now();
        {
            let mut state = device.pacing.state.lock().unwrap();
            state.1.shared = Shared::On(File::open(&*path).unwrap());
        }
        let refused = sent(&device).unwrap_err();
        assert_ne!(refused.kind(), io::ErrorKind::TimedOut);
        assert!(sent_nothing(&refused));
        assert!(
            asked.elapsed() < Duration::from_secs(1),
            "{:?}",
            asked.elapsed()
        );
        assert_eq!(naps(&device), 0);
        let state = device.pacing.state.lock().unwrap();
        assert!(matches!(state.1.shared, Shared::On(_)));
    }

    #[test]
    fn the_clock_follows_the_open_device_file_not_its_name() {
        let path = stand_in("unlinked");
        let first = open(&path);
        let second = open(&path);
        fs::remove_file(&*path).unwrap();
        let sent = started(&first);
        let next = started(&second);
        assert!(next - sent >= CONTROL_SPACING, "{:?}", next - sent);
    }
}
