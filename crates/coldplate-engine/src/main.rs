#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]
#![deny(clippy::disallowed_methods)]

use std::cell::Cell;
use std::error::Error;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use coldplate_engine::config::Config;
use coldplate_engine::crash;
use coldplate_engine::desktop::{Ask, Desktop};
use coldplate_engine::effects::{Doer as _, Note, Shown, System};
use coldplate_engine::host;
use coldplate_engine::hotkeys::Keys;
use coldplate_engine::notify::Notify;
use coldplate_engine::server::{self, Release, Service, SocketFile, Waiting};
use coldplate_engine::session::{EXPORT_THREAD, LOG_READ_THREAD, Session};
use coldplate_engine::update::{self, Told};
use coldplate_ipc::folders::{self, Folders, Held, Machine, Place};
use coldplate_ipc::taking;
use coldplate_ipc::{Finish, i18n, package};

#[cfg(test)]
mod commands_run;
mod supervise;
mod telemetry;

const QUIET_START: Duration = Duration::from_secs(4);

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
            help = "Configuration file; defaults to settings/engine.toml in Coldplate's folder"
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
        #[arg(long, value_name = "SERIAL", value_parser = coldplate_device::octo::parse_serial, help = "Use only the OCTO with this USB serial number for this service run")]
        octo: Option<String>,
    },
    #[command(about = "List what this computer can measure")]
    Sensors,
}

fn main() -> ExitCode {
    update::keep_mount_to_itself();
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        let thread = std::thread::current();
        if !matches!(
            thread.name(),
            Some(EXPORT_THREAD | LOG_READ_THREAD | telemetry::THREAD | update::SERVICE_THREAD)
        ) {
            crash::write(panic, thread.name().unwrap_or("unnamed"));
            std::process::abort();
        }
    }));
    let result = match Cli::parse().command {
        Command::Run {
            config,
            socket,
            safe_mode,
            octo,
        } => {
            if supervise::wanted(safe_mode) {
                supervise::run().map_err(Into::into)
            } else {
                package::leave_mount(update::keep_files_here);
                let tried = !safe_mode
                    && update::trial::run(socket.as_deref()).unwrap_or_else(|error| {
                        eprintln!("coldplated: cannot try this version first: {error}");
                        false
                    });
                match (!tried).then(|| run(config, socket, safe_mode, octo)) {
                    Some(Ok(Some(socket))) => update::switch(&socket).map_err(Into::into),
                    Some(Err(error)) => Err(error),
                    Some(Ok(None)) | None => Ok(()),
                }
            }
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

fn updates_wanted(ui: &Path) -> bool {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "kebab-case")]
    struct Window {
        #[serde(default = "on")]
        check_updates: bool,
    }
    fn on() -> bool {
        true
    }
    match std::fs::read_to_string(ui) {
        Ok(text) => serde_json::from_str::<Window>(&text).is_ok_and(|window| window.check_updates),
        Err(error) => {
            error.kind() == io::ErrorKind::NotFound && ui.parent().is_some_and(Path::is_dir)
        }
    }
}

struct Waits<'a> {
    commands: &'a server::Inbox,
    stop: &'a AtomicBool,
    notify: Notify,
    watch: package::Watch,
    earlier: Vec<server::Command>,
}

impl Waits<'_> {
    fn wait(&mut self, reason: &str, mut waiting: impl FnMut() -> bool) -> bool {
        eprintln!("coldplated: waiting: {reason}");
        self.notify.ready();
        let (notify, watch, stop) = (&mut self.notify, &mut self.watch, self.stop);
        let meanwhile = server::hold_back(self.commands, reason, || {
            notify.alive(Instant::now());
            if stop.load(Ordering::Relaxed) {
                return Waiting::Leave;
            }
            if watch.changed()
                && package::Look::read().is_some_and(|look| !look.standing().may_drive())
            {
                return Waiting::Leave;
            }
            if waiting() {
                Waiting::Wait
            } else {
                Waiting::Go
            }
        });
        match meanwhile {
            Some(meanwhile) => {
                self.earlier.extend(meanwhile);
                true
            }
            None => {
                self.notify.stopping();
                false
            }
        }
    }
}

