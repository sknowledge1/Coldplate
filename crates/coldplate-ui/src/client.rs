use std::io::{self, BufReader};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_ipc::{
    Event, MOST_EVENT_LINE, Request, package, read_message, service_start, write_message,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Connected(u64),
    Disconnected,
    NotStarted,
    Refused(String),
    Event(Event),
}

pub type Deliver = Arc<dyn Fn(Incoming) + Send + Sync>;

pub trait Backend {
    fn connected(&mut self, _socket: u64) {}
    fn send(&self, request: Request);
    fn stop_service(&self) {}
    fn start_service(&self, _safe_mode: bool) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    Running,
    Stopped,
    Start { safe_mode: bool },
}

pub struct Client {
    socket: u64,
    requests: Sender<(u64, Request)>,
    wish: Arc<Mutex<Wish>>,
}

impl Backend for Client {
    fn connected(&mut self, socket: u64) {
        self.socket = socket;
    }

    fn send(&self, request: Request) {
        let _ = self.requests.send((self.socket, request));
    }

    fn stop_service(&self) {
        *self.wish.lock().unwrap_or_else(PoisonError::into_inner) = Wish::Stopped;
        self.send(Request::Quit);
    }

    fn start_service(&self, safe_mode: bool) {
        *self.wish.lock().unwrap_or_else(PoisonError::into_inner) = Wish::Start { safe_mode };
    }
}

const START_PATIENCE: Duration = Duration::from_secs(15);
const SETTLED: Duration = Duration::from_secs(60);

pub fn start(deliver: Deliver) -> Client {
    connect(deliver, None)
}

pub fn for_octo(deliver: Deliver, serial: String) -> Client {
    connect(deliver, Some(serial))
}

fn connect(deliver: Deliver, serial: Option<String>) -> Client {
    let (requests, queue) = mpsc::channel();
    let wish = Arc::new(Mutex::new(Wish::Running));
    let wished = Arc::clone(&wish);
    thread::spawn(move || run(&queue, &deliver, &wished, serial.as_deref()));
    Client {
        socket: 0,
        requests,
        wish,
    }
}

fn run(
    queue: &Receiver<(u64, Request)>,
    deliver: &Deliver,
    wish: &Arc<Mutex<Wish>>,
    serial: Option<&str>,
) {
    let Some(path) = coldplate_ipc::socket_path() else {
        eprintln!(
            "coldplate: XDG_RUNTIME_DIR is not set or not absolute, so the service cannot be reached"
        );
        return;
    };
    let mut socket = 0;
    let mut launched = false;
    let mut watched = false;
    let mut helper: Option<Child> = None;
    let mut awaited: Option<Instant> = None;
    let mut started: Option<Instant> = None;
    loop {
        if serial.is_some() && *wish.lock().unwrap_or_else(PoisonError::into_inner) == Wish::Stopped
        {
            thread::sleep(service_start::RETRY);
            continue;
        }
        match UnixStream::connect(&path) {
            Ok(stream) => {
                awaited = None;
                started = None;
                if let Some(mut child) = helper.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                if let Some(serial) = serial {
                    let safe_mode = {
                        let mut state = wish.lock().unwrap_or_else(PoisonError::into_inner);
                        if *state == Wish::Stopped {
                            continue;
                        }
                        matches!(
                            std::mem::replace(&mut *state, Wish::Running),
                            Wish::Start { safe_mode: true }
                        )
                    };
                    if let Err(message) = select_octo(&stream, serial, safe_mode) {
                        *wish.lock().unwrap_or_else(PoisonError::into_inner) = Wish::Stopped;
                        deliver(Incoming::Refused(message));
                        continue;
                    }
                }
                socket += 1;
                let served = Instant::now();
                serve(stream, socket, queue, deliver, wish);
                launched &= watched || served.elapsed() < SETTLED;
                deliver(Incoming::Disconnected);
            }
            Err(_) if serial.is_some() => {
                if matches!(
                    *wish.lock().unwrap_or_else(PoisonError::into_inner),
                    Wish::Start { .. }
                ) {
                    *wish.lock().unwrap_or_else(PoisonError::into_inner) = Wish::Stopped;
                    deliver(Incoming::Refused(coldplate_ipc::i18n::tr(
                        "Start the primary Coldplate service first.",
                    )));
                }
            }
            Err(_) => {
                let start = to_start(
                    &mut wish.lock().unwrap_or_else(PoisonError::into_inner),
                    launched,
                );
                if let Some(safe_mode) = start {
                    let launch = launch_service(safe_mode);
                    launched = !matches!(launch, Launch::Stopping);
                    watched = matches!(launch, Launch::Watched);
                    started =
                        (!matches!(launch, Launch::Stopping | Launch::Failed)).then(Instant::now);
                    if launched {
                        awaited = Some(Instant::now() + START_PATIENCE);
                    } else {
                        awaited.get_or_insert_with(|| Instant::now() + START_PATIENCE);
                        if safe_mode {
                            swap(wish, Wish::Running, Wish::Start { safe_mode });
                        }
                    }
                    if let Launch::Helper(child) = launch {
                        helper = Some(child);
                    }
                }
                if awaited.is_some_and(|until| Instant::now() >= until) {
                    awaited = None;
                    launched = true;
                    swap(wish, Wish::Start { safe_mode: true }, Wish::Running);
                    deliver(Incoming::NotStarted);
                }
                if let Some(child) = &mut helper
                    && matches!(child.try_wait(), Ok(Some(_)))
                {
                    helper = None;
                }
            }
        }
        thread::sleep(service_start::pause(started, Instant::now()));
    }
}

