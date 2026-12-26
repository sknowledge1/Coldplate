#![cfg_attr(windows, windows_subsystem = "windows")]

use clap::Parser;

#[cfg(windows)]
#[path = "Windows/console.rs"]
mod console;

#[derive(Parser)]
#[command(version)]
struct Cli {
    #[arg(
        long,
        help = "Print a report in the terminal instead of opening a window"
    )]
    cli: bool,
    #[command(flatten)]
    collection: coldplate_collect::Options,
    #[arg(
        long,
        help = "Save a demo window for inspection",
        requires = "demo",
        conflicts_with = "cli"
    )]
    snapshot: Option<std::path::PathBuf>,
    #[arg(long, requires = "snapshot", value_parser = ["start", "questions", "tests", "check", "report"])]
    page: Option<String>,
    #[arg(long, requires = "snapshot", value_parser = ["light", "dark"])]
    design: Option<String>,
}

#[cfg(target_os = "linux")]
fn keep_mount_to_itself() {
    for (name, value) in coldplate_ipc::package::environment_for_others() {
        // SAFETY: called at the start of main, before any other thread starts.
        unsafe {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    keep_mount_to_itself();
    #[cfg(windows)]
    console::attach();
    coldplate_i18n::set_language(coldplate_i18n::system_language());
    let args = Cli::parse();
    if args.cli {
        return coldplate_collect::print_report(args.collection);
    }
    coldplate_collect::window(args.collection, args.snapshot, args.page, args.design)?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::process::Command;

    const CHILD: &str = "COLLECTOR_ON_A_MOUNT";

    #[test]
    fn programs_the_collector_starts_get_nothing_of_its_mount() {
        if std::env::var_os(CHILD).is_some() {
            super::keep_mount_to_itself();
            let words = "echo \"mount [$APPDIR], libraries [$LD_LIBRARY_PATH]\"";
            assert!(
                Command::new("sh")
                    .args(["-c", words])
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        let program = std::env::current_exe().unwrap();
        let mounted = program.parent().unwrap();
        let output = Command::new(&program)
            .args(["--exact", "--nocapture"])
            .arg("tests::programs_the_collector_starts_get_nothing_of_its_mount")
            .env(CHILD, "1")
            .env("APPDIR", mounted)
            .env(
                "LD_LIBRARY_PATH",
                format!("{}/usr/lib:/kept", mounted.display()),
            )
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains("mount [], libraries [/kept]\n"), "{said}");
    }
}
