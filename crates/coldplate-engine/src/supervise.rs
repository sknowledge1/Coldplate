use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, io, thread};

use coldplate_ipc::package::Kind;

const SILENCE: Duration = Duration::from_secs(90);
const PAUSE: Duration = Duration::from_secs(5);
const SPAN: Duration = Duration::from_secs(300);
const STARTS: usize = 5;

pub fn wanted(safe_mode: bool) -> bool {
    let started_here = env::var_os("NOTIFY_SOCKET")
        .is_some_and(|socket| socket.as_encoded_bytes().starts_with(b"@"));
    !safe_mode && !started_here && Kind::own() == Some(Kind::Flatpak)
}

pub fn run() -> io::Result<()> {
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
    keep(start, &heard, SILENCE, PAUSE)
}

fn keep(
    start: impl Fn() -> io::Result<Child>,
    heard: &UnixDatagram,
    silence: Duration,
    pause: Duration,
) -> io::Result<()> {
    let mut starts = Vec::new();
    loop {
        starts.push(Instant::now());
        let status = follow(&mut start()?, heard, silence)?;
        if status.success() {
            return Ok(());
        }
        starts.retain(|start| start.elapsed() < SPAN);
        if starts.len() >= STARTS {
            return Err(io::Error::other(format!(
                "the service failed {STARTS} times in five minutes and stays off ({status})"
            )));
        }
        eprintln!("coldplated: the service ended ({status}), starting it again");
        thread::sleep(pause);
    }
}

fn follow(child: &mut Child, heard: &UnixDatagram, silence: Duration) -> io::Result<ExitStatus> {
    let mut last = Instant::now();
    loop {
        if heard.recv(&mut [0; 64]).is_ok() {
            last = Instant::now();
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if last.elapsed() >= silence {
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

    fn kept(scripts: &[&str], silence: Duration) -> (usize, io::Result<()>) {
        let (heard, _service) = UnixDatagram::pair().unwrap();
        heard
            .set_read_timeout(Some(Duration::from_millis(10)))
            .unwrap();
        let started = Cell::new(0);
        let start = || {
            let script = scripts[started.get().min(scripts.len() - 1)];
            started.set(started.get() + 1);
            Command::new("sh").args(["-c", script]).spawn()
        };
        let result = keep(start, &heard, silence, Duration::ZERO);
        (started.get(), result)
    }

    #[test]
    fn a_normal_end_stays_off() {
        let (started, result) = kept(&["exit 0"], SILENCE);
        assert!(result.is_ok());
        assert_eq!(started, 1);
    }

    #[test]
    fn five_failures_stay_off() {
        let (started, result) = kept(&["kill -KILL $$"], SILENCE);
        assert!(result.is_err());
        assert_eq!(started, STARTS);
    }

    #[test]
    fn a_silent_service_is_replaced() {
        let (started, result) = kept(&["exec sleep 60", "exit 0"], Duration::from_millis(500));
        assert!(result.is_ok());
        assert_eq!(started, 2);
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
