#![forbid(unsafe_code)]
#![deny(clippy::disallowed_methods)]

use std::error::Error;
use std::fmt;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

mod ampinel;
mod aquaero;
mod aquastream;
mod aquastream_xt;
mod before_write;
mod choose;
mod d5next;
mod farbwerk360;
mod farbwerk_usb;
mod highflow;
mod highflow_usb;
mod homeassistant;
mod leakshield;
mod listen;
mod octo;
mod overrides;
mod poweradjust3;
mod probe;
mod programs;
mod pump_marks;
mod pumps;
mod quadro;
mod record;
mod recovery;
mod reports;
mod saving;
mod through;

use clap::{Parser, Subcommand};
use coldplate_device::hidraw::Found;
#[cfg(feature = "bench")]
use coldplate_i18n::tr;
use coldplate_i18n::trf;
use coldplate_ipc::folders::Folders;
use coldplate_ipc::package;
use coldplate_proto::octo::STATUS_FIRMWARE_OFFSET;
use coldplate_proto::versions;

use crate::before_write::{
    Keep, aquabus_address_warning, aquaero_for_quadro_present, keep_before_write, keep_copy,
    serial_key, warn_octo_if_aquaero_present,
};
use crate::octo::{
    OctoGuard, diff, dump, get, info, name, restore, retry_save, same_run, save_after, set, status,
    unknown_setup_bits, warn_flow_source,
};
use crate::probe::{blank_status_serial, probe, serial_is_blanked};
use crate::programs::{DriverPwm, before_write_notice};
use crate::pumps::{Pumps, engine_files};
use crate::recovery::{
    AlarmChoice, SettingsChoice, StateChoice, alarm_recovery, settings_recovery, state_recovery,
};
use crate::reports::{
    STATUS_FILE, dump_warning, hex_lines, own_dump, preview_restore, refuse_foreign_bytes,
    save_file, serial_bytes, unknown_bytes, without_serial,
};
use crate::through::{Service, refusal, service, written_by_service};

const STATUS_TIMEOUT: Duration = Duration::from_secs(3);
const SERVICE_TIMEOUT: Duration = Duration::from_secs(10);
const AQUAERO: u16 = 0xf001;
const APP_ID: &str = "io.github.sknowledge1.Coldplate";