fn select_octo(stream: &UnixStream, serial: &str, safe_mode: bool) -> Result<(), String> {
    let request = Request::OpenOcto {
        serial: serial.to_owned(),
        safe_mode,
    };
    stream
        .set_read_timeout(Some(START_PATIENCE))
        .map_err(|error| error.to_string())?;
    write_message(stream, &request).map_err(|error| error.to_string())?;
    let event = read_message::<Event>(&mut BufReader::new(stream), MOST_EVENT_LINE);
    stream
        .set_read_timeout(None)
        .map_err(|error| error.to_string())?;
    match event {
        Ok(Some(Event::Done)) => Ok(()),
        Ok(Some(Event::Failed { message })) => Err(message),
        _ => Err(coldplate_ipc::i18n::tr(
            "The service could not open this OCTO separately.",
        )),
    }
}

fn to_start(wish: &mut Wish, launched: bool) -> Option<bool> {
    match *wish {
        Wish::Start { safe_mode } => {
            *wish = Wish::Running;
            Some(safe_mode)
        }
        Wish::Running if !launched => Some(false),
        Wish::Running | Wish::Stopped => None,
    }
}

fn swap(wish: &Mutex<Wish>, from: Wish, to: Wish) {
    let mut wish = wish.lock().unwrap_or_else(PoisonError::into_inner);
    if *wish == from {
        *wish = to;
    }
}

fn serve(
    stream: UnixStream,
    socket: u64,
    queue: &Receiver<(u64, Request)>,
    deliver: &Deliver,
    wish: &Arc<Mutex<Wish>>,
) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    if write_message(&mut writer, &Request::Subscribe).is_err() {
        return;
    }
    deliver(Incoming::Connected(socket));

    let alive = Arc::new(AtomicBool::new(true));
    let reader = thread::spawn({
        let alive = Arc::clone(&alive);
        let deliver = Arc::clone(deliver);
        let wish = Arc::clone(wish);
        move || {
            let mut reader = BufReader::new(stream);
            loop {
                let event = match read_message::<Event>(&mut reader, MOST_EVENT_LINE) {
                    Ok(Some(event)) => event,
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                        eprintln!("coldplate: skipped a message from the service: {error}");
                        continue;
                    }
                    _ => break,
                };
                if event == Event::Stopping {
                    *wish.lock().unwrap_or_else(PoisonError::into_inner) = Wish::Stopped;
                }
                deliver(Incoming::Event(event));
            }
            alive.store(false, Ordering::Relaxed);
        }
    });

    while alive.load(Ordering::Relaxed) {
        match queue.recv_timeout(Duration::from_millis(200)) {
            Ok((from, request)) => {
                if from == socket && write_message(&mut writer, &request).is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = writer.shutdown(Shutdown::Both);
    let _ = reader.join();
}

pub enum Launch {
    Helper(Child),
    Direct,
    Watched,
    Stopping,
    Failed,
}

pub fn launch_service(safe_mode: bool) -> Launch {
    match service_start::by_systemd(safe_mode) {
        service_start::Start::Asked | service_start::Start::Running => return Launch::Watched,
        service_start::Start::Stopping => return Launch::Stopping,
        service_start::Start::Unavailable => {}
    }
    let sandboxed = std::env::var_os("FLATPAK_ID").is_some();
    let mut command = if sandboxed {
        let mut command = Command::new("flatpak-spawn");
        command.args(["coldplated", "run"]);
        command
    } else {
        let mut command = package::own_program(service_start::beside());
        command.arg("run");
        command
    };
    if safe_mode {
        command.arg("--safe-mode");
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    match command.spawn() {
        Ok(child) if sandboxed => Launch::Helper(child),
        Ok(mut child) => {
            thread::spawn(move || {
                let _ = child.wait();
            });
            Launch::Direct
        }
        Err(error) => {
            eprintln!("coldplate: cannot start the Coldplate service: {error}");
            Launch::Failed
        }
    }
}
