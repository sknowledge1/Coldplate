use clap::Subcommand;

use crate::CommandResult;

#[derive(Subcommand)]
pub enum Command {
    /// Print the current readings of the connected high flow NEXT
    Status,
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status => Err("not built yet".into()),
    }
}