#[derive(Parser)]
#[command(
    name = "coldplatectl",
    version,
    about = "Command-line access to Aqua Computer devices"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(
        about = "Show the weekly telemetry setting or change it without starting the service"
    )]
    Telemetry {
        #[arg(value_parser = ["on", "off", "status"], default_value = "status")]
        choice: String,
    },
    #[command(about = "Review unreadable service state or the OCTO alarms after a reset")]
    StateRecovery {
        #[arg(value_enum)]
        choice: Option<StateChoice>,
        #[arg(
            long,
            requires = "choice",
            help = "Confirm a state reset or accept the current alarm switches"
        )]
        confirm: bool,
    },
    #[command(about = "Review an alarm the service could not switch back on")]
    AlarmRecovery {
        #[arg(value_enum)]
        choice: Option<AlarmChoice>,
        #[arg(
            long,
            requires = "choice",
            help = "Confirm the choice, including any immediate signal output"
        )]
        confirm: bool,
    },
    #[command(
        about = "Review OCTO settings that differ from the active profile: keep them or put it back"
    )]
    SettingsRecovery {
        #[arg(value_enum)]
        choice: Option<SettingsChoice>,
        #[arg(
            long,
            requires = "choice",
            help = "Confirm the choice; the service refuses it if its question changed since"
        )]
        confirm: bool,
    },
    #[command(
        about = "Ask the service to save the current OCTO settings and names after a failed transfer"
    )]
    RetrySave,
    #[command(about = "Print the current readings of the connected OCTO")]
    Status,
    #[command(about = "Print the settings and names stored on the OCTO")]
    Get {
        #[arg(help = "Only print entries whose name contains this text")]
        filter: Option<String>,
    },
    #[command(
        about = "Change settings through the Coldplate service, for example: fan8.mode=power-preset fan8.power=25",
        long_about = "Change settings through the Coldplate service, for example: fan8.mode=power-preset fan8.power=25\n\nThe service keeps a copy of the settings it replaces and saves the change. Setting profile=N changes only the number. Use the Profiles page to load the stored settings."
    )]
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
        #[arg(long, help = "Change fans that Coldplate takes for pumps too")]
        force: bool,
        #[arg(
            long,
            help = "Write alarm settings that would act on the signal output at once"
        )]
        alarm_now: bool,
    },
    #[command(
        about = "Change stored names through the Coldplate service, for example: fan8=\"Rear fan\""
    )]
    Name {
        #[arg(required = true, value_name = "SLOT=TEXT")]
        names: Vec<String>,
    },
    #[command(
        about = "Show how a saved settings report differs from the OCTO, or from another saved report"
    )]
    Diff {
        #[arg(help = "Settings report as saved by `dump` (feature-03.bin)")]
        file: PathBuf,
        #[arg(help = "Compare with this saved report instead of the device")]
        other: Option<PathBuf>,
    },
    #[command(about = "Write a saved settings report back to the OCTO")]
    Restore {
        #[arg(help = "Settings report as saved by `dump` (feature-03.bin)")]
        file: PathBuf,
        #[arg(
            long,
            help = "Actually write; without this the changes are only listed"
        )]
        apply: bool,
        #[arg(
            long,
            help = "Do not make the device keep the change across a power loss; refused while the Coldplate service runs"
        )]
        no_save: bool,
        #[arg(long, help = "Change fans that Coldplate takes for pumps too")]
        force: bool,
        #[arg(
            long,
            help = "Write alarm settings that would act on the signal output at once"
        )]
        alarm_now: bool,
        #[arg(
            long,
            help = "Write bytes Coldplate does not know from a file that is not this OCTO's own dump"
        )]
        unknown_bytes: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(about = "Print the serial number, versions and active profile of the OCTO")]
    Info,
    #[cfg(feature = "bench")]
    #[command(
        about = "Supply software sensor values for a while, for example: soft1=45.5 soft2=60%"
    )]
    Feed {
        #[arg(
            required = true,
            value_name = "SOFTn=VALUE",
            help = "A temperature in °C, or a percentage when followed by %"
        )]
        values: Vec<String>,
        #[arg(
            long,
            default_value_t = 10,
            help = "Seconds to supply values, at most once a second. Use 0 to watch only"
        )]
        seconds: u32,
        #[arg(
            long,
            default_value_t = 0,
            help = "Seconds to watch without sending after the feed. Use this to allow time for the last status report. The combined duration must be positive"
        )]
        watch_after: u32,
        #[arg(
            long,
            help = "Supply values that reach a fan Coldplate takes for a pump, or the fan a pump follows, too"
        )]
        force: bool,
    },
    #[cfg_attr(
        feature = "bench",
        command(
            about = "Lay offsets and a scale over fan controllers for a while, for example: fan8.input=1.5 fan8.output=10 fan8.scale=1.2"
        )
    )]
    #[cfg_attr(
        not(feature = "bench"),
        command(
            about = "Reset the fan overrides and strip brightness scales an OCTO holds, for example ones left by a service that no longer uses it. Needs --clear-all"
        )
    )]
    Override(overrides::Options),
    #[command(about = "Read all devices together and print one report to review for issue #68")]
    Collect(coldplate_collect::Options),
    #[command(
        about = "Read local diagnostics for connected Aqua Computer devices. Keep the output private. For a public report, use the collector at https://github.com/sknowledge1/Coldplate/issues/68"
    )]
    Probe {
        #[arg(
            long,
            default_value_t = 3,
            help = "How long to listen to each device, in seconds"
        )]
        seconds: u64,
        #[arg(
            long,
            help = "Leave the serial numbers, and the older devices' device key, in the report"
        )]
        with_serial: bool,
    },
    #[command(about = "Save the raw status, settings and names reports to a folder")]
    Dump {
        #[arg(help = "Folder to write the reports into; created if missing")]
        dir: PathBuf,
    },
    #[command(
        about = "Record every report a device sends by itself: one line each, the time in UTC and the bytes in hex. Nothing is written to the device, so it can run beside the service. Keep recordings private"
    )]
    Record {
        #[arg(
            required_unless_present = "changes",
            help = "A new file to write the lines into; an existing one is refused"
        )]
        file: Option<PathBuf>,
        #[arg(
            long,
            value_name = "NODE",
            help = "The device's node, as `probe` names it; without it, the OCTO"
        )]
        node: Option<PathBuf>,
        #[arg(long, default_value_t = 60, help = "How long to record, in seconds")]
        seconds: u64,
        #[arg(long, help = "Print which bytes change from one report to the next")]
        changes: bool,
        #[arg(long, help = "Leave the serial numbers in")]
        with_serial: bool,
    },
    #[command(
        about = "Print the active global profile, or make the global profile of this number the active one, as the window does. Pump marks do not apply: the profile's actions run as set up"
    )]
    Profile { number: Option<u8> },
    #[command(
        about = "Print an input value, or set it, for example: fan-boost=30. The service keeps it inside the input value's range. Pump marks do not apply"
    )]
    Input {
        #[arg(value_name = "ID[=VALUE]")]
        input: String,
    },
    #[command(
        about = "Do what the hotkey of this name does, as pressing it would. Exits with status 1 if any action fails. Pump marks do not apply"
    )]
    Hotkey { name: String },
    #[command(
        about = "Show which fans of the OCTO open in the service are taken for pumps, and why, or mark one as a pump, as not a pump, or remove its mark. Goes through the Coldplate service. No device setting changes",
        long_about = "Show which fans of the OCTO open in the service are taken for pumps, and why, or mark one as a pump, as not a pump, or remove its mark. Goes through the Coldplate service. No device setting changes\n\nset, restore --apply and override leave a pump, and the fans whose settings it uses, alone without --force. Automatic removes the mark, so the name decides. The service then marks a fan whose name contains \"pump\" as a pump again; only not-pump takes such a fan out. Taking protection away needs --confirm."
    )]
    PumpMark {
        #[arg(value_name = "fanN", value_parser = pump_marks::fan_arg, help = "The fan to show or mark, fan1 to fan8")]
        fan: Option<coldplate_proto::octo::Fan>,
        #[arg(value_enum, requires = "fan")]
        choice: Option<pump_marks::Choice>,
        #[arg(
            long,
            requires = "choice",
            help = "Confirm a mark that takes pump protection away"
        )]
        confirm: bool,
    },
    #[command(
        about = "Show OCTO screen lighting, or start or stop screen sharing through the service"
    )]
    Screen {
        #[command(subcommand)]
        action: Option<through::ScreenAction>,
    },
    #[command(
        about = "Print the values the Coldplate service has: one line each with ID, value and unit, \"-\" for a value it cannot read"
    )]
    Values {
        #[arg(help = "Only print values whose ID or name contains this text")]
        filter: Option<String>,
        #[arg(long, help = "Print one JSON object per reading instead")]
        json: bool,
        #[arg(long, help = "Go on printing every new reading, once a second")]
        watch: bool,
    },
    #[command(
        about = "Say whether the Coldplate service runs and has the OCTO open. Exit status 0: it runs with the OCTO; 1: it runs without; 2: it does not run or does not answer"
    )]
    Service,
    #[command(
        about = "Show which OCTO the Coldplate service remembers and has open, and the other OCTOs connected. Goes through the Coldplate service"
    )]
    Octo {
        #[command(subcommand)]
        action: Option<choose::Action>,
    },
    #[command(about = "Commands for the QUADRO (reading tried on real hardware, writing not yet)")]
    Quadro {
        #[arg(
            long,
            help = "USB serial number from the QUADRO System page. Required with several QUADROs"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: quadro::Command,
    },
    #[command(about = "Read the aquastream ULTIMATE (not yet tested on real hardware)")]
    AquastreamUltimate {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details. Required with several aquastream ULTIMATE pumps"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: aquastream::Command,
    },
    #[command(about = "Read the aquastream XT (not yet tested on real hardware)")]
    AquastreamXt {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details. Required with several aquastream XT pumps"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: aquastream_xt::Command,
    },
    #[command(about = "Read a high flow USB or mps flow meter (not yet tested on real hardware)")]
    HighflowUsb {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details. Required with several meters"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: highflow_usb::Command,
    },
    #[command(about = "Read the AMPINEL power monitor (not yet tested on real hardware)")]
    Ampinel {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details. Required with several AMPINELs"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: ampinel::Command,
    },
    #[command(about = "Read the poweradjust 3 (not yet tested on real hardware)")]
    Poweradjust3 {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details. Required with several poweradjust 3 controllers"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: poweradjust3::Command,
    },
    #[command(
        name = "d5next",
        about = "Commands for the D5 NEXT (not yet tested on real hardware)"
    )]
    D5Next {
        #[arg(
            long,
            help = "USB serial number from Device Details. Required to change settings or select one of several D5 NEXT pumps"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: d5next::Command,
    },
    #[command(about = "Commands for the high flow NEXT (not yet tested on real hardware)")]
    Highflow {
        #[arg(
            long,
            help = "USB serial number from Device Details. Required with several high flow NEXT meters"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: highflow::Command,
    },
    #[command(about = "Read the original farbwerk over USB (not yet tested on real hardware)")]
    Farbwerk {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details. Required with several farbwerk controllers"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: farbwerk_usb::Command,
    },
    #[command(
        name = "farbwerk360",
        about = "Commands for the farbwerk 360 (not yet tested on real hardware)"
    )]
    Farbwerk360 {
        #[arg(
            long,
            help = "USB serial number from Device Details. Required with several farbwerk 360 controllers"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: farbwerk360::Command,
    },
    #[command(
        about = "Commands that read the aquaero (tried on real hardware). Change it in the window"
    )]
    Aquaero {
        #[command(subcommand)]
        command: aquaero::Command,
    },
    #[command(about = "Commands for the LEAKSHIELD (not yet tested on real hardware)")]
    Leakshield {
        #[arg(
            long,
            help = "USB serial number from Device Details. Required with several LEAKSHIELD devices"
        )]
        serial: Option<String>,
        #[command(subcommand)]
        command: leakshield::Command,
    },
    #[command(
        name = "homeassistant",
        about = "Show the Home Assistant API's state or put an input back at its startup value. Goes through the Coldplate service"
    )]
    HomeAssistant {
        #[command(subcommand)]
        command: homeassistant::Command,
    },
}

