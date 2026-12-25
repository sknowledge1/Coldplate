use std::env;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;

use coldplate_ipc::collector::{NEWEST, Program, Shelf, named, puts_settings_back};
use coldplate_ipc::package::{self, Kind};

#[derive(clap::Args)]
pub struct Options {
    #[arg(long, help = "Use made-up devices without opening hardware")]
    demo: bool,
    #[arg(
        long,
        help = "Listen together for 10 seconds by default (1 to 600)",
        value_parser = clap::value_parser!(u64).range(1..=600)
    )]
    seconds: Option<u64>,
    #[arg(
        long,
        help = "Include only the structure of an existing device backup",
        conflicts_with = "demo"
    )]
    backup: Option<PathBuf>,
}

impl Options {
    pub fn run(&self) -> Result<(), Box<dyn std::error::Error>> {
        let program = match named() {
            Some(path) => Ok(Program::named(path)),
            None => match Shelf::own().and_then(|shelf| shelf.kept()) {
                Some(kept) => kept.map(|(program, _)| program),
                None => Err(format!(
                    "The collector is not downloaded yet. Choose Collector in Coldplate's window, run coldplate --collect, or get it from {NEWEST}"
                )),
            },
        };
        let mut command = match program {
            Ok(program) => {
                let mut command = program.command()?;
                command.arg("--cli");
                self.pass_on(&mut command);
                return Err(command.exec().into());
            }
            Err(_) if puts_settings_back() => window(),
            Err(problem) => return Err(problem.into()),
        };
        command.arg("--collect");
        if self.demo {
            command.arg("--demo");
        }
        Err(command.exec().into())
    }

    fn pass_on(&self, command: &mut Command) {
        if self.demo {
            command.arg("--demo");
        }
        if let Some(seconds) = self.seconds {
            command.args(["--seconds", &seconds.to_string()]);
        }
        if let Some(backup) = &self.backup {
            command.arg("--backup").arg(backup);
        }
    }
}

fn window() -> Command {
    if Kind::own() == Some(Kind::AppImage)
        && let Some(image) = env::var_os("APPIMAGE")
    {
        let mut command = Command::new(image);
        package::outside(&mut command);
        return command;
    }
    let beside = env::current_exe()
        .ok()
        .map(|own| own.with_file_name("coldplate"))
        .filter(|path| path.is_file());
    Command::new(beside.unwrap_or_else(|| "coldplate".into()))
}
