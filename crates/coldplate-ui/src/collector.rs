use std::cell::RefCell;
use std::io::IsTerminal as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_engine::collector::{self as engine, Offer, Ready, Step};
use coldplate_ipc::collector::{NEWEST, Program, REPOSITORY, Shelf, named, puts_settings_back};
use coldplate_ipc::i18n::{self, tr, trf};
use slint::ComponentHandle as _;

use crate::AppWindow;

const TRIES: Duration = Duration::from_secs(120);
const NOTICES: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Seen {
    step: Option<Step>,
    removing: bool,
    kept: Option<String>,
    unfinished: bool,
    open: usize,
    problem: String,
    failed: bool,
    started_old: bool,
    wanted: Option<Wanted>,
}

#[derive(Clone)]
pub struct Wanted {
    pub request: String,
    pub shown: String,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

fn change(window: &AppWindow, with: impl FnOnce(&mut Seen)) {
    SEEN.with_borrow_mut(with);
    show(window);
}

fn is_demo(window: &AppWindow) -> bool {
    window.global::<crate::App>().get_demo()
}

pub fn show(window: &AppWindow) {
    SEEN.with_borrow(|seen| show_seen(window, seen));
}

fn show_seen(window: &AppWindow, seen: &Seen) {
    let page = window.global::<crate::Collector>();
    let demo = is_demo(window);
    let named = named();
    let offer = engine::offer();
    let downloads = named.is_none() && offer == Offer::Download;
    let busy = seen.step.is_some() || seen.removing;
    let value = match (&named, &seen.step, &seen.kept) {
        (Some(path), _, _) => path.display().to_string(),
        _ if !downloads => String::new(),
        (None, Some(Step::Downloading(version, percent)), _) => {
            // i18n: {0} is a version number, {1} how much of it is downloaded, in per cent
            trf("downloading {0}, {1} %", &[version, percent])
        }
        (None, Some(Step::Looking), _) => tr("looking for the newest version…"),
        (None, Some(Step::Waiting), _) => tr("another window is downloading it…"),
        (None, _, Some(version)) => version.clone(),
        // i18n: said of the device collector
        (None, _, None) => tr("not downloaded"),
    };
    let about = match offer {
        _ if named.is_some() => String::new(),
        Offer::Download if demo && seen.kept.is_none() => tr(
            "With sample data Coldplate downloads nothing. Start it without --demo to download the collector.",
        ),
        Offer::Download => tr(
            "Coldplate downloads the collector from GitHub and looks for a newer version each time you open it. Nothing about your devices is sent for this.",
        ),
        // i18n: keep "x86_64.AppImage" as it is, it is the end of a file's name
        Offer::Store => tr(
            "This package cannot download the collector. Download the file ending in x86_64.AppImage from the collector's page.",
        ),
        Offer::NoProgram => tr(
            "There is no collector download for this processor. The collector's page has its source.",
        ),
    };
    let action = if named.is_none() && !downloads {
        String::new()
    } else {
        match &seen.step {
            None if seen.failed => tr("Try Again"),
            _ if named.is_some() || seen.kept.is_some() => tr("Open Collector"),
            _ => tr("Download and Open Collector"),
        }
    };
    let note = match &seen.kept {
        Some(version) if seen.started_old => {
            // i18n: {0} is a version number
            trf(
                "Opened collector {0}, which was already downloaded.",
                &[version],
            )
        }
        _ => String::new(),
    };
    let wanted = seen.wanted.as_ref();
    page.set_value(value.into());
    page.set_about(about.into());
    page.set_action(action.into());
    page.set_action_enabled(!busy && (!demo || named.is_some() || seen.kept.is_some()));
    page.set_has_download(downloads && seen.kept.is_some());
    page.set_can_remove(!busy && !demo && !seen.unfinished && seen.open == 0);
    page.set_unfinished(seen.unfinished);
    page.set_problem(seen.problem.as_str().into());
    page.set_note(note.into());
    page.set_wanted(wanted.map_or("", |wanted| &wanted.shown).into());
}

pub fn look(window: &AppWindow) {
    let shelf = Shelf::own();
    let named = named();
    let mut asks = false;
    change(window, |seen| {
        seen.kept = shelf
            .as_ref()
            .and_then(Shelf::newest)
            .map(|version| version.to_string());
        asks = seen.open == 0 && seen.step.is_none();
        if asks && shelf.as_ref().is_some_and(Shelf::waits) {
            seen.unfinished = true;
        }
    });
    if !asks {
        return;
    }
    let weak = window.as_weak();
    thread::spawn(move || {
        let unfinished = match named {
            Some(path) => Program::named(path).unfinished(),
            None => shelf.as_ref().and_then(engine::unfinished),
        };
        let _ = weak.upgrade_in_event_loop(move |window| {
            change(&window, |seen| {
                if let Some(unfinished) = unfinished
                    && seen.open == 0
                {
                    seen.unfinished = unfinished;
                }
            });
        });
    });
}

pub fn left(window: &AppWindow) {
    change(window, |seen| {
        if seen.step.is_none() {
            seen.wanted = None;
        }
    });
}

pub fn ask(window: &AppWindow, wanted: Option<Wanted>) {
    window.set_page(crate::Page::Collector);
    change(window, |seen| {
        seen.wanted = wanted;
        seen.kept = Shelf::own()
            .and_then(|shelf| shelf.newest())
            .map(|version| version.to_string());
    });
    let kept = SEEN.with_borrow(|seen| seen.kept.is_some());
    if named().is_some() || kept && engine::offer() == Offer::Download {
        open(window);
    }
}

fn kept_only() -> Result<Ready, String> {
    match Shelf::own().and_then(|shelf| shelf.kept()) {
        Some(kept) => kept.map(|(program, version)| Ready {
            program,
            version: Some(version),
            problem: None,
        }),
        None => Err(tr(
            "With sample data Coldplate downloads nothing. Start it without --demo to download the collector.",
        )),
    }
}

fn get(demo: bool, step: impl FnMut(Step)) -> Result<Ready, String> {
    if let Some(path) = named() {
        return Ok(Ready {
            program: Program::named(path),
            version: None,
            problem: None,
        });
    }
    if demo {
        return kept_only();
    }
    match engine::offer() {
        Offer::Download => engine::Collector::own()?.get(step),
        // i18n: {0} is the address of a page on GitHub
        Offer::Store => Err(trf(
            "This package cannot download the collector. Get it from {0}",
            &[&NEWEST],
        )),
        // i18n: {0} is the address of a page on GitHub
        Offer::NoProgram => Err(trf(
            "There is no collector download for this processor. Its source is at {0}",
            &[&REPOSITORY],
        )),
    }
}

pub fn open(window: &AppWindow) {
    if SEEN.with_borrow(|seen| seen.step.is_some() || seen.removing) {
        return;
    }
    change(window, |seen| {
        seen.step = Some(Step::Looking);
        seen.problem.clear();
        seen.failed = false;
        seen.started_old = false;
    });
    let demo = is_demo(window);
    let weak = window.as_weak();
    thread::spawn(move || {
        let ready = get(demo, |step| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                change(&window, |seen| seen.step = Some(step));
            });
        });
        let _ = weak.upgrade_in_event_loop(move |window| start(&window, ready));
    });
}

