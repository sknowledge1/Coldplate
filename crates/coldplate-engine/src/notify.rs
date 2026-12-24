use std::cell::RefCell;
use std::env;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

const VARIABLES: [&str; 3] = ["NOTIFY_SOCKET", "WATCHDOG_USEC", "WATCHDOG_PID"];

pub struct Notify {
    socket: Option<(UnixDatagram, SocketAddr)>,
    alive_every: Option<Duration>,
    next_alive: Instant,
}

struct Watchdog {
    notify: Notify,
    started: Instant,
}

impl Watchdog {
    fn begin(&mut self, now: Instant) {
        self.started = now;
        self.notify.alive(now);
    }

    fn progress(&mut self, now: Instant) {
        if now.duration_since(self.started) < Duration::from_secs(120) {
            self.notify.alive(now);
        }
    }
}

impl Notify {
    pub fn from_env() -> Self {
        let socket = env::var_os("NOTIFY_SOCKET").and_then(|path| {
            let address = match path.as_encoded_bytes().split_first()? {
                (b'@', name) => SocketAddr::from_abstract_name(name).ok()?,
                (b'/', _) => SocketAddr::from_pathname(&path).ok()?,
                _ => return None,
            };
            Some((UnixDatagram::unbound().ok()?, address))
        });
        let alive_every = env::var("WATCHDOG_USEC")
            .ok()
            .and_then(|usec| usec.parse::<u64>().ok())
            .filter(|&usec| usec > 0 && socket.is_some())
            .map(alive_every);
        Self {
            socket,
            alive_every,
            next_alive: Instant::now(),
        }
    }

    pub fn none() -> Self {
        Self {
            socket: None,
            alive_every: None,
            next_alive: Instant::now(),
        }
    }

    pub(crate) fn serving(self, run: impl FnOnce(&dyn Fn(Instant)) -> bool) {
        self.ready();
        if self.alive_every.is_none() {
            if run(&|_| {}) {
                self.stopping();
            }
            return;
        }
        let watchdog = Rc::new(RefCell::new(Watchdog {
            notify: self,
            started: Instant::now(),
        }));
        let requests = Rc::clone(&watchdog);
        let mut ends = true;
        coldplate_device::with_request_progress(
            move || requests.borrow_mut().progress(Instant::now()),
            || ends = run(&|now| watchdog.borrow_mut().begin(now)),
        );
        if ends {
            watchdog.borrow().notify.stopping();
        }
    }

    pub fn ready(&self) {
        self.send("READY=1");
    }

    pub fn stopping(&self) {
        self.send("STOPPING=1");
    }

    pub fn alive(&mut self, now: Instant) {
        if let Some(every) = self.alive_every
            && now >= self.next_alive
        {
            self.next_alive = now + every;
            self.send("WATCHDOG=1");
        }
    }

    fn send(&self, state: &str) {
        if let Some((socket, address)) = &self.socket {
            let _ = socket.send_to_addr(state.as_bytes(), address);
        }
    }
}

fn alive_every(usec: u64) -> Duration {
    Duration::from_micros(usec / 6)
}

pub fn not_inherited(command: &mut Command) -> &mut Command {
    for variable in VARIABLES {
        command.env_remove(variable);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_hears_from_the_service_six_times_per_period() {
        assert_eq!(alive_every(30_000_000), Duration::from_secs(5));
        assert_eq!(alive_every(90_000_000), Duration::from_secs(15));
    }

    #[test]
    fn slow_requests_show_progress_for_at_most_two_minutes_per_pass() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut watchdog = Watchdog {
            notify: Notify {
                socket: None,
                alive_every: Some(alive_every(30_000_000)),
                next_alive: start,
            },
            started: start,
        };
        watchdog.begin(start);
        watchdog.progress(at(4));
        assert_eq!(watchdog.notify.next_alive, at(5));
        watchdog.progress(at(7));
        assert_eq!(watchdog.notify.next_alive, at(12));
        watchdog.progress(at(114));
        assert_eq!(watchdog.notify.next_alive, at(119));
        watchdog.progress(at(120));
        watchdog.progress(at(151));
        assert_eq!(watchdog.notify.next_alive, at(119));
        watchdog.begin(at(152));
        assert_eq!(watchdog.notify.next_alive, at(157));
    }
}
