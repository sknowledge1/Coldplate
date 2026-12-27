use std::fmt::Write as _;

use clap::{Args, Subcommand};
use coldplate_i18n::tr;

use crate::{CommandResult, print};

#[derive(Args)]
pub struct ReadOnly {
    #[arg(
        long,
        value_name = "NUMBER",
        help = "USB serial number from the System page. Required with several devices of this model"
    )]
    serial: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Read the current values over USB")]
    Status,
}

impl ReadOnly {
    pub fn run(self, status: fn(Option<&str>) -> CommandResult) -> CommandResult {
        match self.command {
            Command::Status => status(self.serial.as_deref()),
        }
    }
}

pub fn temperature(centidegrees: Option<impl Into<f64>>) -> String {
    centidegrees.map_or_else(
        || tr("no value"),
        |raw| format!("{:.2} °C", raw.into() / 100.0),
    )
}

pub fn print_table(mut text: String, rows: &[(String, String)]) -> CommandResult {
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    text.push('\n');
    for (label, value) in rows {
        let pad = width - label.chars().count();
        writeln!(text, "{label}: {}{value}", " ".repeat(pad))?;
    }
    print(&text)
}