fn tell(title: &str, text: &str) {
    System::default().notify(&Note {
        source: "service",
        title,
        text,
        category: coldplate_ipc::Category::Warning,
        marked: false,
        shown: Shown::Stays,
    });
}

fn hold(folders: &Folders, waits: &mut Waits, notes: &mut Vec<String>) -> Option<Option<Held>> {
    match folders.hold() {
        Ok(Some(held)) => return Some(Some(held)),
        Ok(None) => {}
        Err(error) => {
            eprintln!(
                "coldplated: cannot lock {}: {error}",
                folders.lock.display()
            );
            return Some(None);
        }
    }
    let mut held = None;
    let went_on = waits.wait(&package::settings_held(), || match folders.hold() {
        Ok(None) => true,
        Ok(lock) => {
            held = lock;
            false
        }
        Err(_) => false,
    });
    // i18n: a line of the event log
    notes.push(i18n::tr(
        "This service waited until another Coldplate service had stopped.",
    ));
    went_on.then_some(held)
}

fn take_old(own: &Folders, shared: &Folders, may_take: bool, notes: &mut Vec<String>) -> bool {
    let kind = package::Kind::own().map_or("source", package::Kind::slug);
    let taken = if may_take {
        taking::take(own, shared, kind)
    } else {
        Ok(taking::Taken::Nothing)
    };
    let taken = taken.and_then(|taken| {
        folders::Note::write(own, shared)?;
        Ok(taken)
    });
    match taken {
        Ok(taken) => notes.extend(taking::told(&taken, shared)),
        Err(error) => {
            eprintln!(
                "coldplated: cannot move the settings to {}: {error}",
                shared.root.display()
            );
            // i18n: a line of the event log; {0} is a folder, {1} says what went wrong
            notes.push(i18n::trf(
                "Cannot move the settings to {0}: {1}. They stay where they were and are used from there.",
                &[&shared.root.display(), &error],
            ));
            return false;
        }
    }
    true
}

fn followed(config: Option<&Path>, own: Option<&Folders>, folders: &Folders) -> Option<PathBuf> {
    let config = config?;
    Some(
        own.and_then(|own| taking::moved_setting(config, own, folders))
            .unwrap_or_else(|| config.to_path_buf()),
    )
}

