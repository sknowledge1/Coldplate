mod activation;
mod appearance;
mod background;
mod bench;
mod chart;
mod choice;
mod client;
mod clipboard;
mod collector;
mod controller;
mod date_format;
mod demo;
mod desktop;
mod files;
mod firewall;
mod firmware;
mod icon;
mod instance;
mod logchart;
mod motion;
mod pages;
mod placement;
mod region;
mod screenshot;
mod shortcuts;
mod snapshot;
mod taskbar;
mod units;
mod update;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use clap::{Parser, ValueEnum};
use coldplate_engine::update::Updater;
use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{self, tr, trf};
use coldplate_ipc::{package, taking};
use coldplate_views::*;

use crate::client::{Backend, Deliver, Incoming};
use crate::controller::{Controller, Design};

const APP_ID: &str = "io.github.sknowledge1.Coldplate";

#[derive(Parser)]
#[command(
    name = "coldplate",
    version,
    about = "Fan and pump control for water-cooled computers"
)]
struct Cli {
    #[arg(long, help = "Show sample data instead of a device")]
    demo: bool,
    #[arg(long, hide = true, value_parser = parse_instance, conflicts_with_all = ["collect", "service", "login", "hotkey", "switch_profile", "bench", "desktop", "demo_octo_replacement", "demo_second_octo"])]
    octo_instance: Option<String>,
    #[arg(
        long,
        conflicts_with_all = ["service", "login", "hotkey", "switch_profile", "bench", "desktop", "import_page", "import_sensor", "import_backup", "page", "snapshot"],
        help = "Open the device collector. Downloads it from GitHub first if needed"
    )]
    collect: bool,
    #[arg(long, hide = true, requires = "collect")]
    wanted: Option<String>,
    #[arg(
        long,
        value_enum,
        help = "Run a frame-time test over sample data and print the result as JSON"
    )]
    bench: Option<bench::Scenario>,
    #[arg(
        long,
        default_value_t = 6.0,
        value_parser = |text: &str| number_in(text, 1.0, 3600.0),
        help = "How long the frame-time test measures, in seconds, 1 to 3600"
    )]
    seconds: f32,
    #[arg(
        long,
        default_value_t = 240.0,
        value_parser = |text: &str| number_in(text, 1.0, 1000.0),
        help = "Refresh rate of the display the test runs on, in Hz, 1 to 1000"
    )]
    refresh: f32,
    #[arg(
        long,
        default_value_t = 2,
        help = "How many copies of the sample dashboard the overview page shows"
    )]
    dashboards: usize,
    #[arg(long, value_enum, help = "Page to open")]
    page: Option<StartPage>,
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u8).range(1..=8), help = "Fan to show on the Fans page, 1 to 8 for OCTO or 1 to 4 for QUADRO")]
    fan: Option<u8>,
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u8).range(1..),
        help = "Select device N for --page other-device, overview, pump, fans, controllers, targets, presets, sensors, names, rgbpx, rgb, standby, aquabus, usb-current, display, alarms, timer or system. By default the demo shows 1 LEAKSHIELD, 2 aquaero, 3 QUADRO, 4 D5 NEXT, 5 high flow NEXT, 6 farbwerk 360, 7 aquastream ULTIMATE, 8 aquastream XT, 9 poweradjust 3, 10 high flow USB, 11 MPS, 12 farbwerk, 13 aquaero 4, 14 aquaduct mark II / III, 15 aquaduct mark IV, 16 tubemeter, 17 multiswitch and 18 AMPINEL. Use --page rgbpx --other 4 for D5 NEXT lighting. The overview can show an aquaero 5 or 6, QUADRO, D5 NEXT, LEAKSHIELD, aquastream ULTIMATE, aquastream XT, poweradjust 3, aquaero 4, high flow USB, farbwerk, AMPINEL, high flow NEXT or farbwerk 360."
    )]
    other: Option<u8>,
    #[arg(
        long,
        value_name = "PROFILE",
        help = "Make a global profile, given by its number, the active one and exit, without a window"
    )]
    switch_profile: Option<u8>,
    #[arg(
        long,
        value_name = "NAME",
        help = "Do what the hotkey of this name does and exit, without a window. Exits with status 1 if any action fails"
    )]
    hotkey: Option<String>,
    #[arg(long, help = "Run the background service instead of the window")]
    service: bool,
    #[arg(long, hide = true)]
    login: bool,
    #[arg(
        long,
        value_name = "PAGE",
        help = "Show one overview page, given by its name, on the desktop behind every other window"
    )]
    desktop: Option<String>,
    #[arg(long, hide = true, requires = "desktop")]
    desktop_chosen: bool,
    #[arg(long, help = "Save a picture of the window to this PNG file and exit")]
    snapshot: Option<PathBuf>,
    #[arg(
        long,
        value_name = "WIDTHxHEIGHT",
        default_value = "1600x1000",
        value_parser = snapshot::size,
        requires = "snapshot",
        help = "With --snapshot: the window size in whole logical pixels, from 1024x600 to 4096x4096"
    )]
    size: snapshot::Size,
    #[arg(
        long,
        value_name = "CODE",
        help = "Show the window in this language, given by its code such as de, whatever is chosen in the settings; for a look at a translation"
    )]
    language: Option<String>,
    #[arg(
        long,
        value_enum,
        help = "Show the window light or dark, whatever is chosen in the settings"
    )]
    design: Option<FixedDesign>,
    #[arg(
        long,
        value_name = "PERCENT",
        value_parser = clap::value_parser!(u32).range(50..=300),
        help = "Show the window at this zoom, whatever is chosen in the settings"
    )]
    zoom: Option<u32>,
    #[arg(
        long,
        value_name = "FILE",
        requires = "demo",
        help = "With --demo: bring this page file in over the overview page shown, as \"Import…\" does, for a look at it"
    )]
    import_page: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        requires = "demo",
        help = "With --demo: bring this virtual sensor file in, as \"Import…\" on the Virtual Sensors page does, for a look at it"
    )]
    import_sensor: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        requires = "demo",
        help = "With --demo: show this backup file as \"Import settings from file\" does before anything is written, for a look at it"
    )]
    import_backup: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        requires = "demo",
        hide = true,
        help = "With --demo: start from this engine.toml, with the automation.json and accounts.json beside it, brought up to date as the service does; exports are left out"
    )]
    demo_config: Option<PathBuf>,
    #[arg(
        long,
        value_name = "KIND",
        requires = "demo",
        hide = true,
        help = "With --demo: show the OCTO as unusable for this reason, for a look at the text"
    )]
    demo_problem: Option<DemoProblem>,
    #[arg(long, requires = "demo", conflicts_with = "demo_problem", hide = true)]
    demo_octo_replacement: bool,
    #[arg(
        long,
        requires = "demo",
        conflicts_with_all = ["demo_problem", "demo_octo_replacement"],
        hide = true
    )]
    demo_second_octo: bool,
    #[arg(
        long,
        requires = "demo",
        help = "With --demo, repeat a 20-second pattern on the OCTO water sensor, including its history"
    )]
    demo_water: Option<demo::Water>,
    #[arg(
        long,
        value_name = "STATE",
        requires = "demo",
        help = "With --demo, try --demo-aquaero shared-curve --page controllers --other 2 for two fans on one curve, or --demo-aquaero shared-target --page targets --other 2 for a shared PID controller"
    )]
    demo_aquaero: Option<DemoAquaero>,
    #[arg(
        long,
        value_name = "N",
        requires = "demo",
        value_parser = clap::value_parser!(u8).range(0..=4),
        help = "With --demo, show this many QUADROs, from 0 to 4. The default is 1"
    )]
    demo_quadros: Option<u8>,
    #[arg(
        long,
        requires = "demo",
        hide = true,
        help = "With --demo: show the note that asks for a star on GitHub, for a look at it"
    )]
    demo_star_ask: bool,
    #[arg(
        long,
        requires = "demo",
        hide = true,
        help = "With --demo: act as on a desktop without tray icons, for a look at the note that says so"
    )]
    demo_no_tray: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum DemoProblem {
    UpdateMode,
    NotAVersion,
    Silent,
    ShortStatus,
    NoHidInterface,
}

