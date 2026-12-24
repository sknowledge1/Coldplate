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

fn main() -> Result<(), Box<dyn std::error::Error>> {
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