fn words(command: &mut Command, design: Option<&str>, demo: bool, wanted: Option<&str>) {
    command.args(["--language", i18n::language()]);
    if let Some(design) = design {
        command.args(["--design", design]);
    }
    if demo {
        command.arg("--demo");
    }
    if let Some(wanted) = wanted {
        command.args(["--wanted", wanted]);
    }
}

fn not_opened(error: &std::io::Error) -> String {
    // i18n: {0} is what the system said went wrong
    trf("Could not open the collector: {0}", &[error])
}

fn start(window: &AppWindow, ready: Result<Ready, String>) {
    let started = ready.and_then(|ready| {
        let dark = window.global::<crate::Theme>().get_dark();
        let wanted = SEEN.with_borrow(|seen| seen.wanted.clone());
        let mut command = ready
            .program
            .command()
            .map_err(|error| not_opened(&error))?;
        words(
            &mut command,
            Some(if dark { "dark" } else { "light" }),
            is_demo(window),
            wanted.as_ref().map(|wanted| wanted.request.as_str()),
        );
        let child = command
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| not_opened(&error))?;
        Ok((child, ready.version, ready.problem))
    });
    let (mut child, version, problem) = match started {
        Ok(started) => started,
        Err(problem) => {
            change(window, |seen| {
                seen.step = None;
                seen.problem = problem;
                seen.failed = true;
            });
            return look(window);
        }
    };
    change(window, |seen| {
        seen.step = None;
        seen.open += 1;
        seen.unfinished = false;
        seen.started_old = problem.is_some();
        seen.problem = problem.unwrap_or_default();
        if let Some(version) = version {
            seen.kept = Some(version.to_string());
        }
    });
    let weak = window.as_weak();
    thread::spawn(move || {
        let ended = child.wait();
        let _ = weak.upgrade_in_event_loop(move |window| {
            change(&window, |seen| {
                seen.open = seen.open.saturating_sub(1);
                if let Ok(status) = ended
                    && !status.success()
                {
                    seen.started_old = false;
                    // i18n: {0} is how the program ended, such as "exit status: 1"
                    seen.problem = trf("The collector ended with an error: {0}", &[&status]);
                }
            });
            look(&window);
        });
    });
}