#[derive(Debug)]
struct OutputClosed;

impl fmt::Display for OutputClosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("standard output was closed")
    }
}

impl Error for OutputClosed {}

type CommandResult = Result<(), Box<dyn Error>>;

fn main() -> ExitCode {
    coldplate_i18n::set_language(coldplate_i18n::system_language());
    let mut cli = Cli::parse();
    if matches!(cli.command, Command::Service) {
        return through::state();
    }
    if matches!(
        cli.command,
        Command::HomeAssistant {
            command: homeassistant::Command::Status
        }
    ) {
        return homeassistant::status();
    }
    if writes(&cli.command)
        && let Some(look) = package::Look::read()
        && !look.standing().may_drive()
    {
        eprintln!("coldplatectl: {}", only_reads(&look));
        return ExitCode::FAILURE;
    }
    if let Some((heard, writing)) = heard_for(&cli.command) {
        let selected = |serial: &mut Option<String>, found: Found| {
            if !found.serial.is_empty() {
                *serial = Some(found.serial);
            }
            let node = found
                .node
                .ok_or_else(|| format!("the selected {} has no hidraw device file", heard.name))?;
            listen::on_node(&heard, &node)
        };
        let listened = match &mut cli.command {
            Command::Highflow { serial, .. } => {
                coldplate_device::highflow::HighFlow::selected(serial.as_deref())
                    .map_err(Box::<dyn Error>::from)
                    .and_then(|found| selected(serial, found))
            }
            Command::Farbwerk360 { serial, .. } => {
                coldplate_device::farbwerk360::Farbwerk360::selected(serial.as_deref())
                    .map_err(Box::<dyn Error>::from)
                    .and_then(|found| selected(serial, found))
            }
            #[cfg(feature = "bench")]
            Command::Leakshield { serial, .. } => {
                coldplate_device::leakshield::LeakShield::selected(serial.as_deref())
                    .map_err(Box::<dyn Error>::from)
                    .and_then(|found| {
                        if found.serial.is_empty() {
                            return Err(tr(
                                "The LEAKSHIELD needs a USB serial number to receive a feed.",
                            )
                            .into());
                        }
                        selected(serial, found)
                    })
            }
            Command::Quadro { serial, .. } => {
                quadro::selected(serial.as_deref()).and_then(|selected| {
                    *serial = Some(selected.serial);
                    let node = selected
                        .node
                        .ok_or("the selected QUADRO has no hidraw device file")?;
                    listen::on_node(&heard, &node)
                })
            }
            _ => listen::listen(&heard),
        };
        let checked =
            listened
                .map_err(|error| error.to_string())
                .and_then(|listened| match listened {
                    listen::Listened::NoDevice => Ok(None),
                    listen::Listened::Heard(look) if writing => {
                        listen::refuse_before_change(&heard, look)
                    }
                    listen::Listened::Heard(look) => listen::refuse_firmware_1(&heard, look),
                });
        match checked {
            Ok(None) => {}
            Ok(Some(warning)) => eprintln!("coldplatectl: {warning}"),
            Err(refused) => {
                eprintln!("coldplatectl: {refused}");
                return ExitCode::FAILURE;
            }
        }
    }
    let result = match cli.command {
        Command::Telemetry { choice } => telemetry(&choice),
        Command::Status => status(),
        Command::RetrySave => retry_save(),
        Command::AlarmRecovery { choice, confirm } => alarm_recovery(choice, confirm),
        Command::StateRecovery { choice, confirm } => state_recovery(choice, confirm),
        Command::SettingsRecovery { choice, confirm } => settings_recovery(choice, confirm),
        Command::Get { filter } => get(filter.as_deref()),
        Command::Set {
            changes,
            force,
            alarm_now,
        } => set(&changes, force, alarm_now),
        Command::Name { names } => name(&names),
        Command::Diff { file, other } => diff(&file, other.as_deref()),
        Command::Restore {
            file,
            apply,
            no_save,
            force,
            alarm_now,
            unknown_bytes,
            no_keep,
        } => restore(
            &file,
            apply,
            !no_save,
            Lifted {
                pumps: force,
                alarms: alarm_now,
                unknown_bytes,
            },
            Keep::unless(no_keep),
        ),
        Command::Info => info(),
        Command::Override(options) => options.run(),
        #[cfg(feature = "bench")]
        Command::Feed {
            values,
            seconds,
            watch_after,
            force,
        } => octo::feed(&values, seconds, watch_after, force),
        Command::Collect(options) => coldplate_collect::print_report(options),
        Command::Probe {
            seconds,
            with_serial,
        } => probe(seconds, with_serial),
        Command::Dump { dir } => dump(&dir),
        Command::Profile { number } => through::profile(number),
        Command::Input { input } => through::input(&input),
        Command::Hotkey { name } => through::hotkey(&name),
        Command::PumpMark {
            fan,
            choice,
            confirm,
        } => pump_marks::run(fan, choice, confirm),
        Command::Screen { action } => through::screen(action),
        Command::Values {
            filter,
            json,
            watch,
        } => through::values(filter.as_deref(), json, watch),
        Command::Service => Ok(()),
        Command::Octo { action } => choose::run(action),
        Command::Record {
            file,
            node,
            seconds,
            changes,
            with_serial,
        } => record::record(&record::Wanted {
            file: file.as_deref(),
            node: node.as_deref(),
            seconds,
            changes,
            with_serial,
        }),
        Command::Quadro { command, serial } => quadro::run(command, serial.as_deref()),
        Command::AquastreamUltimate { serial, command } => {
            aquastream::run(serial.as_deref(), command)
        }
        Command::Ampinel { serial, command } => ampinel::run(serial.as_deref(), command),
        Command::AquastreamXt { serial, command } => aquastream_xt::run(serial.as_deref(), command),
        Command::HighflowUsb { serial, command } => highflow_usb::run(serial.as_deref(), command),
        Command::Poweradjust3 { serial, command } => poweradjust3::run(serial.as_deref(), command),
        Command::D5Next { serial, command } => d5next::run(serial.as_deref(), command),
        Command::Highflow { command, serial } => highflow::run(command, serial.as_deref()),
        Command::Farbwerk { serial, command } => farbwerk_usb::run(serial.as_deref(), command),
        Command::Farbwerk360 { serial, command } => farbwerk360::run(serial.as_deref(), command),
        Command::Aquaero { command } => aquaero::run(command),
        Command::Leakshield { command, serial } => leakshield::run(serial.as_deref(), command),
        Command::HomeAssistant { command } => homeassistant::run(command),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.is::<OutputClosed>() => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("coldplatectl: {error}");
            ExitCode::FAILURE
        }
    }
}

