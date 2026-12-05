#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]

use std::error::Error;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use clap::{Parser, Subcommand};
use coldplate_engine::config::Config;
use coldplate_engine::desktop::{Ask, Desktop};
use coldplate_engine::host;
use coldplate_engine::hotkeys::Keys;
use coldplate_engine::notify::Notify;
use coldplate_engine::server::{self, Service, SocketFile};
use coldplate_engine::session::{EXPORT_THREAD, LOG_READ_THREAD, Session};
use coldplate_ipc::folders::Folders;
use coldplate_ipc::{Finish, i18n, package};

#[derive(Parser)]
#[command(name = "coldplated", version, about = "Coldplate background service")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Serve the device and the application until stopped")]
    Run {
        #[arg(
            long,
            help = "Configuration file; defaults to ~/.config/coldplate/engine.toml"
        )]
        config: Option<PathBuf>,
        #[arg(
            long,
            help = "Socket to listen on; defaults to one in the user's runtime folder"
        )]
        socket: Option<PathBuf>,
        #[arg(
            long,
            help = "Switch the hardware monitor, the automation and the audio analysis off in the configuration before starting, to find what keeps the service from running; they are switched on again one by one"
        )]
        safe_mode: bool,
    },
    #[command(about = "List what this computer can measure")]
    Sensors,
}

fn main() -> ExitCode {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        let thread = std::thread::current();
        if !matches!(thread.name(), Some(EXPORT_THREAD | LOG_READ_THREAD)) {
            std::process::abort();
        }
    }));
    let result = match Cli::parse().command {
        Command::Run {
            config,
            socket,
            safe_mode,
        } => {
            package::leave_mount();
            run(config, socket, safe_mode)
        }
        Command::Sensors => sensors(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("coldplated: {error}");
            ExitCode::FAILURE
        }
    }
}

fn sensors() -> Result<(), Box<dyn Error>> {
    let mut text = String::new();
    for sensor in host::discover_all_at_start(coldplate_ipc::Monitor::default()) {
        let reading = match sensor.read() {
            Ok(hundredths) => format!("{:.2} {}", hundredths as f64 / 100.0, sensor.unit.symbol()),
            Err(error) => format!("unreadable ({error})"),
        };
        text.push_str(&format!(
            "{:<44} {:<24} {reading}\n",
            sensor.id, sensor.name
        ));
    }
    if text.is_empty() {
        text.push_str("No sensors found.\n");
    }
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => Ok(result?),
    }
}

fn chosen_finish(config_path: &Path) -> Finish {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Window {
        icon: Finish,
    }
    config_path
        .parent()
        .and_then(|folder| std::fs::read_to_string(folder.join("ui.json")).ok())
        .and_then(|text| serde_json::from_str::<Window>(&text).ok())
        .unwrap_or_default()
        .icon
}

fn run(
    config_path: Option<PathBuf>,
    socket: Option<PathBuf>,
    safe_mode: bool,
) -> Result<(), Box<dyn Error>> {
    let config_path = config_path
        .or_else(Config::default_path)
        .ok_or("cannot tell where the configuration file is: HOME is not set")?;
    let config = Config::load_or_default(&config_path)?;
    i18n::set_language(i18n::language_for(&config.service.language));
    let notify = Notify::from_env();
    let mut watch = package::Watch::new();
    if let Some(look) = package::Look::now()
        && !look.standing().may_drive()
    {
        eprintln!("coldplated: {}", package::not_chosen(&look));
        // systemd takes an exit before READY=1 for a failure and would restart the service.
        notify.ready();
        notify.stopping();
        return Ok(());
    }
    let mut config = Config::load_or_default(&config_path)?;
    let kept =
        Config::keep_newer(&config_path).map_err(|error| (Config::newer_copy(&config_path), error));
    if safe_mode {
        config.service = config.service.clone().in_safe_mode();
        config.save(&config_path)?;
    }
    let folders =
        Folders::current().ok_or("cannot tell where to keep profiles: HOME is not set")?;
    let socket = socket
        .or_else(coldplate_ipc::socket_path)
        .ok_or("cannot tell where to listen: XDG_RUNTIME_DIR is not set")?;

    let mut sensors = host::discover_all_at_start(config.service.monitor);
    coldplate_engine::session::offered(&mut sensors, &config, &[]);
    for (index, source) in config.software_sensors.iter().enumerate() {
        let Some(id) = source else {
            continue;
        };
        match sensors.iter().find(|sensor| &sensor.id == id) {
            Some(sensor) => eprintln!("soft{} <- {} ({id})", index + 1, sensor.name),
            None => eprintln!(
                "soft{}: this machine has no sensor {id:?}; it stays without a value",
                index + 1
            ),
        }
    }

    let stop = Arc::new(AtomicBool::new(false));
    for signal in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&stop))?;
    }

    let listener = server::bind(&socket)?;
    let _socket_file = SocketFile(socket.clone());
    eprintln!("listening at {}", socket.display());
    let (sender, commands) = mpsc::channel();
    server::accept_clients(listener, sender.clone());

    let finish = chosen_finish(&config_path);
    let mut session = Session::new(
        config,
        Some(config_path),
        folders,
        server::host_sensor_infos(&sensors),
        Box::new(coldplate_engine::effects::System::default()),
    );
    if safe_mode {
        // i18n: a line of the event log
        session.note(&i18n::tr(
            "Started in safe mode: the hardware monitor, the automation and the audio analysis are switched off.",
        ));
    }
    match kept {
        Ok(Some(folder)) => session.kept_newer(folder),
        Ok(None) => {}
        Err((folder, error)) => {
            session.note(&coldplate_ipc::newer_settings_uncopied_text(
                &folder, &error,
            ));
        }
    }
    let keys = Keys::start({
        let sender = sender.clone();
        move |report| {
            let _ = sender.send(server::Command::Hotkeys(report));
        }
    });
    coldplate_engine::sleep::watch({
        let sender = sender.clone();
        move |told| sender.send(server::Command::Sleep(told)).is_ok()
    });
    let web = sender.clone();
    let ask: Ask = Arc::new(move |asked| {
        let _ = sender.send(server::Command::Desktop(asked));
    });
    let desktop = Desktop::start(&ask, finish);
    Service::new(session, sensors, commands, stop)
        .with_hotkeys(keys)
        .with_desktop(desktop)
        .with_notify(notify)
        .with_web(web)
        .with_release(move || {
            if !watch.changed() {
                return None;
            }
            let look = package::Look::read()?;
            (!look.standing().may_drive()).then(|| {
                // i18n: a line of the event log; {0} is "AppImage" or "Flatpak"
                i18n::trf(
                    "Coldplate is now set to use the {0}; this service stops and leaves the device to it.",
                    &[&look.own.other().name()],
                )
            })
        })
        .run();
    eprintln!("stopped");
    Ok(())
}
