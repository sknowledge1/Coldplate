use std::env;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::process::Command;
use std::time::{Duration, Instant};

const VARIABLES: [&str; 3] = ["NOTIFY_SOCKET", "WATCHDOG_USEC", "WATCHDOG_PID"];

pub struct Notify {
    socket: Option<(UnixDatagram, SocketAddr)>,
    alive_every: Option<Duration>,
    next_alive: Instant,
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
        assert_eq!(alive_every(45_000_000), Duration::from_millis(7_500));
    }
}