fn telemetry(choice: &str) -> CommandResult {
    use coldplate_ipc::telemetry;
    if choice != "status" {
        telemetry::set_enabled(choice == "on")?;
    }
    let setting = if telemetry::enabled()? { "on" } else { "off" };
    println!("Telemetry: {setting}");
    if telemetry::HOST.is_empty() {
        println!("No telemetry server configured in this build.");
    }
    Ok(())
}

fn writes(command: &Command) -> bool {
    match command {
        Command::Set { .. }
        | Command::Name { .. }
        | Command::RetrySave
        | Command::Override(_)
        | Command::Restore { apply: true, .. }
        | Command::StateRecovery {
            choice: Some(_), ..
        }
        | Command::AlarmRecovery {
            choice: Some(_),
            confirm: true,
        }
        | Command::SettingsRecovery {
            choice: Some(_),
            confirm: true,
        }
        | Command::Profile { number: Some(_) }
        | Command::PumpMark {
            choice: Some(_), ..
        }
        | Command::Octo {
            action: Some(choose::Action::Remember { apply: Some(_), .. }),
        }
        | Command::Hotkey { .. } => true,
        Command::Input { input } => input.contains('='),
        Command::Screen { action } => action.is_some(),
        #[cfg(feature = "bench")]
        Command::Quadro {
            command: quadro::Command::Feed { apply, .. },
            ..
        } => *apply,
        Command::Quadro { command, .. } => matches!(
            command,
            quadro::Command::Set { .. }
                | quadro::Command::Curve { apply: true, .. }
                | quadro::Command::Name { .. }
                | quadro::Command::Restore { apply: true, .. }
        ),
        Command::Highflow { command, .. } => matches!(
            command,
            highflow::Command::Set { .. }
                | highflow::Command::CopyEffect { apply: true, .. }
                | highflow::Command::Name { .. }
                | highflow::Command::ResetVolume { .. }
                | highflow::Command::Restore { apply: true, .. }
        ),
        Command::Farbwerk360 { command, .. } => matches!(
            command,
            farbwerk360::Command::Set { .. }
                | farbwerk360::Command::CopyEffect { apply: true, .. }
                | farbwerk360::Command::MoveController { apply: true, .. }
                | farbwerk360::Command::DuplicateController { apply: true, .. }
                | farbwerk360::Command::RemoveController { apply: true, .. }
                | farbwerk360::Command::Restore { apply: true, .. }
        ),
        #[cfg(feature = "bench")]
        Command::Leakshield {
            command: leakshield::Command::Feed(_),
            ..
        } => true,
        #[cfg(feature = "bench")]
        Command::Feed { .. } => true,
        Command::HomeAssistant { command } => !matches!(command, homeassistant::Command::Status),
        _ => false,
    }
}

