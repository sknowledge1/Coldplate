#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]

use std::error::Error;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use clap::{Parser, Subcommand};
use coldplate_engine::config::Config;
use coldplate_engine::desktop::{Ask, Desktop};
use coldplate_engine::effects::{Doer as _, Note, Shown, System};
use coldplate_engine::host;
use coldplate_engine::hotkeys::Keys;
use coldplate_engine::notify::Notify;
use coldplate_engine::server::{self, Service, SocketFile, Waiting};
use coldplate_engine::session::{EXPORT_THREAD, LOG_READ_THREAD, Session};
use coldplate_ipc::folders::{Folders, Held, Machine};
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

struct Folder {
    _held: Option<Held>,
    earlier: Vec<server::Command>,
    waited: bool,
    from_elsewhere: bool,
}

fn wait_for_a_yes(
    folders: &Folders,
    commands: &mpsc::Receiver<server::Command>,
    stop: &AtomicBool,
    notify: &mut Notify,
    watch: &mut package::Watch,
) -> Option<Vec<server::Command>> {
    let reason = package::from_another_computer();
    eprintln!("coldplated: waiting: {reason}");
    notify.ready();
    System::default().notify(&Note {
        source: "service",
        // i18n: the title of a notification
        title: &i18n::tr("Coldplate waits for your answer"),
        // i18n: the text of a notification
        text: &i18n::tr(
            "Its settings were last used on another computer. Open Coldplate to use them here; until then it leaves the device alone.",
        ),
        category: coldplate_ipc::Category::Warning,
        marked: false,
        shown: Shown::Stays,
    });
    server::hold_back(commands, &reason, || {
        notify.alive(Instant::now());
        if stop.load(Ordering::Relaxed) {
            return Waiting::Leave;
        }
        if watch.changed() && package::Look::read().is_some_and(|look| !look.standing().may_drive())
        {
            return Waiting::Leave;
        }
        match folders.machine() {
            Machine::Other => Waiting::Wait,
            Machine::This | Machine::Unmarked => Waiting::Go,
        }
    })
}

fn hold_folder(
    folders: &Folders,
    commands: &mpsc::Receiver<server::Command>,
    stop: &AtomicBool,
    notify: &mut Notify,
    watch: &mut package::Watch,
) -> Option<Folder> {
    let at_once = |held| Folder {
        _held: held,
        earlier: Vec::new(),
        waited: false,
        from_elsewhere: false,
    };
    match folders.hold() {
        Ok(Some(held)) => return Some(at_once(Some(held))),
        Ok(None) => {}
        Err(error) => {
            eprintln!(
                "coldplated: cannot lock {}: {error}",
                folders.lock.display()
            );
            return Some(at_once(None));
        }
    }
    let reason = package::settings_held();
    eprintln!("coldplated: waiting: {reason}");
    notify.ready();
    let mut held = None;
    let earlier = server::hold_back(commands, &reason, || {
        notify.alive(Instant::now());
        if stop.load(Ordering::Relaxed) {
            return Waiting::Leave;
        }
        if watch.changed() && package::Look::read().is_some_and(|look| !look.standing().may_drive())
        {
            return Waiting::Leave;
        }
        match folders.hold() {
            Ok(None) => Waiting::Wait,
            Ok(lock) => {
                held = lock;
                Waiting::Go
            }
            Err(_) => Waiting::Go,
        }
    })?;
    Some(Folder {
        _held: held,
        earlier,
        waited: true,
        from_elsewhere: false,
    })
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
    let mut notify = Notify::from_env();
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
    let folders =
        Folders::current().ok_or("cannot tell where to keep profiles: HOME is not set")?;
    let socket = socket
        .or_else(coldplate_ipc::socket_path)
        .ok_or("cannot tell where to listen: XDG_RUNTIME_DIR is not set")?;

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

    let Some(mut folder) = hold_folder(&folders, &commands, &stop, &mut notify, &mut watch) else {
        notify.ready();
        notify.stopping();
        return Ok(());
    };
    loop {
        match folders.machine() {
            Machine::This => break,
            Machine::Unmarked => {
                if let Err(error) = folders.mark_machine() {
                    eprintln!(
                        "coldplated: cannot write {}: {error}",
                        folders.machine_file().display()
                    );
                }
                break;
            }
            Machine::Other => {
                let Some(meanwhile) =
                    wait_for_a_yes(&folders, &commands, &stop, &mut notify, &mut watch)
                else {
                    notify.stopping();
                    return Ok(());
                };
                folder.earlier.extend(meanwhile);
                folder.from_elsewhere = true;
            }
        }
    }

    let mut config = Config::load_or_default(&config_path)?;
    let kept =
        Config::keep_newer(&config_path).map_err(|error| (Config::newer_copy(&config_path), error));
    if safe_mode {
        config.service = config.service.clone().in_safe_mode();
        config.save(&config_path)?;
    }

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

    let finish = chosen_finish(&config_path);
    let mut session = Session::new(
        config,
        Some(config_path),
        folders,
        server::host_sensor_infos(&sensors),
        Box::new(coldplate_engine::effects::System::default()),
    );
    if folder.from_elsewhere {
        // i18n: a line of the event log
        session.note(&i18n::tr(
            "These settings were last used on another computer; they are used here now, as chosen in the window.",
        ));
    }
    if folder.waited {
        // i18n: a line of the event log
        session.note(&i18n::tr(
            "This service waited until another Coldplate service had stopped.",
        ));
    }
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
        .with_earlier(folder.earlier)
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
