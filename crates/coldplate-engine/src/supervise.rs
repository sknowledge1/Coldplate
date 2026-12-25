use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, io, thread};

use coldplate_ipc::package::Kind;
use rustix::process::{Pid, Signal, kill_process};

const SILENCE: Duration = Duration::from_secs(90);
const PAUSE: Duration = Duration::from_secs(5);
const SPAN: Duration = Duration::from_secs(300);
const STARTS: usize = 5;
const LEAVES: Duration = Duration::from_secs(10);

pub fn wanted(safe_mode: bool) -> bool {
    let started_here = env::var_os("NOTIFY_SOCKET")
        .is_some_and(|socket| socket.as_encoded_bytes().starts_with(b"@"));
    !safe_mode && !started_here && Kind::own() == Some(Kind::Flatpak)
}

pub fn run() -> io::Result<()> {
    let asked = Arc::new(AtomicBool::new(false));
    for signal in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&asked))?;
    }
    let program = env::current_exe()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let name = format!("coldplated-{}", now.as_nanos());
    let heard = UnixDatagram::bind_addr(&SocketAddr::from_abstract_name(&name)?)?;
    heard.set_read_timeout(Some(Duration::from_secs(1)))?;
    let start = || {
        Command::new(&program)
            .args(env::args_os().skip(1))
            .env("NOTIFY_SOCKET", format!("@{name}"))
            .env("WATCHDOG_USEC", SILENCE.as_micros().to_string())
            .spawn()
    };
    let limits = Limits {
        silence: SILENCE,
        pause: PAUSE,
        leaves: LEAVES,
    };
    keep(start, &heard, &asked, &limits)
}

struct Limits {
    silence: Duration,
    pause: Duration,
    leaves: Duration,
}

fn keep(
    start: impl Fn() -> io::Result<Child>,
    heard: &UnixDatagram,
    asked: &AtomicBool,
    limits: &Limits,
) -> io::Result<()> {
    let mut starts = Vec::new();
    loop {
        starts.push(Instant::now());
        let status = follow(&mut start()?, heard, asked, limits)?;
        if status.success() || asked.load(Ordering::Relaxed) {
            return Ok(());
        }
        starts.retain(|start| start.elapsed() < SPAN);
        if starts.len() >= STARTS {
            return Err(io::Error::other(format!(
                "the service failed {STARTS} times in five minutes and stays off ({status})"
            )));
        }
        eprintln!("coldplated: the service ended ({status}), starting it again");
        let ended = Instant::now();
        while ended.elapsed() < limits.pause {
            if asked.load(Ordering::Relaxed) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100).min(limits.pause));
        }
    }
}

fn follow(
    child: &mut Child,
    heard: &UnixDatagram,
    asked: &AtomicBool,
    limits: &Limits,
) -> io::Result<ExitStatus> {
    let mut last = Instant::now();
    let mut leaving = false;
    let mut asked_at = None;
    loop {
        let mut said = [0; 64];
        if let Ok(length) = heard.recv(&mut said) {
            last = Instant::now();
            leaving |= &said[..length] == b"STOPPING=1";
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let mut hangs = last.elapsed() >= limits.silence;
        if asked.load(Ordering::Relaxed) {
            let since = *asked_at.get_or_insert_with(|| {
                let _ = kill_process(Pid::from_child(child), Signal::TERM);
                Instant::now()
            });
            hangs |= !leaving && since.elapsed() >= limits.leaves;
        }
        if hangs {
            eprintln!("coldplated: the service does not answer, ending it");
            child.kill()?;
            last = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const UNIT: &str = include_str!("../../../packaging/systemd/coldplated.service");

    fn kept(scripts: &[&str], silence: Duration, stopped: bool) -> (usize, io::Result<()>) {
        let (heard, _service) = UnixDatagram::pair().unwrap();
        heard
            .set_read_timeout(Some(Duration::from_millis(10)))
            .unwrap();
        let started = Cell::new(0);
        let asked = AtomicBool::new(false);
        let start = || {
            let script = scripts[started.get().min(scripts.len() - 1)];
            started.set(started.get() + 1);
            let child = Command::new("sh").args(["-c", script]).spawn();
            asked.store(stopped, Ordering::Relaxed);
            child
        };
        let limits = Limits {
            silence,
            pause: Duration::ZERO,
            leaves: Duration::from_millis(500),
        };
        let result = keep(start, &heard, &asked, &limits);
        (started.get(), result)
    }

    #[test]
    fn five_failures_stay_off() {
        let (started, result) = kept(&["kill -KILL $$"], SILENCE, false);
        assert!(result.is_err());
        assert_eq!(started, STARTS);
    }

    #[test]
    fn a_silent_service_is_replaced() {
        let (started, result) = kept(&["exec sleep 60", "exit 0"], Duration::from_secs(2), false);
        assert!(result.is_ok());
        assert_eq!(started, 2);
    }

    #[test]
    fn a_service_that_does_not_stop_is_ended_and_stays_off() {
        let began = Instant::now();
        let (started, result) = kept(&["trap '' TERM; exec sleep 60"], SILENCE, true);
        assert!(result.is_ok());
        assert_eq!(started, 1);
        assert!(began.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn the_limits_are_those_of_the_packaged_unit() {
        for line in [
            format!("WatchdogSec={}", SILENCE.as_secs()),
            format!("RestartSec={}", PAUSE.as_secs()),
            format!("StartLimitIntervalSec={}", SPAN.as_secs()),
            format!("StartLimitBurst={STARTS}"),
        ] {
            assert!(UNIT.lines().any(|set| set == line), "{line}");
        }
    }
}