fn heard_for(command: &Command) -> Option<(listen::Heard, bool)> {
    use coldplate_device::{farbwerk360::Farbwerk360, highflow::HighFlow, quadro::Quadro};
    use coldplate_proto::{farbwerk360 as fw, highflow as hf, quadro as qd};

    let family = |name: &'static str,
                  find: fn() -> io::Result<Vec<PathBuf>>,
                  report_id: u8,
                  known_len: usize| listen::Heard {
        name,
        find,
        report_id,
        firmware_offset: STATUS_FIRMWARE_OFFSET,
        known_len,
        firmware_offset_confirmed: true,
    };
    let quadro = family(
        "QUADRO",
        Quadro::find,
        qd::STATUS_REPORT_ID,
        qd::STATUS_REPORT_MIN_LEN,
    );
    let highflow = family(
        "high flow NEXT",
        HighFlow::find,
        hf::STATUS_REPORT_ID,
        hf::STATUS_REPORT_MIN_LEN,
    );
    let farbwerk = family(
        "farbwerk 360",
        Farbwerk360::find,
        fw::STATUS_REPORT_ID,
        fw::STATUS_REPORT_MIN_LEN,
    );
    let writing = writes(command);
    let heard = match command {
        Command::Quadro { command, .. } => match command {
            #[cfg(feature = "bench")]
            quadro::Command::Feed { .. } => return None,
            quadro::Command::Get { .. }
            | quadro::Command::Dump { .. }
            | quadro::Command::Curve { apply: false, .. }
            | quadro::Command::Restore { apply: false, .. } => quadro,
            _ if writing => quadro,
            _ => return None,
        },
        Command::Highflow { command, .. } => match command {
            highflow::Command::Get { .. }
            | highflow::Command::Dump { .. }
            | highflow::Command::CopyEffect { apply: false, .. }
            | highflow::Command::Restore { apply: false, .. } => highflow,
            _ if writing => highflow,
            _ => return None,
        },
        Command::Farbwerk360 { command, .. } => match command {
            farbwerk360::Command::Get { .. }
            | farbwerk360::Command::Dump { .. }
            | farbwerk360::Command::CopyEffect { apply: false, .. }
            | farbwerk360::Command::MoveController { apply: false, .. }
            | farbwerk360::Command::DuplicateController { apply: false, .. }
            | farbwerk360::Command::RemoveController { apply: false, .. }
            | farbwerk360::Command::Restore { apply: false, .. } => farbwerk,
            _ if writing => farbwerk,
            _ => return None,
        },
        #[cfg(feature = "bench")]
        Command::Leakshield {
            command: leakshield::Command::Feed(_),
            ..
        } => leakshield::feed::HEARD,
        _ => return None,
    };
    Some((heard, writing))
}

