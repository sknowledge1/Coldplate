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
const GATES: libc::off_t = 4;
const COARSE: Duration = Duration::from_millis(10);
const POLL: Duration = Duration::from_millis(2);
const KERNEL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) wait: Duration,
    pub(super) stuck: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            wait: Duration::from_secs(10),
            stuck: KERNEL_TIMEOUT + Duration::from_secs(1),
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
    gate: Option<libc::off_t>,
    stuck: Vec<Holder>,
    watched: Option<(Holder, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Holder {
    gate: libc::off_t,
    id: libc::off_t,
}

enum Failed {
    Busy(io::Error),
    Unshared,
}

impl From<io::Error> for Failed {
    fn from(_: io::Error) -> Self {
        Self::Unshared
    }
}

impl Clock {
    pub(super) fn begin(&mut self, device: RawFd, path: &Path, limits: Limits) -> io::Result<()> {
        let Self { shared, state } = self;
        let Some(file) = shared.file(device) else {
            return Ok(());
        };
        match state.begin(file, path, limits) {
            Ok(()) => Ok(()),
            Err(Failed::Busy(error)) => Err(error),
            Err(Failed::Unshared) => {
                *shared = Shared::Off;
                state.gate = None;
                Ok(())
            }
        }
    }

    pub(super) fn end(&mut self) {
        let Self { shared, state } = self;
        let (Shared::On(file), Some(gate)) = (&*shared, state.gate.take()) else {
            return;
        };
        state.mine = touch(file).and_then(|()| stamp_of(file)).ok();
        release(file, gate);
    }
}

impl Shared {
    fn file(&mut self, device: RawFd) -> Option<&File> {
        if matches!(self, Self::Untried) {
            *self = OpenOptions::new()
                .write(true)
                .open(format!("/proc/self/fd/{device}"))
                .map_or(Self::Off, Self::On);
        }
        match self {
            Self::On(file) => Some(file),
            Self::Untried | Self::Off => None,
        }
    }
}

impl State {
    fn begin(&mut self, file: &File, path: &Path, limits: Limits) -> Result<(), Failed> {
        let until = Instant::now() + limits.wait;
        let mut seen: Option<(SystemTime, Duration, Instant)> = None;
        let mut waiting = false;
        let gate = loop {
            let Some(gate) = self.free_gate(file, limits.stuck)? else {
                if Instant::now() >= until {
                    leave_line(file, waiting);
                    return Err(Failed::Busy(kept_busy(path, limits.wait)));
                }
                waiting = waiting || join_line(file)?;
                thread::sleep(POLL);
                continue;
            };
            let stamp = stamp_of(file)?;
            let spacing = if Some(stamp) != self.mine {
                CONTROL_SPACING + COARSE
            } else if others_waiting(file)? {
                CONTROL_SPACING + 2 * COARSE
            } else {
                break gate;
            };
            let ready = match seen {
                Some((last, was, ready)) if last == stamp && was == spacing => ready,
                _ => {
                    let ready = Instant::now() + remaining(stamp, spacing);
                    seen = Some((stamp, spacing, ready));
                    ready
                }
            };
            let now = Instant::now();
            if now >= ready {
                break gate;
            }
            release(file, gate);
            if ready > until {
                leave_line(file, waiting);
                return Err(Failed::Busy(kept_busy(path, limits.wait)));
            }
            waiting = waiting || join_line(file)?;
            thread::sleep(ready - now);
        };
        leave_line(file, waiting);
        touch(file)?;
        self.gate = Some(gate);
        Ok(())
    }

    fn free_gate(&mut self, file: &File, stuck_after: Duration) -> io::Result<Option<libc::off_t>> {
        for gate in (1..=GATES).map(|number| number * GATE_STEP) {
            if take(file, gate, identity())? {
                self.stuck.retain(|holder| holder.gate != gate);
                return Ok(Some(gate));
            }
            let Some(holder) = holder_of(file, gate)? else {
                return Ok(None);
            };
            if self.stuck.contains(&holder) {
                continue;
            }
            match self.watched {
                Some((watched, since)) if watched == holder && since.elapsed() >= stuck_after => {
                    self.stuck.push(holder);
                    self.watched = None;
                }
                Some((watched, _)) if watched == holder => return Ok(None),
                _ => {
                    self.watched = Some((holder, Instant::now()));
                    return Ok(None);
                }
            }
        }
        Ok(None)
    }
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

fn kept_busy(path: &Path, limit: Duration) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        // i18n: {0} is a device file such as /dev/hidraw3, {1} a number of seconds
        trf(
            "another Coldplate program kept {0} busy for {1} s, so nothing was sent",
            &[&path.display(), &limit.as_secs()],
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::super::Hidraw;
    use super::*;

    fn stand_in(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("coldplate-clock-{name}-{}", std::process::id()));
        File::create(&path).unwrap();
        path
    }

    fn other_program(path: &Path) -> File {
        OpenOptions::new().write(true).open(path).unwrap()
    }

    fn read(device: &Hidraw) -> Instant {
        let _ = device.get_feature_report(3, 8);
        Instant::now()
    }

    fn started(device: &Hidraw) -> Instant {
        let mut started = None;
        let _ = device.set_feature_report_once(&[3, 0], || {
            started = Some(Instant::now());
            Ok(())
        });
        started.unwrap()
    }

    fn output(device: &mut Hidraw) -> Instant {
        device.write_output_report(&[2, 0]).unwrap();
        Instant::now()
    }

    #[test]
    fn requests_from_two_handles_start_the_spacing_apart_in_every_order() {
        let path = stand_in("two-handles");
        let mut first = Hidraw::open_read_write(&path).unwrap();
        let second = Hidraw::open_read_only(&path).unwrap();
        let starts = [
            read(&second),
            started(&first),
            read(&second),
            started(&first),
            started(&second),
            output(&mut first),
            read(&second),
        ];
        fs::remove_file(&path).unwrap();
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
        let first = Hidraw::open_read_write(&path).unwrap();
        let sent = started(&first);
        drop(first);
        let second = Hidraw::open_read_only(&path).unwrap();
        let next = read(&second);
        fs::remove_file(&path).unwrap();
        assert!(next - sent >= CONTROL_SPACING, "{:?}", next - sent);
    }

    #[test]
    fn a_crashed_holder_spaces_the_next_request_but_does_not_block_it() {
        let path = stand_in("crashed");
        let crashed = other_program(&path);
        assert!(take(&crashed, GATE_STEP, identity()).unwrap());
        touch(&crashed).unwrap();
        let stamped = Instant::now();
        drop(crashed);
        let next = started(&Hidraw::open_read_only(&path).unwrap());
        fs::remove_file(&path).unwrap();
        assert!(next - stamped >= CONTROL_SPACING, "{:?}", next - stamped);
        assert!(next - stamped < 2 * CONTROL_SPACING, "{:?}", next - stamped);
    }

    #[test]
    fn the_clock_is_stamped_before_a_request_goes_out() {
        let path = stand_in("stamped-first");
        other_program(&path)
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        let device = Hidraw::open_read_only(&path).unwrap();
        let mut stamp = None;
        let _ = device.set_feature_report_once(&[3, 0], || {
            stamp = Some(fs::metadata(&path)?.modified()?);
            Ok(())
        });
        fs::remove_file(&path).unwrap();
        assert!(stamp.unwrap() > SystemTime::UNIX_EPOCH + Duration::from_secs(86_400));
    }

    #[test]
    fn the_spacing_counts_from_the_end_of_a_slow_request() {
        let path = stand_in("slow");
        other_program(&path)
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        let slow = Hidraw::open_read_only(&path).unwrap();
        let next = Hidraw::open_read_only(&path).unwrap();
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
        fs::remove_file(&path).unwrap();
        assert!(
            started_next - finished >= CONTROL_SPACING,
            "{:?}",
            started_next.checked_duration_since(finished)
        );
    }

    #[test]
    fn a_stamp_in_the_future_delays_a_request_by_the_spacing_at_most() {
        let path = stand_in("future");
        other_program(&path)
            .set_modified(SystemTime::now() + Duration::from_secs(3600))
            .unwrap();
        let device = Hidraw::open_read_only(&path).unwrap();
        let asked = Instant::now();
        let sent = started(&device);
        fs::remove_file(&path).unwrap();
        assert!(
            sent - asked < CONTROL_SPACING + 3 * COARSE,
            "{:?}",
            sent - asked
        );
    }

    #[test]
    fn a_waiting_handle_leaves_the_gates_free_while_it_sleeps() {
        let path = stand_in("sleeping");
        let other = other_program(&path);
        touch(&other).unwrap();
        let device = Hidraw::open_read_only(&path).unwrap();
        let free = thread::scope(|scope| {
            let sent = scope.spawn(|| started(&device));
            thread::sleep(Duration::from_millis(100));
            let free = (1..=GATES).all(|n| holder_of(&other, n * GATE_STEP).unwrap().is_none());
            sent.join().unwrap();
            free
        });
        fs::remove_file(&path).unwrap();
        assert!(free);
    }

    #[test]
    fn a_holder_that_never_lets_go_delays_one_request_and_no_later_one() {
        let path = stand_in("stuck");
        let stuck = other_program(&path);
        assert!(take(&stuck, GATE_STEP, identity()).unwrap());
        let mut device = Hidraw::open_read_only(&path).unwrap();
        device.pacing.limits = Limits {
            wait: Duration::from_secs(2),
            stuck: Duration::from_millis(300),
        };
        let asked = Instant::now();
        let first = started(&device);
        let second = started(&device);
        drop(stuck);
        fs::remove_file(&path).unwrap();
        let waited = first - asked;
        assert!(waited >= Duration::from_millis(300), "{waited:?}");
        assert!(
            waited < Duration::from_millis(300) + 2 * CONTROL_SPACING,
            "{waited:?}"
        );
        assert!(
            second - first < CONTROL_SPACING + 3 * COARSE,
            "{:?}",
            second - first
        );
    }

    #[test]
    fn a_slow_request_from_another_program_is_waited_for() {
        let path = stand_in("slow-other");
        let holding = Arc::new(AtomicBool::new(false));
        let other = {
            let (path, holding) = (path.clone(), Arc::clone(&holding));
            thread::spawn(move || {
                let file = other_program(&path);
                assert!(take(&file, GATE_STEP, identity()).unwrap());
                holding.store(true, Ordering::SeqCst);
                touch(&file).unwrap();
                thread::sleep(Duration::from_millis(600));
                touch(&file).unwrap();
                holding.store(false, Ordering::SeqCst);
                release(&file, GATE_STEP);
            })
        };
        while !holding.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        let mut device = Hidraw::open_read_only(&path).unwrap();
        device.pacing.limits.stuck = Duration::from_secs(1);
        let mut during = None;
        let _ = device.set_feature_report_once(&[3, 0], || {
            during = Some(holding.load(Ordering::SeqCst));
            Ok(())
        });
        other.join().unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(during, Some(false));
    }

    #[test]
    fn a_steady_sender_lets_a_waiting_handle_go_next() {
        let path = stand_in("steady-sender");
        let steady = {
            let path = path.clone();
            thread::spawn(move || {
                let device = Hidraw::open_read_only(&path).unwrap();
                for _ in 0..12 {
                    started(&device);
                }
            })
        };
        thread::sleep(3 * CONTROL_SPACING);
        let waiting = Hidraw::open_read_only(&path).unwrap();
        let asked = Instant::now();
        let served = started(&waiting);
        steady.join().unwrap();
        fs::remove_file(&path).unwrap();
        assert!(
            served - asked < 2 * (CONTROL_SPACING + 2 * COARSE) + 3 * COARSE,
            "{:?}",
            served - asked
        );
    }

    #[test]
    fn a_handles_own_steady_requests_wait_for_nothing_else() {
        let path = stand_in("steady");
        let device = Hidraw::open_read_only(&path).unwrap();
        read(&device);
        thread::sleep(CONTROL_SPACING);
        let start = Instant::now();
        let next = read(&device);
        fs::remove_file(&path).unwrap();
        assert!(
            next - start < Duration::from_millis(3),
            "{:?}",
            next - start
        );
    }

    #[test]
    fn a_handle_that_cannot_stamp_the_device_file_keeps_its_own_spacing() {
        let path = stand_in("unwritable");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let device = Hidraw::open_read_only(&path).unwrap();
        let first = started(&device);
        let second = started(&device);
        fs::remove_file(&path).unwrap();
        assert!(second - first >= CONTROL_SPACING, "{:?}", second - first);
    }

    #[test]
    fn the_clock_follows_the_open_device_file_not_its_name() {
        let path = stand_in("unlinked");
        let first = Hidraw::open_read_only(&path).unwrap();
        let second = Hidraw::open_read_only(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let sent = started(&first);
        let next = started(&second);
        assert!(next - sent >= CONTROL_SPACING, "{:?}", next - sent);
    }
}