impl DemoProblem {
    fn kind(self) -> coldplate_ipc::ProblemKind {
        use coldplate_ipc::ProblemKind;
        match self {
            Self::UpdateMode => ProblemKind::UpdateMode,
            Self::NotAVersion => ProblemKind::NotAVersion { firmware: 0 },
            Self::Silent => ProblemKind::Silent,
            Self::ShortStatus => ProblemKind::ShortStatus {
                len: 300,
                firmware: Some(1016),
            },
            Self::NoHidInterface => ProblemKind::NoHidInterface { product: 0xf011 },
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum DemoAquaero {
    #[value(help = "Show an aquaero 6 at --other 2 and a read-only aquaero 5 at --other 3")]
    Pair,
    SharedPreset,
    SharedTarget,
    SharedCurve,
    #[value(help = "Let PID 2 and curve 4 read virtual sensor 1")]
    VirtualSource,
    OldFirmware,
    NoInterface,
    Silent,
}

#[derive(Clone, Copy, ValueEnum)]
enum FixedDesign {
    Light,
    Dark,
}

#[derive(Clone, Copy, ValueEnum)]
enum StartPage {
    Overview,
    QuickView,
    Analyze,
    LogSettings,
    Exports,
    VirtualSensors,
    InputValues,
    OutputActions,
    GlobalProfiles,
    Hotkeys,
    Settings,
    Service,
    Collector,
    Remote,
    AudioVideo,
    Accounts,
    Help,
    #[value(help = "Show pump control on the D5 NEXT selected by --other")]
    Pump,
    Fans,
    #[value(help = "Show the stored controllers on the aquaero selected by --other")]
    Controllers,
    #[value(
        help = "Show stored presets on the aquaero selected by --other. Try --demo --demo-aquaero shared-preset for two fans"
    )]
    Presets,
    #[value(help = "Show PID targets on the aquaero selected by --other")]
    Targets,
    #[value(
        help = "Show stored software sensors and fan assignments on the aquaero selected by --other"
    )]
    AquaeroSoftwareSensors,
    Sensors,
    #[value(
        help = "Set RGBpx on a high flow NEXT, farbwerk 360 or QUADRO selected by --other, or on the OCTO"
    )]
    Rgbpx,
    #[value(help = "Show RGB outputs of the original farbwerk selected by --other")]
    Rgb,
    Alarms,
    #[value(help = "Show the clock and relay switching times on the aquaero 4 selected by --other")]
    Timer,
    Profiles,
    System,
    #[value(help = "The navigation in sort mode, as \"Edit menu order\" leaves it")]
    MenuOrder,
    #[value(help = "Edit the names of an aquaero, high flow NEXT or QUADRO selected by --other")]
    Names,
    #[value(help = "Set the display of a high flow NEXT selected by --other")]
    Display,
    #[value(help = "Set standby on a high flow NEXT selected by --other")]
    Standby,
    #[value(
        help = "Set the aquabus address of a high flow NEXT selected by --other. A QUADRO has it on its System page"
    )]
    Aquabus,
    #[value(help = "Set the USB current limit of a high flow NEXT selected by --other")]
    UsbCurrent,
    #[value(help = "Show fans or device details for the device selected by --other")]
    OtherDevice,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Rc<RefCell<Controller>>>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static LEAVING: slint::Timer = slint::Timer::default();
}

fn start_updates(
    window: &AppWindow,
    controller: &Rc<RefCell<Controller>>,
    folders: Option<&Folders>,
) -> Rc<Updater> {
    let automatic = controller.borrow().checks_updates();
    let updates = window.global::<Updates>();
    updates.set_automatic(automatic);
    let updater = Rc::new(coldplate_engine::update::start(
        automatic,
        folders,
        |status| {
            let _ = slint::invoke_from_event_loop(move || {
                WINDOW.with(|slot| {
                    if let Some(window) = slot.borrow().as_ref().and_then(slint::Weak::upgrade) {
                        update::show(&window, &status);
                    }
                });
            });
        },
    ));
    update::show(window, &updater.status());
    updates.on_act({
        let updater = Rc::downgrade(&updater);
        move || {
            if let Some(updater) = updater.upgrade() {
                update::act(&updater);
            }
        }
    });
    updates.on_open_page({
        let updater = Rc::downgrade(&updater);
        move || {
            if let Some(updater) = updater.upgrade() {
                update::open(&updater.status().page);
            }
        }
    });
    updates.on_set_automatic({
        let updater = Rc::downgrade(&updater);
        let controller = Rc::downgrade(controller);
        let weak = window.as_weak();
        move |on| {
            let (Some(updater), Some(controller), Some(window)) =
                (updater.upgrade(), controller.upgrade(), weak.upgrade())
            else {
                return;
            };
            controller.borrow_mut().set_checks_updates(on);
            window.global::<Updates>().set_automatic(on);
            updater.set_automatic(on);
            update::show(&window, &updater.status());
        }
    });
    updater
}