fn only_reads(look: &package::Look) -> String {
    let chosen = look.own.other();
    let tool = match chosen {
        package::Kind::Flatpak => format!("flatpak run --command=coldplatectl {APP_ID}"),
        package::Kind::AppImage => {
            let image = look
                .other_record()
                .and_then(|record| record.path.clone())
                .unwrap_or_else(|| {
                    format!("Coldplate-{}-x86_64.AppImage", env!("CARGO_PKG_VERSION")).into()
                });
            format!("\"{}\" coldplatectl", image.display())
        }
    };
    // i18n: printed by coldplatectl; {0} is the kind of installation chosen, {1} this one ("AppImage" or "Flatpak"), {2} a command
    trf(
        "Coldplate is set to use the {0}, so coldplatectl from this {1} only reads. Make changes with the {0}'s: {2}",
        &[&chosen.name(), &look.own.name(), &tool],
    )
}

fn firmware_note(known: &versions::Known, firmware: u16) -> String {
    known
        .note(firmware)
        .map_or_else(String::new, |note| format!(" {note}"))
}

fn print(text: &str) -> CommandResult {
    if cfg!(test) {
        print!("{text}");
        return Ok(());
    }
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Err(OutputClosed.into()),
        result => Ok(result?),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    ReadOnly,
    ReadWrite,
}