fn run(
    config_path: Option<PathBuf>,
    socket: Option<PathBuf>,
    safe_mode: bool,
    octo: Option<String>,
) -> Result<Option<PathBuf>, Box<dyn Error>> {
    const NO_HOME: &str = "cannot tell where to keep settings: HOME is not set";
    let mut folders = Folders::current().ok_or(NO_HOME)?;
    let own = Folders::own().filter(|_| Folders::place() != Place::Named);
    i18n::set_language(i18n::system_language());
    let notify = Notify::from_env();
    if let Some(look) = package::Look::now()
        && !look.standing().may_drive()
    {
        eprintln!("coldplated: {}", package::not_chosen(&look));
        notify.ready();
        notify.stopping();
        return Ok(None);
    }
    let socket = socket
        .or_else(coldplate_ipc::socket_path)
        .ok_or("cannot tell where to listen: XDG_RUNTIME_DIR is not set or not absolute")?;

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
    let (sender, commands) = server::channel();
    server::accept_clients(listener, sender.clone())?;

    let mut waits = Waits {
        commands: &commands,
        stop: &stop,
        notify,
        watch: package::Watch::new(),
        earlier: Vec::new(),
    };
    let mut notes = Vec::new();
    let may_take = package::may_take();
    let shared = Folders::shared().filter(|shared| {
        own.as_ref()
            .is_some_and(|own| may_take || !taking::has_old(own, shared))
    });
    if let (Some(own), Some(shared)) = (&own, &shared)
        && shared.missing(own)
    {
        let folder = shared.root.display();
        let closed = !coldplate_ipc::sandbox::folder_open(&shared.root);
        tell(
            // i18n: the title of a notification
            &i18n::tr("Coldplate waits for its settings folder"),
            &if closed {
                // i18n: the text of a notification; {0} is a folder
                i18n::trf(
                    "This Flatpak may no longer reach {0}. Coldplate leaves the device alone; open it to see what to do.",
                    &[&folder],
                )
            } else {
                // i18n: the text of a notification; {0} is a folder
                i18n::trf(
                    "{0} is missing. Coldplate leaves the device alone until the folder is back.",
                    &[&folder],
                )
            },
        );
        let reason = if closed {
            package::folder_closed(&shared.root)
        } else {
            package::folder_missing(&shared.root)
        };
        if !waits.wait(&reason, || shared.missing(own)) {
            return Ok(None);
        }
        // i18n: a line of the event log; {0} is a folder
        notes.push(i18n::trf(
            "This service waited until the settings folder {0} was back.",
            &[&folder],
        ));
    }
    if let Some(shared) = &shared {
        folders = shared.clone();
    }
    let Some(mut held) = hold(&folders, &mut waits, &mut notes) else {
        return Ok(None);
    };
    if let (Some(own), Some(shared)) = (&own, &shared)
        && !take_old(own, shared, may_take, &mut notes)
    {
        coldplate_ipc::settings::read(&shared.settings)?;
        folders = own.clone();
        drop(held);
        let Some(again) = hold(&folders, &mut waits, &mut notes) else {
            return Ok(None);
        };
        held = again;
    }
    let _held = held;
    crash::keep_beside(&folders.state);
    match taking::bring_back(&folders) {
        Ok(Some(kept)) => notes.push(taking::told_back(&kept)),
        Ok(None) => {}
        // i18n: a line of the event log; {0} is a folder, {1} says what went wrong
        Err(error) => notes.push(i18n::trf(
            "Cannot bring back the settings in {0}: {1}. The current ones stay in use.",
            &[&taking::newer_folder(&folders).display(), &error],
        )),
    }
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
                tell(
                    // i18n: the title of a notification
                    &i18n::tr("Coldplate waits for your answer"),
                    // i18n: the text of a notification
                    &i18n::tr(
                        "Its settings were last used on another computer. Open Coldplate to use them here; until then it leaves the device alone.",
                    ),
                );
                if !waits.wait(&package::from_another_computer(), || {
                    folders.machine() == Machine::Other
                }) {
                    return Ok(None);
                }
                // i18n: a line of the event log
                notes.push(i18n::tr(
                    "These settings were last used on another computer; they are used here now, as chosen in the window.",
                ));
            }
        }
    }
    let config_path = match (
        followed(config_path.as_deref(), own.as_ref(), &folders),
        config_path,
    ) {
        (Some(followed), Some(given)) if given != followed => {
            eprintln!(
                "coldplated: {} is in the older settings folder; using {}",
                given.display(),
                followed.display()
            );
            followed
        }
        (followed, _) => followed.unwrap_or_else(|| folders.engine_file()),
    };
    let mut config = Config::load_or_default(&config_path)?;
    i18n::set_language(i18n::language_for(&config.service.language));
    let kept =
        Config::keep_newer(&config_path).map_err(|error| (Config::newer_copy(&config_path), error));
    if safe_mode {
        if let Some(mark) = folders::own_mark()
            && let Some(entry) = config.accounts.home_assistant.get_mut(&mark)
        {
            entry.access.control = false;
            entry.access.values = false;
        }
        config.service = config.service.clone().in_safe_mode();
        config.save(&config_path)?;
    }

    let monitor = config.service.monitor;
    let graphics = host::ask_graphics(monitor);
    if let Some(listing) = &graphics
        && !listing.answers_within(QUIET_START)
        && !waits.wait(
            // i18n: why the OCTO cannot be used, after "No OCTO can be used right now:"
            &i18n::tr("the service waits for the graphics driver"),
            || !listing.answers_within(Duration::ZERO),
        )
    {
        return Ok(None);
    }
    let Waits {
        notify,
        mut watch,
        earlier,
        ..
    } = waits;
    let mut sensors = host::discover_with(monitor, graphics);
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

    let schedule = folders.state.with_file_name("telemetry");
    let finish = chosen_finish(&config_path);
    let ui = config_path.with_file_name("ui.json");
    let mut session = Session::new(
        config,
        Some(config_path),
        folders,
        server::host_sensor_infos(&sensors),
        Box::new(coldplate_engine::effects::System::default()),
    );
    if let Some(serial) = octo {
        session.fix_octo(serial)?;
    }
    session.set_mark(folders::own_mark());
    for note in &notes {
        session.note(note);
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
    session.bring_exports(&taking::older_exports());
    let keys = Keys::start({
        let sender = sender.clone();
        move |report| {
            let _ = sender.send(server::Command::Hotkeys(report, Instant::now()));
        }
    });
    coldplate_engine::sleep::watch({
        let sender = sender.clone();
        move |told| sender.send(server::Command::Sleep(told))
    });
    let web = sender.clone();
    let (updated, clients) = (sender.clone(), sender.clone());
    let ask: Ask = Arc::new(move |asked| {
        let _ = sender.send(server::Command::Desktop(asked, Instant::now()));
    });
    let desktop = Desktop::start(&ask, finish);
    telemetry::start(Arc::clone(&stop), schedule);
    let due: Arc<Mutex<Option<String>>> = Arc::default();
    update::start_in_service(
        Arc::clone(&stop),
        move || updates_wanted(&ui),
        {
            let clients = clients.clone();
            move || safe_mode || clients.in_use()
        },
        {
            let due = Arc::clone(&due);
            move |told| {
                let text = match told {
                    // i18n: a line of the event log; {0} is a version number
                    Told::Installed(version) => i18n::trf(
                        "Coldplate {0} is installed. This service restarts to use it once no window is open.",
                        &[&version],
                    ),
                    // i18n: a line of the event log; {0} is a version number
                    Told::Refused(version) => i18n::trf(
                        "Coldplate {0} is installed, but its service did not start. This one goes on until the computer restarts.",
                        &[&version],
                    ),
                    Told::WentBack(version) => {
                        // i18n: a line of the event log and the text of a notification; {0} and {1} are version numbers
                        let text = i18n::trf(
                            "Coldplate {0} did not start properly, so Coldplate {1} runs again. The newer version is not installed by itself again.",
                            &[&version, &env!("CARGO_PKG_VERSION")],
                        );
                        // i18n: the title of a notification
                        tell(&i18n::tr("The update did not work"), &text);
                        text
                    }
                    Told::Switch(version) => {
                        *due.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(version.to_string());
                        return;
                    }
                };
                let _ = updated.send(server::Command::Note(text));
            }
        },
    );
    let switching = Rc::new(Cell::new(false));
    let switched = Rc::clone(&switching);
    let stopped = Arc::clone(&stop);
    Service::new(session, sensors, stop)
        .with_instances(!safe_mode)
        .with_hotkeys(keys)
        .with_desktop(desktop)
        .with_notify(notify)
        .with_web(web)
        .with_release(move |can_hand_over| {
            if can_hand_over
                && !clients.in_use()
                && let Some(version) = due.lock().unwrap_or_else(PoisonError::into_inner).take()
            {
                switched.set(true);
                return Some(Release {
                    // i18n: a line of the event log; {0} is a version number
                    why: i18n::trf("This service restarts as Coldplate {0}.", &[&version]),
                    comes_back: true,
                });
            }
            if !watch.changed() {
                return None;
            }
            let look = package::Look::read()?;
            (!look.standing().may_drive()).then(|| Release {
                // i18n: a line of the event log; {0} is "AppImage" or "Flatpak"
                why: i18n::trf(
                    "Coldplate is now set to use the {0}; this service stops and leaves the device to it.",
                    &[&look.own.other().name()],
                ),
                comes_back: false,
            })
        })
        .run(commands, earlier);
    eprintln!("stopped");
    Ok((switching.get() && !stopped.load(Ordering::Relaxed)).then_some(socket))
}
