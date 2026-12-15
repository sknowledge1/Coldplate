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
            let mut checks = 0;
            let error = paused
                .set_feature_report_once(&[3, 0], || {
                    checks += 1;
                    if checks == 1 {
                        thread::sleep(Duration::from_millis(700));
                    }
                    Ok(())
                })
                .unwrap_err();
            assert_eq!(checks, 2);
            assert_eq!(error.raw_os_error(), Some(libc::ENOTTY));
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
fn a_second_pause_during_the_check_refuses_the_transfer() {
    let path = stand_in("paused-briefly");
    let mut device = open(&path);
    device.pacing.limits = Limits {
        wait: Duration::from_secs(3),
        stuck: Duration::from_secs(1),
        pause: Duration::from_millis(300),
    };
    let mut checks = 0;
    let error = device
        .set_feature_report_once(&[3, 0], || {
            checks += 1;
            thread::sleep(Duration::from_millis(500));
            Ok(())
        })
        .unwrap_err();
    assert_eq!(checks, 2);
    assert!(sent_nothing(&error));
    let other = other_program(&path);
    for gate in gates() {
        assert!(holder_of(&other, gate).unwrap().is_none());
    }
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

fn sent_holding(device: &Hidraw, other: &File) -> (Instant, bool) {
    let mut sent = None;
    let mut held = false;
    let _ = device.set_feature_report_once(&[3, 0], || {
        sent = Some(Instant::now());
        held = gates().any(|gate| holder_of(other, gate).unwrap().is_some());
        Ok(())
    });
    (sent.unwrap(), held)
}

fn warnings(device: &Hidraw) -> usize {
    device.pacing.state.lock().unwrap().1.state.warnings
}

#[test]
fn a_refused_stamp_sends_on_the_handles_own_timer_and_keeps_its_turn() {
    for (code, stamped_before) in [
        (libc::EPERM, false),
        (libc::EACCES, false),
        (libc::EROFS, false),
        (libc::EACCES, true),
    ] {
        let path = stand_in(&format!("stamp-refused-{code}-{stamped_before}"));
        let device = open(&path);
        let other = other_program(&path);
        if stamped_before {
            started(&device);
        }
        device.pacing.state.lock().unwrap().1.state.refused = Some(code);
        let (first, first_held) = sent_holding(&device, &other);
        let (second, second_held) = sent_holding(&device, &other);
        assert!(first_held && second_held, "{code}");
        assert!(second - first >= CONTROL_SPACING, "{:?}", second - first);
        assert_eq!(warnings(&device), 1);
        for gate in gates() {
            assert!(holder_of(&other, gate).unwrap().is_none());
        }
        let state = device.pacing.state.lock().unwrap();
        assert!(matches!(state.1.shared, Shared::On(_)));
    }
}

#[test]
fn a_handle_stamps_again_once_its_access_returns() {
    let path = stand_in("access-returns");
    let device = open(&path);
    started(&device);
    device.pacing.state.lock().unwrap().1.state.refused = Some(libc::EACCES);
    started(&device);
    device.pacing.state.lock().unwrap().1.state.refused = None;
    let other = other_program(&path);
    let before = stamp_of(&other).unwrap();
    let mut stamped = false;
    let _ = device.set_feature_report_once(&[3, 0], || {
        stamped = stamp_of(&other).unwrap() > before;
        Ok(())
    });
    let sent = Instant::now();
    let next = read(&open(&path));
    assert!(stamped);
    assert!(next - sent >= CONTROL_SPACING, "{:?}", next - sent);
    assert_eq!(warnings(&device), 1);
}

#[test]
fn a_stamp_refused_for_another_reason_fails_that_request_unsent() {
    let path = stand_in("stamp-failed");
    let device = open(&path);
    started(&device);
    device.pacing.state.lock().unwrap().1.state.refused = Some(libc::EIO);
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
fn a_retry_that_sends_nothing_after_a_sent_attempt_keeps_the_sent_error() {
    let path = stand_in("retry-after-sent");
    let device = with_limits(&path, Duration::from_secs(60), Duration::from_millis(300));
    let mut holders = Vec::new();
    let mut attempts = 0;
    let refused: io::Result<()> = device.pacing.run(super::super::write_refused, |_| {
        attempts += 1;
        holders = gates()
            .map(|_| other_program(&path))
            .zip(gates())
            .filter_map(|(file, gate)| take(&file, gate, identity()).unwrap().then_some(file))
            .collect();
        Err(io::Error::from_raw_os_error(libc::EPIPE))
    });
    drop(holders);
    let refused = refused.unwrap_err();
    assert_eq!(attempts, 1);
    assert_eq!(refused.raw_os_error(), Some(libc::EPIPE));
    assert!(!sent_nothing(&refused));

    let mut attempts = 0;
    let refused: io::Result<()> = device.pacing.run(super::super::write_refused, |_| {
        attempts += 1;
        Err(if attempts == 1 {
            io::Error::from_raw_os_error(libc::EPIPE)
        } else {
            io::Error::new(io::ErrorKind::TimedOut, Unsent("paused too long".into()))
        })
    });
    let refused = refused.unwrap_err();
    assert_eq!(attempts, 2);
    assert_eq!(refused.raw_os_error(), Some(libc::EPIPE));
    assert!(!sent_nothing(&refused));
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

#[test]
fn a_single_attempt_checks_for_cancellation_after_a_second_wait() {
    let path = stand_in("cancel-on-second-turn");
    let mut device = open(&path);
    device.pacing.limits.pause = Duration::from_millis(100);
    let mut checks = 0;
    let mut returned = None;
    let error = device
        .set_feature_report_once(&[0x0b], || {
            checks += 1;
            if let Some(at) = returned {
                assert!(Instant::now() - at >= CONTROL_SPACING);
                return Err(io::Error::from_raw_os_error(libc::ECANCELED));
            }
            thread::sleep(Duration::from_millis(150));
            returned = Some(Instant::now());
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ECANCELED));
    assert_eq!(checks, 2);
}