#[derive(Clone, Copy)]
struct Lifted {
    pumps: bool,
    alarms: bool,
    unknown_bytes: bool,
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "bench"))]
mod feed_tests {
    use coldplate_device::octo::Error as OctoError;

    use super::*;
    use octo::{FeedPort, run_feed};

    #[derive(Default)]
    struct Script {
        now: u64,
        interval: u64,
        checks: u64,
        restart: u64,
        sent: Vec<u64>,
        reports: Vec<(u64, bool)>,
    }

    impl FeedPort for &mut Script {
        fn elapsed(&self) -> Duration {
            Duration::from_millis(self.now)
        }

        fn prepare(&mut self) -> CommandResult {
            self.checks += 1;
            Ok(())
        }

        fn send(&mut self) -> CommandResult {
            assert_eq!(self.checks, self.sent.len() as u64 + 1);
            self.sent.push(self.now);
            Ok(())
        }

        fn observe(&mut self, timeout: Duration) -> Result<(), OctoError> {
            let until = self.now + timeout.as_millis() as u64;
            let next = (self.now / self.interval + 1) * self.interval;
            if next > until {
                self.now = until;
                return Err(OctoError::NoStatus);
            }
            self.now = next;
            if self.restart == self.now {
                return Err(std::io::Error::other("device restarted").into());
            }
            Ok(())
        }

