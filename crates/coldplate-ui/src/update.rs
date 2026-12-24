use std::process::{Command, Stdio};
use std::thread;

use coldplate_engine::update::{Phase, Stage, Status, Updater, from_store, off_reason};
use coldplate_ipc::i18n::{tr, trf};

pub fn act(updater: &Updater) {
    let status = updater.status();
    if status.phase == Phase::Available && !status.can_install {
        open(&status.page);
    } else {
        updater.act();
    }
}

pub fn show(window: &crate::AppWindow, status: &Status) {
    use slint::ComponentHandle as _;

    let updates = window.global::<crate::Updates>();
    let version = &status.version;
    let own = env!("CARGO_PKG_VERSION");
    let (detail, action, enabled) = match status.phase {
        Phase::Off => (off_reason().unwrap_or_default(), String::new(), false),
        Phase::Idle => (
            if updates.get_automatic() {
                tr("Updates take effect the next time you start Coldplate.")
            } else {
                String::new()
            },
            tr("Check for Updates"),
            true,
        ),
        Phase::Checking => (tr("Looking for a new version…"), tr("Checking…"), false),
        Phase::UpToDate => (
            // i18n: {0} is a version number
            trf("Coldplate {0} is the newest version.", &[&own]),
            tr("Check for Updates"),
            true,
        ),
        Phase::Available if status.can_install => (
            // i18n: {0} is a version number
            trf("Coldplate {0} is available.", &[version]),
            tr("Install Update"),
            true,
        ),
        Phase::Available => (
            // i18n: {0} is a version number; keep "Coldplate-{0}.flatpak" as it is, it names a file
            trf(
                "Coldplate {0} is available. Install Coldplate-{0}.flatpak from its release page.",
                &[version],
            ),
            tr("Open the Release Page"),
            true,
        ),
        Phase::Downloading => (
            // i18n: {0} is a version number, {1} how much of it is downloaded, in per cent
            trf(
                "Downloading Coldplate {0}: {1} %",
                &[version, &status.percent],
            ),
            tr("Downloading…"),
            false,
        ),
        Phase::Installing => (tr("Installing the update…"), String::new(), false),
        Phase::Installed => (
            // i18n: {0} is a version number
            trf(
                "Coldplate {0} is installed. It will start next time you open Coldplate.",
                &[version],
            ),
            if status.can_restart {
                tr("Restart Now")
            } else {
                String::new()
            },
            status.can_restart,
        ),
        Phase::Restarting => (tr("Restarting…"), String::new(), false),
        Phase::Failed => (
            match status.failed_at {
                // i18n: {0} is what went wrong
                Stage::Check => trf("Could not look for a new version: {0}", &[&status.problem]),
                // i18n: {0} is a version number, {1} what went wrong
                Stage::Download => trf(
                    "Could not download Coldplate {0}: {1}",
                    &[version, &status.problem],
                ),
                Stage::Install => status.problem.clone(),
            },
            // i18n: a button: do again what did not work
            tr("Try Again"),
            true,
        ),
    };
    let pill = match status.phase {
        // i18n: a button in the navigation; {0} is the version Coldplate can be updated to
        Phase::Available if status.can_install => trf("Update to {0}", &[version]),
        // i18n: a button in the navigation; {0} is a version number
        Phase::Available => trf("Coldplate {0} Is Out", &[version]),
        // i18n: a button in the navigation; {0} is how much of the update is downloaded, in per cent
        Phase::Downloading => trf("Downloading {0} %", &[&status.percent]),
        _ => String::new(),
    };
    updates.set_shown(true);
    updates.set_from_store(status.phase == Phase::Off && from_store());
    updates.set_can_switch(status.phase != Phase::Off);
    updates.set_detail(detail.into());
    updates.set_action(action.into());
    updates.set_action_enabled(enabled);
    updates.set_pill(pill.into());
    updates.set_has_page(
        !status.page.is_empty()
            && matches!(
                status.phase,
                Phase::Available
                    | Phase::Downloading
                    | Phase::Installing
                    | Phase::Installed
                    | Phase::Failed
            ),
    );
    if status.phase == Phase::Restarting {
        let _ = slint::quit_event_loop();
    }
}

pub fn open(page: &str) {
    open_or(page, || {});
}

pub fn open_or(page: &str, failed: impl FnOnce() + Send + 'static) {
    let page = page.to_owned();
    thread::spawn(move || {
        let opened = Command::new("xdg-open")
            .arg(&page)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !opened {
            eprintln!("coldplate: cannot open {page}");
            failed();
        }
    });
}
