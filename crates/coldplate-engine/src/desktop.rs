use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use coldplate_ipc::Finish;
use coldplate_ipc::folders::NAMED;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::fdo::RequestNameFlags;
use zbus::zvariant::{OwnedValue, Value};

use crate::threads;
use crate::tray::{Shown, Tray};

pub const APP_ID: &str = "io.github.sknowledge1.Coldplate";
const APP_PATH: &str = "/io/github/sknowledge1/Coldplate";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const BACKGROUND: &str = "org.freedesktop.portal.Background";
const MOST_STATUS: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Desktop,
    Tray,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    Stop(Stop),
    Open(Option<String>),
    Profile(u8),
    Automatic(bool),
    Input { id: String, value: f64 },
    Press { input: String, control: String },
    Tray(bool),
}

pub type Ask = Arc<dyn Fn(Asked) + Send + Sync>;

struct Application {
    ask: Ask,
}

fn token(platform_data: &HashMap<String, OwnedValue>) -> Option<String> {
    ["activation-token", "desktop-startup-id"]
        .into_iter()
        .find_map(|key| {
            let token: &str = platform_data.get(key)?.downcast_ref().ok()?;
            (!token.is_empty()).then(|| token.to_string())
        })
}

#[zbus::interface(name = "org.freedesktop.Application")]
impl Application {
    fn activate(&self, platform_data: HashMap<String, OwnedValue>) {
        (self.ask)(Asked::Open(token(&platform_data)));
    }

    fn open(&self, _uris: Vec<String>, platform_data: HashMap<String, OwnedValue>) {
        (self.ask)(Asked::Open(token(&platform_data)));
    }

    fn activate_action(
        &self,
        action: &str,
        _parameter: Vec<OwnedValue>,
        platform_data: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<()> {
        match action {
            "quit" => (self.ask)(Asked::Stop(Stop::Desktop)),
            "activate" | "open-window" => (self.ask)(Asked::Open(token(&platform_data))),
            _ => {
                return Err(zbus::fdo::Error::NotSupported(format!(
                    "there is no action {action:?}"
                )));
            }
        }
        Ok(())
    }

    #[zbus(name = "quit")]
    fn quit(&self, _parameter: Vec<OwnedValue>, _platform_data: HashMap<String, OwnedValue>) {
        (self.ask)(Asked::Stop(Stop::Desktop));
    }
}

pub struct Desktop {
    _connection: Option<Connection>,
    tray: Option<Tray>,
    tray_shown: bool,
    finish: Finish,
    statuses: Option<Sender<String>>,
    status: String,
}

impl Desktop {
    pub fn start(ask: &Ask, finish: Finish) -> Self {
        let connection = match serve(Arc::clone(ask)) {
            Ok(connection) => Some(connection),
            Err(error) => {
                eprintln!("the desktop cannot reach this service as {APP_ID}: {error}");
                None
            }
        };
        let tray_shown = watcher_present();
        let shown = Shown {
            finish,
            ..Shown::default()
        };
        let tray = Tray::start(Arc::clone(ask), shown);
        let statuses = std::env::var_os("FLATPAK_ID").and_then(|_| {
            let (statuses, inbox) = mpsc::channel();
            match threads::spawn("coldplate-status", move || tell_statuses(&inbox)) {
                Ok(_) => Some(statuses),
                Err(error) => {
                    eprintln!("cannot tell the desktop what the service does: {error}");
                    None
                }
            }
        });
        Self {
            _connection: connection,
            tray_shown: tray.is_some() && tray_shown,
            tray,
            finish,
            statuses,
            status: String::new(),
        }
    }

    pub fn finish(&self) -> Finish {
        self.finish
    }

    pub fn set_finish(&mut self, finish: Finish) {
        self.finish = finish;
    }

    pub fn tray_shown(&self) -> bool {
        self.tray_shown
    }

    pub fn set_tray_shown(&mut self, shown: bool) -> bool {
        let shown = shown && self.tray.is_some();
        std::mem::replace(&mut self.tray_shown, shown) != shown
    }