        fn wait(&mut self, duration: Duration) {
            self.now += duration.as_millis() as u64;
        }

        fn report(&mut self, second: u64, sent: bool) -> CommandResult {
            self.reports.push((second, sent));
            Ok(())
        }
    }

    fn replay(seconds: u32, watch: u32, interval: u64, restart: u64, succeeds: bool) -> Script {
        let mut port = Script {
            interval,
            restart,
            ..Script::default()
        };
        let result = run_feed(seconds, watch, || Ok(&mut port));
        assert_eq!(result.is_ok(), succeeds, "{result:?}");
        port
    }

    #[test]
    fn reports_do_not_set_the_feed_rate_or_extend_the_watch() {
        let fast = replay(4, 2, 250, 0, true);
        assert_eq!(fast.now, 6000);
        assert_eq!(fast.sent, [0, 1000, 2000, 3000]);
        let expected: Vec<_> = (1..=6).map(|s| (s, s <= 4)).collect();
        assert_eq!(fast.reports, expected);
        let slow = replay(4, 2, 1500, 0, true);
        assert_eq!(slow.now, 6000);
        assert_eq!(slow.sent, [0, 1500, 3000]);
        assert_eq!(slow.reports, [(1, true), (2, true), (4, true), (5, false)]);
    }

    #[test]
    fn watching_is_silent_and_a_timeout_or_restart_stops_the_feed() {
        let silent = replay(0, 2, 250, 0, true);
        assert_eq!(silent.now, 2000);
        assert_eq!(silent.checks, 0);
        assert_eq!(silent.reports, [(1, false), (2, false)]);
        for (seconds, limit) in [(2, 2000), (8, 3000)] {
            let missing = replay(seconds, 0, 4000, 0, false);
            assert_eq!(missing.sent, [0]);
            assert_eq!(missing.now, limit);
        }
        assert_eq!(replay(4, 0, 250, 500, false).sent, [0]);
        assert_eq!(replay(0, 2, 1500, 0, true).reports, [(1, false)]);
        let measured = replay(4, 2, 1010, 0, true);
        assert_eq!(measured.now, 6000);
        assert_eq!(measured.sent, [0, 1010, 2020, 3030]);
        assert_eq!(measured.reports.last(), Some(&(5, false)));
        assert_eq!(replay(0, 2, 2500, 0, false).now, 2000);
    }
}
