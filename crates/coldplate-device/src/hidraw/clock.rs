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
mod tests;