    pub fn show(&mut self, shown: Shown) {
        if let Some(tray) = &mut self.tray {
            tray.show(shown);
        }
    }

    pub fn set_status(&mut self, message: &str) {
        let mut message = message.replace(['\n', '\r'], " ");
        if message.len() > MOST_STATUS {
            let mut end = MOST_STATUS - '…'.len_utf8();
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
            message.push('…');
        }
        if message == self.status {
            return;
        }
        if let Some(statuses) = &self.statuses {
            let _ = statuses.send(message.clone());
        }
        self.status = message;
    }
}

fn serve(ask: Ask) -> zbus::Result<Connection> {
    let connection = Builder::session()?
        .serve_at(APP_PATH, Application { ask })?
        .build()?;
    connection.request_name_with_flags(APP_ID, RequestNameFlags::DoNotQueue.into())?;
    Ok(connection)
}

fn watcher_present() -> bool {
    Connection::session()
        .and_then(|connection| {
            let bus = zbus::blocking::fdo::DBusProxy::new(&connection)?;
            Ok(bus.name_has_owner(WATCHER.try_into()?)?)
        })
        .unwrap_or(false)
}

fn tell_statuses(inbox: &Receiver<String>) {
    let mut connection: Option<Connection> = None;
    let mut failed = false;
    while let Ok(mut message) = inbox.recv() {
        while let Ok(later) = inbox.try_recv() {
            message = later;
        }
        let told = match &connection {
            Some(connection) => Ok(connection),
            None => Connection::session().map(|made| &*connection.insert(made)),
        }
        .and_then(|connection| {
            let options = HashMap::from([("message", Value::from(message.as_str()))]);
            connection.call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(BACKGROUND),
                "SetStatus",
                &(options,),
            )
        });
        match told {
            Ok(_) => failed = false,
            Err(error) => {
                connection = None;
                if !failed {
                    eprintln!("cannot tell the desktop what the service is doing: {error}");
                }
                failed = true;
            }
        }
    }
}

fn window_program() -> PathBuf {
    if coldplate_ipc::package::Kind::own() == Some(coldplate_ipc::package::Kind::AppImage)
        && let Some(image) = std::env::var_os("APPIMAGE")
    {
        return image.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("coldplate")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| "coldplate".into())
}

fn window_command(token: Option<&str>) -> Command {
    let own = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if own("WAYLAND_DISPLAY").or_else(|| own("DISPLAY")).is_some() {
        let mut command = Command::new(window_program());
        command.env_remove("DESKTOP_STARTUP_ID");
        match token {
            Some(token) => command.env("XDG_ACTIVATION_TOKEN", token),
            None => command.env_remove("XDG_ACTIVATION_TOKEN"),
        };
        return command;
    }
    let mut command = Command::new("systemd-run");
    command.args(["--user", "--collect", "--quiet"]);
    if let Some(token) = token {
        command.arg(format!("--setenv=XDG_ACTIVATION_TOKEN={token}"));
    }
    if let Some(folder) = own(NAMED) {
        let mut word = OsString::from(format!("--setenv={NAMED}="));
        word.push(folder);
        command.arg(word);
    }
    command.arg("--").arg(window_program());
    command
}

pub fn open_window(token: Option<&str>) {
    let mut command = if std::env::var_os("FLATPAK_ID").is_some() {
        let mut command = Command::new("flatpak-spawn");
        if let Some(token) = token {
            command.arg(format!("--env=XDG_ACTIVATION_TOKEN={token}"));
        }
        if option_env!("COLDPLATE_GITHUB_BUNDLE").is_some() {
            command.arg("--latest-version");
        }
        command.arg("/app/bin/coldplate");
        command
    } else {
        let mut command = window_command(token);
        crate::notify::not_inherited(&mut command);
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    match command.spawn() {
        Ok(mut child) => {
            let waited = threads::spawn("coldplate-window", move || {
                let _ = child.wait();
            });
            if let Err(error) = waited {
                eprintln!("cannot follow the window: {error}");
            }
        }
        Err(error) => eprintln!("cannot open the window: {error}"),
    }
}