fn press_landed(x: f32, y: f32) {
    let window = WINDOW.with(|slot| slot.borrow().as_ref().and_then(slint::Weak::upgrade));
    let Some(window) = window else {
        return;
    };
    let asked = || !window.global::<Octo>().get_alarm_question().is_empty();
    let asked_before = asked();
    let press = window.global::<Press>();
    press.invoke_at(x, y);
    slint::platform::update_timers_and_animations();
    press.set_asking(asked() && !asked_before);
    if press.get_asking() && !press.get_held() {
        window
            .window()
            .dispatch_event(slint::platform::WindowEvent::PointerExited);
    }
}

fn collect(cli: &Cli) -> ! {
    i18n::set_language(i18n::language_for(
        cli.language.as_deref().unwrap_or_default(),
    ));
    collector::Alone {
        demo: cli.demo,
        design: cli.design.map(|scheme| match scheme {
            FixedDesign::Light => "light",
            FixedDesign::Dark => "dark",
        }),
        wanted: cli.wanted.clone(),
    }
    .run()
}

fn leave(controller: &Rc<RefCell<Controller>>) -> bool {
    if LEAVING.with(slint::Timer::running) {
        return false;
    }
    controller.borrow_mut().edit_finished();
    let started = Instant::now();
    let gave_up = {
        let mut controller = controller.borrow_mut();
        [controller.finish_quadro(), controller.finish_aquaero()]
    };
    let waits = move |controller: &Controller| {
        let within = |seconds| started.elapsed() < Duration::from_secs(seconds);
        let [quadro, aquaero] = gave_up;
        controller.page_rename_waits() && within(3)
            || (!quadro && controller.quadro_change_waits()
                || !aquaero && controller.aquaero_change_waits())
                && within(20)
    };
    // One line shows at a time, so the next close names what the other device lost.
    let lost = move |controller: &mut Controller| {
        let [quadro, aquaero] = gave_up;
        !quadro && controller.quadro_change_lost() || !aquaero && controller.aquaero_change_lost()
    };
    if !waits(&controller.borrow()) {
        if lost(&mut controller.borrow_mut()) {
            return false;
        }
        let _ = slint::quit_event_loop();
        return true;
    }
    let controller = Rc::downgrade(controller);
    let look = Duration::from_millis(20);
    LEAVING.with(|timer| {
        timer.start(slint::TimerMode::Repeated, look, move || {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            if waits(&controller.borrow()) {
                return;
            }
            LEAVING.with(slint::Timer::stop);
            let mut controller = controller.borrow_mut();
            let refused = controller.page_rename_refused();
            let lost = lost(&mut controller);
            if !refused && !lost {
                let _ = slint::quit_event_loop();
            }
        });
    });
    false
}

fn hear(heard: shortcuts::Heard) {
    use shortcuts::{Action, Heard};
    let window = WINDOW.with(|slot| slot.borrow().as_ref().and_then(slint::Weak::upgrade));
    let Some(window) = window else {
        return;
    };
    CONTROLLER.with(|slot| {
        let Some(controller) = slot.borrow().as_ref().map(Rc::clone) else {
            return;
        };
        match heard {
            Heard::Action(Action::Quit) => {
                leave(&controller);
            }
            Heard::Action(Action::CloseWindow) => {
                window
                    .window()
                    .dispatch_event(slint::platform::WindowEvent::CloseRequested);
            }
            Heard::Action(Action::Help | Action::Settings)
                if !window.global::<Octo>().get_alarm_question().is_empty() => {}
            Heard::Action(action) => controller.borrow_mut().act(action),
            Heard::Captured(binding) => controller.borrow_mut().captured(binding),
            Heard::Zoom(steps) => controller.borrow_mut().zoom_by(steps),
            Heard::Focus(on) => window.global::<App>().set_focused(on),
        }
    });
}

fn window_controls(window: &AppWindow) {
    use slint::winit_030::WinitWindowAccessor as _;
    use slint::winit_030::winit::dpi::PhysicalPosition;
    let weak = window.as_weak();
    window.global::<App>().on_window_menu(move |x, y| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let scale = f64::from(window.window().scale_factor());
        let at = PhysicalPosition::new(f64::from(x) * scale, f64::from(y) * scale);
        window
            .window()
            .with_winit_window(|winit| winit.show_window_menu(at));
    });
    let weak = window.as_weak();
    window.global::<App>().on_minimise_window(move || {
        if let Some(window) = weak.upgrade() {
            window
                .window()
                .with_winit_window(|winit| winit.set_minimized(true));
        }
    });
    let weak = window.as_weak();
    window.global::<App>().on_close_window(move || {
        if let Some(window) = weak.upgrade() {
            window
                .window()
                .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        }
    });
}

fn raise_window(token: Option<String>) {
    use slint::winit_030::WinitWindowAccessor as _;
    WINDOW.with(|slot| {
        let Some(window) = slot.borrow().as_ref().and_then(slint::Weak::upgrade) else {
            return;
        };
        activation::keep(token);
        let shown = window.window().is_visible();
        let result = if !shown {
            window.show()
        } else if activation::on_wayland() {
            shortcuts::system_scale_before_hiding(window.window());
            window.hide().and_then(|()| window.show())
        } else {
            activation::keep(None);
            window
                .window()
                .with_winit_window(|window| window.focus_window());
            Ok(())
        };
        if let Err(error) = result {
            eprintln!("coldplate: cannot show the window: {error}");
        }
    });
}

fn deliverer() -> Deliver {
    Arc::new(|incoming: Incoming| {
        let _ = slint::invoke_from_event_loop(move || {
            CONTROLLER.with(|slot| {
                if let Some(controller) = slot.borrow().as_ref() {
                    controller.borrow_mut().handle(incoming);
                }
            });
        });
    })
}

const DEFAULT_RENDERER: &str = "vello";

