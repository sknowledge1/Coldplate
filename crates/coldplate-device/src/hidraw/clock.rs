use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use coldplate_i18n::trf;

use super::CONTROL_SPACING;
use super::reservation::{lock, take};

const CLOCK_BYTE: libc::off_t = 1;
const COARSE: Duration = Duration::from_millis(10);
const POLL: Duration = Duration::from_millis(2);
pub(super) const WAIT_LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Clock {
    file: Option<File>,
    mine: Option<SystemTime>,
}

impl Clock {
    pub(super) fn begin(&mut self, path: &Path, limit: Duration) -> io::Result<()> {
        let until = Instant::now() + limit;
        let file: &File = match &mut self.file {
            Some(file) => file,
            slot @ None => slot.insert(
                OpenOptions::new()
                    .write(true)
                    .open(path)
                    .map_err(|error| unshared(path, &error))?,
            ),
        };
        let mut seen: Option<(SystemTime, Instant)> = None;
        loop {
            if !take(file, libc::F_WRLCK, CLOCK_BYTE).map_err(|e| unshared(path, &e))? {
                if Instant::now() >= until {
                    return Err(kept_busy(path, limit));
                }
                thread::sleep(POLL);
                continue;
            }
            let stamp = match file.metadata().and_then(|m| m.modified()) {
                Ok(stamp) => stamp,
                Err(error) => {
                    release(file);
                    return Err(unshared(path, &error));
                }
            };
            if Some(stamp) == self.mine {
                break;
            }
            let ready = match seen {
                Some((last, ready)) if last == stamp => ready,
                _ => {
                    let ready = Instant::now() + remaining(stamp);
                    seen = Some((stamp, ready));
                    ready
                }
            };
            let now = Instant::now();
            if now >= ready {
                break;
            }
            release(file);
            if ready > until {
                return Err(kept_busy(path, limit));
            }
            thread::sleep(ready - now);
        }
        touch(file).inspect_err(|_| release(file))
    }

    pub(super) fn end(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        self.mine = touch(file)
            .and_then(|()| file.metadata())
            .and_then(|m| m.modified())
            .ok();
        release(file);
    }
}

fn remaining(stamp: SystemTime) -> Duration {
    let spacing = CONTROL_SPACING + COARSE;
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

fn release(file: &File) {
    let _ = lock(file, libc::F_OFD_SETLK, libc::F_UNLCK, CLOCK_BYTE);
}

fn unshared(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason; nothing was sent to the device
        trf(
            "cannot keep 200 ms between Coldplate programs on {0}, so nothing was sent: {1}",
            &[&path.display(), error],
        ),
    )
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
    use std::path::PathBuf;

    use super::super::Hidraw;
    use super::*;

    fn stand_in(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("coldplate-clock-{name}-{}", std::process::id()));
        File::create(&path).unwrap();
        path
    }

    fn read(device: &Hidraw) -> Instant {
        let _ = device.get_feature_report(3, 8);
        Instant::now()
    }

    fn write(device: &Hidraw) -> Instant {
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
            write(&first),
            read(&second),
            write(&first),
            write(&second),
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
        let sent = write(&first);
        drop(first);
        let second = Hidraw::open_read_only(&path).unwrap();
        let next = read(&second);
        fs::remove_file(&path).unwrap();
        assert!(next - sent >= CONTROL_SPACING, "{:?}", next - sent);
    }

    #[test]
    fn a_crashed_holder_spaces_the_next_request_but_does_not_block_it() {
        let path = stand_in("crashed");
        let crashed = OpenOptions::new().write(true).open(&path).unwrap();
        assert!(take(&crashed, libc::F_WRLCK, CLOCK_BYTE).unwrap());
        touch(&crashed).unwrap();
        let stamped = Instant::now();
        drop(crashed);
        let next = read(&Hidraw::open_read_only(&path).unwrap());
        fs::remove_file(&path).unwrap();
        assert!(next - stamped >= CONTROL_SPACING, "{:?}", next - stamped);
        assert!(next - stamped < 2 * CONTROL_SPACING, "{:?}", next - stamped);
    }

    #[test]
    fn the_clock_is_stamped_before_a_request_goes_out() {
        let path = stand_in("stamped-first");
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        let device = Hidraw::open_read_write(&path).unwrap();
        let mut stamp = None;
        let _ = device.set_feature_report_once(&[3, 0], || {
            stamp = Some(fs::metadata(&path)?.modified()?);
            Ok(())
        });
        fs::remove_file(&path).unwrap();
        assert!(stamp.unwrap() > SystemTime::UNIX_EPOCH + Duration::from_secs(86_400));
    }

    #[test]
    fn a_holder_that_never_lets_go_fails_the_request_after_the_wait_limit() {
        let path = stand_in("stuck");
        let stuck = OpenOptions::new().write(true).open(&path).unwrap();
        assert!(take(&stuck, libc::F_WRLCK, CLOCK_BYTE).unwrap());
        let mut waiting = Hidraw::open_read_write(&path).unwrap();
        waiting.pacing.wait_limit = CONTROL_SPACING;
        let start = Instant::now();
        let mut sent = false;
        let refused = waiting.set_feature_report_once(&[3, 0], || {
            sent = true;
            Ok(())
        });
        let waited = start.elapsed();
        drop(stuck);
        fs::remove_file(&path).unwrap();
        assert!(!sent);
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(waited < 3 * CONTROL_SPACING, "{waited:?}");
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
}