pub fn remove(window: &AppWindow) {
    let Some(shelf) = Shelf::own().filter(|_| !is_demo(window)) else {
        return;
    };
    change(window, |seen| {
        seen.removing = true;
        seen.problem.clear();
        seen.failed = false;
        seen.started_old = false;
    });
    let weak = window.as_weak();
    thread::spawn(move || {
        let removed = engine::remove(&shelf);
        let _ = weak.upgrade_in_event_loop(move |window| {
            change(&window, |seen| {
                seen.removing = false;
                seen.problem = removed.err().unwrap_or_default();
            });
            look(&window);
        });
    });
}

pub fn connect(window: &AppWindow) {
    let page = window.global::<crate::Collector>();
    let on = |act: fn(&AppWindow)| {
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                act(&window);
            }
        }
    };
    page.on_shown(on(look));
    page.on_left(on(left));
    page.on_open(on(open));
    page.on_remove(on(remove));
}

pub fn page_address() -> &'static str {
    match engine::offer() {
        Offer::NoProgram => REPOSITORY,
        Offer::Download | Offer::Store => NEWEST,
    }
}

pub struct Alone {
    pub demo: bool,
    pub design: Option<&'static str>,
    pub wanted: Option<String>,
}

impl Alone {
    pub fn run(&self) -> ! {
        let problem = if puts_settings_back() {
            self.put_back()
        } else {
            match get(self.demo, tell) {
                Ok(ready) => self.become_collector(&ready),
                Err(problem) => problem,
            }
        };
        eprintln!("coldplate: {problem}");
        std::process::exit(1);
    }

    fn become_collector(&self, ready: &Ready) -> String {
        if let Some(problem) = &ready.problem {
            eprintln!("coldplate: {problem}");
        }
        if let (Some(_), Some(version)) = (&ready.problem, &ready.version) {
            eprintln!(
                "coldplate: {}",
                // i18n: {0} is a version number
                trf(
                    "Opening collector {0}, which was already downloaded.",
                    &[version]
                )
            );
        }
        let error = ready.program.command().map_or_else(
            |error| error,
            |mut command| {
                words(&mut command, self.design, self.demo, self.wanted.as_deref());
                command.exec()
            },
        );
        not_opened(&error)
    }

    fn put_back(&self) -> String {
        if named().is_some() {
            return get(self.demo, tell)
                .map_or_else(|problem| problem, |ready| self.become_collector(&ready));
        }
        if let Ok(ready) = kept_only() {
            return self.become_collector(&ready);
        }
        if let Some(shelf) = Shelf::own() {
            shelf.set_waits(true);
        }
        let until = Instant::now() + TRIES;
        let problem = loop {
            match get(self.demo, tell) {
                Ok(ready) => break self.become_collector(&ready),
                Err(problem) if Instant::now() > until || !self.may_download() => break problem,
                Err(problem) => eprintln!("coldplate: {problem}"),
            }
            thread::sleep(AGAIN);
        };
        notify(&problem);
        problem
    }

    fn may_download(&self) -> bool {
        !self.demo && engine::offer() == Offer::Download
    }
}

fn tell(step: Step) {
    if !std::io::stderr().is_terminal() {
        return;
    }
    match step {
        Step::Looking => eprintln!("{}", tr("Looking for the newest collector…")),
        Step::Waiting | Step::Checking => {}
        Step::Downloading(version, percent) => {
            eprint!(
                "\r{}",
                // i18n: {0} is a version number, {1} how much of it is downloaded, in per cent
                trf("Downloading collector {0}: {1} %", &[&version, &percent])
            );
            if percent == 100 {
                eprintln!();
            }
        }
    }
}

fn notify(problem: &str) {
    let heading = tr("A collector test did not finish");
    // i18n: a desktop notification; {0} is what went wrong
    let text = trf(
        "The collector that puts your settings back could not be opened. {0} Open Coldplate and choose Collector.",
        &[&problem],
    );
    let until = Instant::now() + NOTICES;
    while let Err(error) = notice(&heading, &text) {
        if Instant::now() > until {
            eprintln!("coldplate: no desktop notification could be shown: {error}");
            return;
        }
        thread::sleep(AGAIN);
    }
}

fn notice(heading: &str, text: &str) -> zbus::Result<()> {
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    let hints = HashMap::from([
        ("urgency", Value::from(2_u8)),
        ("desktop-entry", Value::from(crate::APP_ID)),
    ]);
    zbus::blocking::Connection::session()?.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Coldplate",
            0_u32,
            crate::APP_ID,
            heading,
            text,
            Vec::<&str>::new(),
            hints,
            0_i32,
        ),
    )?;
    Ok(())
}