fn choose_renderer() -> Result<String, slint::PlatformError> {
    if let Ok(backend) = std::env::var("SLINT_BACKEND") {
        return Ok(backend);
    }
    let platform = clipboard::Platform::new(DEFAULT_RENDERER, activation::attributes)?;
    slint::platform::set_platform(Box::new(platform))
        .map_err(slint::PlatformError::SetPlatformError)?;
    Ok(format!("winit-{DEFAULT_RENDERER}"))
}

const DEMO_PATIENCE: Duration = Duration::from_secs(15);
const SNAPSHOT_DELAY: Duration = Duration::from_millis(1500);
const FOLDER_PATIENCE: Duration = Duration::from_secs(10);
const VERSION_PATIENCE: Duration = Duration::from_secs(2);
const QUIT_PATIENCE: Duration = Duration::from_secs(5);
const UNATTENDED_PATIENCE: Duration = Duration::from_secs(60);

fn number_in(text: &str, low: f32, high: f32) -> Result<f32, String> {
    text.parse::<f32>()
        .ok()
        .filter(|value| (low..=high).contains(value))
        .ok_or_else(|| format!("must be a number from {low} to {high}"))
}

fn ask_service(request: &coldplate_ipc::Request) -> Result<(), String> {
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;

    use coldplate_ipc::{Event, MOST_EVENT_LINE, read_message, write_message};

    let path = coldplate_ipc::socket_path().ok_or("XDG_RUNTIME_DIR is not set or not absolute")?;
    let stream = UnixStream::connect(&path)
        .map_err(|error| format!("the Coldplate service is not running ({error})"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    write_message(&stream, request).map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(stream);
    loop {
        match read_message::<Event>(&mut reader, MOST_EVENT_LINE) {
            Ok(Some(Event::Done)) => return Ok(()),
            Ok(Some(Event::Failed { message })) => return Err(message),
            Ok(Some(_)) => {}
            Ok(None) => return Err("the service closed the connection".to_string()),
            Err(error) => return Err(format!("no answer from the service: {error}")),
        }
    }
}

struct Running;

static ASKED_TO_QUIT: AtomicBool = AtomicBool::new(false);

impl taking::Service for Running {
    fn answers(&self) -> bool {
        coldplate_ipc::socket_path()
            .is_some_and(|path| std::os::unix::net::UnixStream::connect(path).is_ok())
    }

    fn stop_if_from_before(&self) -> Option<bool> {
        use std::io::BufReader;
        use std::os::unix::net::UnixStream;

        use coldplate_ipc::{Event, MOST_EVENT_LINE, Request, read_message, write_message};

        let stream = UnixStream::connect(coldplate_ipc::socket_path()?).ok()?;
        stream.set_read_timeout(Some(VERSION_PATIENCE)).ok()?;
        write_message(&stream, &Request::Subscribe).ok()?;
        let mut until = Instant::now() + VERSION_PATIENCE;
        let mut asked = false;
        let mut reader = BufReader::new(stream);
        while Instant::now() < until {
            match read_message::<Event>(&mut reader, MOST_EVENT_LINE) {
                Ok(Some(Event::Hello { protocol, .. }))
                    if protocol >= coldplate_ipc::FOLDER_SINCE =>
                {
                    return Some(false);
                }
                Ok(Some(Event::Hello { .. })) if !asked => {
                    write_message(reader.get_ref(), &Request::Quit).ok()?;
                    reader
                        .get_ref()
                        .set_read_timeout(Some(QUIT_PATIENCE))
                        .ok()?;
                    asked = true;
                    until = Instant::now() + QUIT_PATIENCE;
                }
                Ok(Some(Event::Done)) if asked => {
                    ASKED_TO_QUIT.store(true, Ordering::Relaxed);
                    return Some(true);
                }
                Ok(Some(Event::Failed { .. })) if asked => break,
                Ok(Some(_)) => {}
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {}
                _ => break,
            }
        }
        None
    }

    fn stop(&self) -> bool {
        ask_service(&coldplate_ipc::Request::Quit).is_ok()
    }
}

pub fn service_pid() -> Option<u32> {
    use std::os::fd::AsRawFd as _;

    let stream = std::os::unix::net::UnixStream::connect(coldplate_ipc::socket_path()?).ok()?;
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the descriptor is open while the stream lives, and the buffer is a ucred of the size given.
    let read = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &raw mut size,
        )
    };
    u32::try_from(peer.pid)
        .ok()
        .filter(|pid| read == 0 && *pid > 0)
}

fn serve_after_quit() {
    if !ASKED_TO_QUIT.load(Ordering::Relaxed) {
        return;
    }
    let (told, heard) = std::sync::mpsc::channel();
    let _client = client::start(Arc::new(move |incoming| {
        if let Incoming::Event(coldplate_ipc::Event::Hello { protocol, .. }) = incoming
            && protocol >= coldplate_ipc::FOLDER_SINCE
        {
            let _ = told.send(());
        }
    }));
    let _ = heard.recv_timeout(UNATTENDED_PATIENCE);
}

fn settled(moves: bool) -> taking::Start {
    taking::settle(
        package::Kind::own().map_or("source", package::Kind::slug),
        FOLDER_PATIENCE,
        moves && package::may_take(),
        &Running,
    )
}

pub fn service_in_the_way() -> bool {
    taking::in_the_way(package::may_take(), &Running)
}

pub fn start_again() -> std::io::Error {
    use std::os::unix::process::CommandExt as _;

    match std::env::current_exe() {
        Ok(program) => package::own_program(program)
            .args(std::env::args_os().skip(1).filter(|word| word != "--login"))
            .exec(),
        Err(error) => error,
    }
}

fn run_service() {
    use std::io::IsTerminal as _;
    use std::os::unix::process::CommandExt as _;

    use coldplate_ipc::service_start::{Start, by_systemd};

    if !std::io::stdin().is_terminal() {
        let mut start = by_systemd(false);
        let until = std::time::Instant::now() + FOLDER_PATIENCE;
        while start == Start::Stopping && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_secs(1));
            start = by_systemd(false);
        }
        if start != Start::Unavailable {
            return;
        }
    }
    let error = package::own_program(coldplate_ipc::service_start::beside())
        .arg("run")
        .exec();
    eprintln!("coldplate: cannot start the service: {error}");
    std::process::exit(1);
}

fn parse_instance(serial: &str) -> Result<String, String> {
    coldplate_proto::octo::valid_serial(serial)
        .then(|| serial.to_owned())
        .ok_or_else(|| tr("Check the OCTO serial number."))
}

fn main() -> Result<(), slint::PlatformError> {
    coldplate_engine::update::keep_mount_to_itself();
    let token = activation::from_environment();
    let cli = Cli::parse();
    let other = matches!(
        cli.page,
        Some(
            StartPage::OtherDevice
                | StartPage::Rgb
                | StartPage::Names
                | StartPage::Display
                | StartPage::Standby
                | StartPage::Timer
                | StartPage::Aquabus
                | StartPage::UsbCurrent
                | StartPage::Pump
                | StartPage::Controllers
                | StartPage::Targets
                | StartPage::Presets
                | StartPage::AquaeroSoftwareSensors
        )
    ) || (cli.other.is_some()
        && matches!(
            cli.page,
            Some(
                StartPage::Fans
                    | StartPage::Sensors
                    | StartPage::System
                    | StartPage::Rgbpx
                    | StartPage::Alarms
                    | StartPage::Profiles
            )
        ));
    if other
        && cli
            .fan
            .is_some_and(|fan| usize::from(fan) > coldplate_proto::quadro::Fan::COUNT)
    {
        eprintln!("coldplate: a QUADRO has four fans. Choose a fan from 1 to 4.");
        std::process::exit(2);
    }

    if cli.login {
        if package::Look::read().is_some_and(|look| !look.standing().may_drive()) {
            return Ok(());
        }
        let (service, window, delay) = if settled(false).missing.is_some() {
            (true, false, 0)
        } else {
            controller::login_choices()
        };
        if service && !window {
            run_service();
            return Ok(());
        }
        if !window {
            return Ok(());
        }
        if let client::Launch::Helper(mut helper) = client::launch_service(false) {
            std::thread::spawn(move || helper.wait());
        }
        std::thread::sleep(Duration::from_secs(delay.into()));
    }
    if cli.service {
        run_service();
        return Ok(());
    }
    let errand = match (cli.switch_profile, cli.hotkey.clone()) {
        (Some(profile), _) => Some(coldplate_ipc::Request::SwitchGlobalProfile {
            profile,
            again: false,
            ask: false,
        }),
        (None, Some(hotkey)) => Some(coldplate_ipc::Request::PressHotkey { hotkey }),
        (None, None) => None,
    };
    if let Some(request) = errand {
        match ask_service(&request) {
            Ok(()) => return Ok(()),
            Err(message) => {
                eprintln!("coldplate: {message}");
                std::process::exit(1);
            }
        }
    }

    if cli.collect && coldplate_ipc::collector::puts_settings_back() {
        collect(&cli);
    }

    if let Some(code) = &cli.language
        && !i18n::languages()
            .iter()
            .any(|language| language.code == code)
    {
        let known: Vec<&str> = i18n::languages()
            .iter()
            .map(|language| language.code)
            .collect();
        eprintln!(
            "coldplate: there is no language {code:?}; there are: {}",
            known.join(", ")
        );
        std::process::exit(2);
    }

    if cli.collect {
        collect(&cli);
    }

    let demo = cli.demo || cli.bench.is_some();
    let attended = cli.bench.is_none() && cli.snapshot.is_none() && cli.desktop.is_none();
    let separate = cli.octo_instance.as_deref();
    let listen_at = instance::path()
        .filter(|_| attended && !demo)
        .map(|mut path| {
            if let Some(serial) = separate {
                path.set_file_name(format!("window-{serial}.sock"));
            }
            path
        });
    if let Some(path) = &listen_at
        && instance::raise_other(path, token.as_deref())
    {
        return Ok(());
    }
    activation::keep(token);

    let renderer = choose_renderer()?;
    let window = AppWindow::new()?;
    slint::set_xdg_app_id(if cli.desktop.is_some() {
        desktop::APP_ID
    } else {
        APP_ID
    })?;
    window.set_desktop_mode(cli.desktop.is_some());
    window.set_version(env!("CARGO_PKG_VERSION").into());
    WINDOW.with(|slot| *slot.borrow_mut() = Some(window.as_weak()));
    if let Some(path) = &listen_at {
        instance::listen(path, |token| {
            let _ = slint::invoke_from_event_loop(move || raise_window(token));
        });
    }
    let sandboxed = std::env::var_os("FLATPAK_ID").is_some();

    let mut start = if demo {
        taking::Start::default()
    } else {
        settled(true)
    };
    if !attended {
        let until = Instant::now() + UNATTENDED_PATIENCE;
        while start.in_the_way && Instant::now() < until {
            start = settled(true);
        }
        if start.in_the_way {
            eprintln!(
                "coldplate: a Coldplate service that is still running uses the settings where they were; stop it and start Coldplate again"
            );
            serve_after_quit();
            std::process::exit(1);
        }
    }
    if let Some(serial) = separate {
        start.folders = start
            .folders
            .and_then(|folders| folders.octo_instance(serial));
    }
    window.global::<App>().set_demo(demo);
    window.global::<App>().set_separate_octo(separate.is_some());
    let controller = Controller::install(
        &window,
        start
            .folders
            .as_ref()
            .map(|folders| folders.settings.clone()),
    );
    if let Some((folder, error)) = &start.failed {
        // i18n: {0} is a folder, {1} says what went wrong
        controller.borrow_mut().problem(&trf(
            "Cannot move the settings to {0}: {1}. They stay where they were and are used from there.",
            &[&folder.display(), error],
        ));
    }
    CONTROLLER.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&controller)));
    if let Some(code) = &cli.language {
        controller.borrow_mut().show_in(code);
    }
    match cli.design {
        Some(FixedDesign::Light) => controller.borrow_mut().show_design_once(Design::Light),
        Some(FixedDesign::Dark) => controller.borrow_mut().show_design_once(Design::Dark),
        None if cli.bench.is_some() || cli.snapshot.is_some() => {
            controller
                .borrow_mut()
                .desktop_prefers(appearance::Preference::Dark);
        }
        None => {
            let now = appearance::follow(|preference| {
                let _ = slint::invoke_from_event_loop(move || {
                    CONTROLLER.with(|slot| {
                        if let Some(controller) = slot.borrow().as_ref() {
                            controller.borrow_mut().desktop_prefers(preference);
                        }
                    });
                });
            });
            if let Some(preference) = now {
                controller.borrow_mut().desktop_prefers(preference);
            }
            let look = appearance::follow_look(|look| {
                let _ = slint::invoke_from_event_loop(move || {
                    CONTROLLER.with(|slot| {
                        if let Some(controller) = slot.borrow().as_ref() {
                            controller.borrow_mut().desktop_look(look);
                        }
                    });
                });
            });
            if let Some(look) = look {
                controller.borrow_mut().desktop_look(look);
            }
        }
    }
    files::install(&window, &controller);
    let _choice = if demo {
        controller.borrow_mut().set_starter_blocks(cli.dashboards);
        let seed = cli.demo_config.as_deref().map(|path| {
            coldplate_engine::config::Config::load(path).unwrap_or_else(|error| {
                eprintln!("coldplate: {error}");
                std::process::exit(2);
            })
        });
        let backend: Box<dyn Backend> = Box::new(demo::start(
            deliverer(),
            cli.bench.is_none(),
            seed,
            cli.demo_problem.map(DemoProblem::kind),
            demo::Controllers {
                water: cli.demo_water,
                octo_replacement: cli.demo_octo_replacement,
                second_octo: cli.demo_second_octo,
                separate: separate.is_some(),
                aquaero: cli.demo_aquaero,
                quadros: cli.demo_quadros.unwrap_or(1),
            },
        ));
        controller.borrow_mut().set_backend(backend);
        None
    } else if let Some(serial) = separate {
        controller
            .borrow_mut()
            .set_backend(Box::new(client::for_octo(deliverer(), serial.to_owned())));
        None
    } else if attended {
        Some(choice::install(&window, &controller, &start))
    } else {
        controller
            .borrow_mut()
            .set_backend(Box::new(client::start(deliverer())));
        None
    };
    {
        let folders = start.folders.clone();
        let of =
            |pick: fn(&Folders) -> &PathBuf| folders.as_ref().map(|folders| pick(folders).clone());
        let by_portal = sandboxed && !demo;
        if by_portal {
            let portal = background::Portal::start(|asked, answer| {
                let _ = slint::invoke_from_event_loop(move || {
                    CONTROLLER.with(|slot| {
                        if let Some(controller) = slot.borrow().as_ref() {
                            controller.borrow_mut().login_answered(asked, &answer);
                        }
                    });
                });
            });
            controller.borrow_mut().set_login_portal(Box::new(move |autostart| {
                portal.ask(
                    autostart,
                    tr("Coldplate starts its service, and its window if you chose so, when you log in."),
                );
            }));
        }
        let shown = |folder: Option<PathBuf>| {
            folder
                .map(|folder| folder.display().to_string())
                .unwrap_or_default()
        };
        let installation = if demo {
            let own =
                std::env::temp_dir().join(format!("coldplate-demo-{}-window", std::process::id()));
            let own = Folders::apart(&own, &own, &own);
            controller::Installation {
                renderer: renderer.clone(),
                config: shown(of(|folders| &folders.settings)),
                data: shown(of(|folders| &folders.root)),
                events: Some(own.events),
                exports: Some(own.exports),
                login: Some(own.root.join("autostart")),
                screenshots: Some(own.screenshots),
            }
        } else {
            controller::Installation {
                renderer: renderer.clone(),
                config: shown(of(|folders| &folders.settings)),
                data: shown(of(|folders| &folders.root)),
                events: of(|folders| &folders.events),
                exports: of(|folders| &folders.exports),
                login: controller::login_folder(),
                screenshots: of(|folders| &folders.screenshots),
            }
        };
        controller.borrow_mut().set_installation(&installation);
        if let Some(told) = &start.told {
            controller.borrow().note(told);
        }
        if !demo
            && separate.is_none()
            && start.folders.is_some()
            && !choice::held_back()
            && package::may_take()
        {
            controller.borrow_mut().follow_login();
        }
    }

    match cli.page {
        Some(
            StartPage::Fans
            | StartPage::Pump
            | StartPage::Controllers
            | StartPage::Targets
            | StartPage::Presets
            | StartPage::AquaeroSoftwareSensors
            | StartPage::Sensors
            | StartPage::Rgbpx
            | StartPage::Rgb
            | StartPage::System
            | StartPage::OtherDevice
            | StartPage::Display
            | StartPage::Standby
            | StartPage::Aquabus
            | StartPage::UsbCurrent
            | StartPage::Timer
            | StartPage::Alarms
            | StartPage::Profiles
            | StartPage::Names,
        ) if other && cli.desktop.is_none() && cli.bench.is_none() => {
            let place = cli.other.map_or(0, |other| usize::from(other) - 1);
            let view = match cli.page {
                Some(StartPage::Pump) => DeviceView::Pump,
                Some(
                    StartPage::Controllers
                    | StartPage::Targets
                    | StartPage::Presets
                    | StartPage::AquaeroSoftwareSensors,
                ) => {
                    if matches!(cli.page, Some(StartPage::Targets)) {
                        window.global::<App>().set_aquaero_group(1);
                    } else if matches!(cli.page, Some(StartPage::Presets)) {
                        window.global::<App>().set_aquaero_group(3);
                    } else if matches!(cli.page, Some(StartPage::AquaeroSoftwareSensors)) {
                        window.global::<App>().set_aquaero_group(4);
                    }
                    DeviceView::Controllers
                }
                Some(StartPage::Sensors) => DeviceView::Sensors,
                Some(StartPage::System) => DeviceView::Details,
                Some(StartPage::Names) => DeviceView::Names,
                Some(StartPage::Display) => DeviceView::Display,
                Some(StartPage::Standby) => DeviceView::Standby,
                Some(StartPage::Aquabus) => DeviceView::Aquabus,
                Some(StartPage::UsbCurrent) => DeviceView::UsbCurrent,
                Some(StartPage::Alarms) => DeviceView::Alarms,
                Some(StartPage::Timer) => DeviceView::Timer,
                Some(StartPage::Profiles) => DeviceView::Profiles,
                Some(StartPage::Rgbpx) => DeviceView::Rgbpx,
                Some(StartPage::Rgb) => DeviceView::Rgb,
                _ => DeviceView::Fans,
            };
            controller
                .borrow_mut()
                .open_other_device_when_seen(place, view);
        }
        Some(StartPage::Overview) => {
            window.set_page(Page::Overview);
            if let Some(place) = cli.other
                && cli.desktop.is_none()
            {
                controller
                    .borrow_mut()
                    .open_device_overview(usize::from(place) - 1);
            }
        }
        Some(StartPage::QuickView) => window.set_page(Page::QuickView),
        Some(StartPage::Analyze) => window.set_page(Page::AnalyzeData),
        Some(StartPage::LogSettings) => window.set_page(Page::LogSettings),
        Some(StartPage::Exports) => window.set_page(Page::AutomaticExports),
        Some(StartPage::VirtualSensors) => window.set_page(Page::VirtualSensors),
        Some(StartPage::InputValues) => window.set_page(Page::InputValues),
        Some(StartPage::OutputActions) => window.set_page(Page::OutputActions),
        Some(StartPage::GlobalProfiles) => window.set_page(Page::GlobalProfiles),
        Some(StartPage::Hotkeys) => window.set_page(Page::Hotkeys),
        Some(StartPage::Settings) => window.set_page(Page::Settings),
        Some(StartPage::Service) => window.set_page(Page::Service),
        Some(StartPage::Collector) => window.set_page(Page::Collector),
        Some(StartPage::Remote) => window.set_page(Page::Remote),
        Some(StartPage::AudioVideo) => window.set_page(Page::AudioVideo),
        Some(StartPage::Accounts) => window.set_page(Page::Accounts),
        Some(StartPage::Help) => window.set_page(Page::Help),
        Some(StartPage::Fans) => window.set_page(Page::Fans),
        Some(StartPage::Sensors) => window.set_page(Page::Sensors),
        Some(StartPage::Rgbpx) => window.set_page(Page::Rgbpx),
        Some(StartPage::Alarms) => window.set_page(Page::Alarms),
        Some(StartPage::Profiles) => window.set_page(Page::Profiles),
        Some(StartPage::System) => window.set_page(Page::System),
        Some(StartPage::MenuOrder) => window.set_page(Page::Sorting),
        Some(
            StartPage::OtherDevice
            | StartPage::Rgb
            | StartPage::Names
            | StartPage::Display
            | StartPage::Standby
            | StartPage::Aquabus
            | StartPage::UsbCurrent
            | StartPage::Timer
            | StartPage::Pump
            | StartPage::Controllers
            | StartPage::Targets
            | StartPage::Presets
            | StartPage::AquaeroSoftwareSensors,
        ) => {}
        None => {}
    }
    if cli.demo_star_ask {
        window.global::<App>().set_star_ask(true);
    }
    if cli.demo_no_tray {
        controller.borrow_mut().tray_arrived(false);
    }
    if let Some(fan) = cli.fan
        && other
    {
        window.global::<App>().set_other_fan(i32::from(fan) - 1);
    } else if let Some(fan) = cli.fan {
        let octo = window.global::<Octo>();
        octo.set_selected_fan(i32::from(fan) - 1);
        octo.invoke_fan_selected();
    }
    let bench = cli
        .bench
        .map(|scenario| bench::start(&window, scenario, cli.seconds));

    let demo_deadline = Instant::now() + DEMO_PATIENCE;
    if let Some(path) = cli.import_page.clone() {
        let controller = Rc::clone(&controller);
        snapshot::when_demo_loaded(window.as_weak(), demo_deadline, move |_| {
            let read = std::fs::read_to_string(&path).map_err(|error| error.to_string());
            if let Err(error) =
                read.and_then(|text| controller.borrow_mut().import_page_text(&text, true))
            {
                eprintln!("coldplate: cannot import {}: {error}", path.display());
            }
        });
    }

    if let Some(path) = cli.import_sensor.clone() {
        let controller = Rc::clone(&controller);
        snapshot::when_demo_loaded(window.as_weak(), demo_deadline, move |_| {
            let read = std::fs::read_to_string(&path).map_err(|error| error.to_string());
            if let Err(error) =
                read.and_then(|text| controller.borrow_mut().import_item_text(1, &text))
            {
                eprintln!("coldplate: cannot import {}: {error}", path.display());
            }
        });
    }

    if let Some(path) = cli.import_backup.clone() {
        let controller = Rc::clone(&controller);
        snapshot::when_demo_loaded(window.as_weak(), demo_deadline, move |_| {
            let read = std::fs::read_to_string(&path).map_err(|error| error.to_string());
            match read.and_then(|text| {
                coldplate_proto::octo::Backup::from_xml(&text).map_err(|error| error.to_string())
            }) {
                Ok(backup) => controller.borrow_mut().offer_import(backup),
                Err(error) => eprintln!("coldplate: cannot import {}: {error}", path.display()),
            }
        });
    }

    let snapshot = cli.snapshot.clone().map(|path| {
        window.window().set_size(slint::LogicalSize::new(
            f32::from(cli.size.width),
            f32::from(cli.size.height),
        ));
        let outcome = Rc::new(RefCell::new(Err("the window closed first".to_owned())));
        let weak = window.as_weak();
        let told = Rc::clone(&outcome);
        let imports =
            cli.import_page.is_some() || cli.import_sensor.is_some() || cli.import_backup.is_some();
        let delay = if demo && !imports {
            Duration::ZERO
        } else {
            SNAPSHOT_DELAY
        };
        let asking = Rc::clone(&controller);
        let waiting = move || {
            asking
                .try_borrow()
                .map_or(true, |controller| controller.awaits_reply())
        };
        let capture = move |ready: bool| {
            if !ready {
                *told.borrow_mut() = Err("the demo did not finish loading".to_owned());
                let _ = slint::quit_event_loop();
                return;
            }
            slint::Timer::single_shot(delay, move || {
                snapshot::when_settled(weak, waiting, move |picture| {
                    *told.borrow_mut() = picture.and_then(|picture| {
                        snapshot::save(&picture, &path).map_err(|error| error.to_string())
                    });
                    let _ = slint::quit_event_loop();
                });
            });
        };
        if demo {
            snapshot::when_demo_loaded(window.as_weak(), demo_deadline, capture);
        } else {
            capture(true);
        }
        outcome
    });

    let _behind = cli.desktop.as_deref().map(|page| {
        if !controller.borrow_mut().show_page_named(page) {
            eprintln!("coldplate: there is no overview page {page:?}; showing the first one");
        }
        window.set_page(Page::Overview);
        let started_by = std::os::unix::process::parent_id();
        let mut shown = cli
            .desktop_chosen
            .then(|| controller::DesktopPage::new(page));
        if let Some(shown) = &mut shown {
            controller.borrow_mut().follow_desktop_choice(shown);
        }
        let follow = slint::Timer::default();
        follow.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(2),
            move || {
                if std::os::unix::process::parent_id() != started_by {
                    let _ = slint::quit_event_loop();
                }
                CONTROLLER.with(|slot| {
                    if let Some(controller) = slot.borrow().as_ref()
                        && let Ok(mut controller) = controller.try_borrow_mut()
                    {
                        controller.reload_pages();
                        if let Some(shown) = &mut shown {
                            controller.follow_desktop_choice(shown);
                        }
                        controller.follow_language();
                        controller.follow_design();
                    }
                });
            },
        );
        let through = Rc::new(slint::Timer::default());
        through.start(slint::TimerMode::Repeated, Duration::from_millis(100), {
            let weak = window.as_weak();
            let timer = Rc::downgrade(&through);
            move || {
                if let Some(window) = weak.upgrade()
                    && let Some(taken) = desktop::let_clicks_through(window.window())
                {
                    if let Some(timer) = timer.upgrade() {
                        timer.stop();
                    }
                    if !taken {
                        eprintln!(
                            "coldplate: this desktop does not let clicks through the page; \
                             it takes them itself"
                        );
                    }
                }
            }
        });
        let folder = instance::path()
            .and_then(|path| Some(path.parent()?.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir);
        (desktop::Behind::arrange(&folder), follow, through)
    });
    let on_desktop = Rc::new(RefCell::new(desktop::OnDesktop::default()));
    if attended {
        let put = {
            let on_desktop = Rc::clone(&on_desktop);
            let controller = Rc::downgrade(&controller);
            move |page: Option<String>| {
                let Some(controller) = controller.upgrade() else {
                    return;
                };
                let mut on_desktop = on_desktop.borrow_mut();
                let shown = match page {
                    Some(page) => match on_desktop.show(&page) {
                        Ok(()) => Some(page),
                        Err(error) => {
                            // i18n: {0} is what went wrong
                            controller.borrow_mut().problem(&trf(
                                "Cannot put the page on the desktop: {0}",
                                &[&error],
                            ));
                            None
                        }
                    },
                    None => {
                        on_desktop.clear();
                        None
                    }
                };
                controller.borrow_mut().set_desktop_page(shown.as_deref());
            }
        };
        let put = Rc::new(put);
        if !demo && !choice::held_back() {
            let saved = controller.borrow_mut().desktop_page_at_start();
            if let Some(page) = saved {
                put(Some(page));
            }
        }
        if !demo {
            controller.borrow_mut().set_changes_desktop();
            let put = Rc::clone(&put);
            controller.borrow_mut().set_desktop(Box::new(move |page| {
                let put = Rc::clone(&put);
                slint::Timer::single_shot(Duration::ZERO, move || put(page));
            }));
        }
        window.global::<Pages>().on_toggle_desktop({
            let controller = Rc::downgrade(&controller);
            let on_desktop = Rc::clone(&on_desktop);
            move |index| {
                let Some(controller) = controller.upgrade() else {
                    return;
                };
                if demo {
                    controller.borrow_mut().problem(&tr(
                        "The sample data keeps its pages to itself; a page is put on the desktop \
                         from Coldplate started without --demo.",
                    ));
                    return;
                }
                let page = controller.borrow().page_name(index);
                let runs = on_desktop.borrow_mut().page().is_some();
                let there = controller.borrow().desktop_page().filter(|_| runs);
                put(page.filter(|page| Some(page) != there.as_ref()));
            }
        });
    }
    if attended && sandboxed {
        taskbar::follow(window.window(), controller.borrow().icon_finish());
    }
    let _updater = (attended && !demo && separate.is_none()).then(|| {
        let folders = start.folders.as_ref().filter(|_| !start.in_the_way);
        start_updates(&window, &controller, folders)
    });
    let remembers = attended && !demo;
    let star = slint::Timer::default();
    if remembers {
        controller.borrow_mut().star_tick();
        star.start(slint::TimerMode::Repeated, Duration::from_secs(15), || {
            CONTROLLER.with(|slot| {
                if let Some(controller) = slot.borrow().as_ref()
                    && let Ok(mut controller) = controller.try_borrow_mut()
                {
                    controller.star_tick();
                }
            });
        });
    }
    if let Some(zoom) = cli.zoom {
        controller.borrow_mut().show_zoom_once(zoom);
    }
    if cli.desktop.is_none() {
        let points = if attended {
            appearance::follow_text(|points| {
                let _ = slint::invoke_from_event_loop(move || {
                    CONTROLLER.with(|slot| {
                        if let Some(controller) = slot.borrow().as_ref() {
                            controller.borrow_mut().text_points(points);
                        }
                    });
                });
            })
        } else {
            None
        };
        controller
            .borrow_mut()
            .text_points(points.unwrap_or(appearance::PLASMA_POINTS));
        controller.borrow_mut().start_keys();
        shortcuts::install(window.window(), press_landed, |heard| {
            let _ = slint::invoke_from_event_loop(move || hear(heard));
        });
    }
    window_controls(&window);
    motion::install(&window);
    window.window().on_close_requested({
        let window = window.as_weak();
        move || {
            if remembers && let Some(window) = window.upgrade() {
                placement::remember(window.window());
            }
            let controller = CONTROLLER.with(|slot| slot.borrow().as_ref().map(Rc::clone));
            if controller.is_some_and(|controller| !leave(&controller)) {
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        }
    });
    if remembers {
        placement::restore(window.window());
    }
    if attended {
        placement::fit_to_screen(&window);
    }
    window.show()?;
    slint::run_event_loop_until_quit()?;
    if remembers {
        placement::remember(window.window());
    }
    window.hide()?;
    if start.in_the_way {
        serve_after_quit();
    }
    if let Some(outcome) = snapshot
        && let Err(error) = &*outcome.borrow()
    {
        eprintln!("coldplate: cannot save the snapshot: {error}");
        std::process::exit(1);
    }

    if let Some(bench) = bench {
        println!("{}", bench.report(&window, &renderer, cli.refresh));
    }
    Ok(())
}
