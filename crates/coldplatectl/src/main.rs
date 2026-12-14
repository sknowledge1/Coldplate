#![forbid(unsafe_code)]
#![deny(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fmt::{self, Write as _};
use std::fs;
use std::io::{self, BufRead, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

mod ampinel;
mod aquaero;
mod aquastream;
mod aquastream_xt;
mod choose;
mod d5next;
mod farbwerk360;
mod farbwerk_usb;
mod highflow;
mod highflow_usb;
mod homeassistant;
mod leakshield;
mod listen;
mod overrides;
mod poweradjust3;
mod quadro;
mod record;
mod through;

use clap::{Parser, Subcommand};
use coldplate_device::hidraw::{self, Found};
use coldplate_device::octo::{Error as OctoError, Octo, OctoBulk, SAVE_DELAY, Target};
use coldplate_i18n::{tr, trf, trn};
use coldplate_ipc::folders::{self, Folders};
use coldplate_ipc::octo::{Change, Review, touched};
use coldplate_ipc::{
    Event, FAN_PROGRAMS, MOST_EVENT_LINE, Request, SettingChange, hex, is_pump, package,
    read_message, write_message,
};
use coldplate_proto::devices::AQUAERO_4;
use coldplate_proto::octo::{
    Difference, Fan, NAMES_REPORT_ID, NAMES_REPORT_LEN, NameSlot, Names, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_LEN, Setting,
    Settings, SoftwareSensor, SoftwareSensorValue, Status, Temperature, USB_PRODUCT_ID,
    alarm_settings_differ, alarms_raised_at_once, blank_serial,
};
use coldplate_proto::versions::{self, Look};
use serde::Deserialize;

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

#[derive(Clone, Copy, clap::ValueEnum)]
enum AlarmChoice {
    SwitchOn,
    LeaveOff,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum StateChoice {
    Retry,
    Reset,
    AcceptAlarms,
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
        about = "Change settings, for example: fan8.mode=power-preset fan8.power=25",
        long_about = "Change settings, for example: fan8.mode=power-preset fan8.power=25\n\nSetting profile=N changes only the number. Use the Profiles page to load the stored settings."
    )]
    Set {
        #[arg(required = true, value_name = "NAME=VALUE")]
        changes: Vec<String>,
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
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(about = "Change stored names, for example: fan8=\"Rear fan\"")]
    Name {
        #[arg(required = true, value_name = "SLOT=TEXT")]
        names: Vec<String>,
        #[arg(
            long,
            help = "Do not make the device keep the names across a power loss; refused while the Coldplate service runs"
        )]
        no_save: bool,
        #[arg(
            long,
            help = "With the service stopped, let a new name take a fan out of what Coldplate takes for pumps"
        )]
        force: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the names read from the device in Coldplate's folder"
        )]
        no_keep: bool,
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
            help = "How long to keep supplying the values"
        )]
        seconds: u32,
        #[arg(
            long,
            default_value_t = 0,
            help = "How long to keep watching the device after the last value was sent"
        )]
        watch_after: u32,
    },
    #[command(
        about = "Lay offsets and a scale over fan controllers for a while, for example: fan8.input=1.5 fan8.output=10 fan8.scale=1.2"
    )]
    Override(overrides::Options),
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
        about = "List fan and pump speed scales or change one in the service. Reset forgets the highest sustained speed. No device setting changes"
    )]
    SpeedScale {
        #[arg(help = "A speed ID from the list, for example octo/fan1/speed")]
        id: Option<String>,
        #[arg(value_enum, requires = "id")]
        action: Option<through::ScaleAction>,
    },
    #[command(
        about = "Show OCTO screen lighting, set an area, or start or stop screen sharing through the service"
    )]
    Screen {
        #[command(subcommand)]
        action: Option<through::ScreenAction>,
    },
    #[command(
        about = "Print the sound inputs of each OCTO LED controller or choose them. For example, led1=left led1.2=right sets the first two inputs. A source is none, both, left, right or filterN, N being the ID of a filter of the audio analysis. Goes through the Coldplate service"
    )]
    Sound {
        #[arg(value_name = "ledN[.M]=SOURCE")]
        sources: Vec<String>,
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
        about = "Commands for the aquaero (reading tried on real hardware, writing not shown to work yet)"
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
        about = "Switch the read-only Home Assistant API on or off and print what pairing needs. Goes through the Coldplate service"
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
        Command::Get { filter } => get(filter.as_deref()),
        Command::Set {
            changes,
            no_save,
            force,
            alarm_now,
            no_keep,
        } => set(&changes, !no_save, force, alarm_now, Keep::unless(no_keep)),
        Command::Name {
            names,
            no_save,
            force,
            no_keep,
        } => name(&names, !no_save, force, Keep::unless(no_keep)),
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
        Command::Feed {
            values,
            seconds,
            watch_after,
        } => feed(&values, seconds, watch_after),
        Command::Probe {
            seconds,
            with_serial,
        } => probe(seconds, with_serial),
        Command::Dump { dir } => dump(&dir),
        Command::Profile { number } => through::profile(number),
        Command::Input { input } => through::input(&input),
        Command::Hotkey { name } => through::hotkey(&name),
        Command::SpeedScale { id, action } => through::speed_scale(id.as_deref(), action),
        Command::Screen { action } => through::screen(action),
        Command::Sound { sources } => through::sound(&sources),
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
        | Command::Feed { .. }
        | Command::Override(_)
        | Command::Restore { apply: true, .. }
        | Command::StateRecovery {
            choice: Some(_), ..
        }
        | Command::AlarmRecovery {
            choice: Some(_),
            confirm: true,
        }
        | Command::Profile { number: Some(_) }
        | Command::SpeedScale {
            action: Some(_), ..
        }
        | Command::Octo {
            action: Some(choose::Action::Remember { apply: Some(_), .. }),
        }
        | Command::Hotkey { .. } => true,
        Command::Input { input } => input.contains('='),
        Command::Screen { action } => action.is_some(),
        Command::Sound { sources } => !sources.is_empty(),
        Command::Quadro { command, .. } => matches!(
            command,
            quadro::Command::Set { .. }
                | quadro::Command::Feed { apply: true, .. }
                | quadro::Command::SingleColour { apply: true, .. }
                | quadro::Command::DuplicateSingleColour { apply: true, .. }
                | quadro::Command::DuplicateEffect { apply: true, .. }
                | quadro::Command::RemoveEffect { apply: true, .. }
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
        Command::Aquaero { command } => {
            matches!(
                command,
                aquaero::Command::Set { .. }
                    | aquaero::Command::Speed { .. }
                    | aquaero::Command::AssignPreset { apply: Some(_), .. }
                    | aquaero::Command::AssignSharedPreset { apply: Some(_), .. }
                    | aquaero::Command::Preset { apply: Some(_), .. }
                    | aquaero::Command::SharedPreset { apply: Some(_), .. }
                    | aquaero::Command::Target { apply: Some(_), .. }
                    | aquaero::Command::SharedTarget { apply: Some(_), .. }
                    | aquaero::Command::SharedPoint { apply: Some(_), .. }
                    | aquaero::Command::SharedPointTemperature { apply: Some(_), .. }
                    | aquaero::Command::Point { apply: Some(_), .. }
                    | aquaero::Command::PointTemperature { apply: Some(_), .. }
            )
        }
        Command::D5Next { command, .. } => {
            matches!(
                command,
                d5next::Command::Calibrate { apply: Some(_), .. }
                    | d5next::Command::AlarmLimit { apply: Some(_), .. }
                    | d5next::Command::Fan { apply: Some(_), .. }
                    | d5next::Command::Lighting { apply: Some(_), .. }
                    | d5next::Command::Restore { apply: Some(_), .. }
            )
        }
        Command::Leakshield { command, .. } => matches!(
            command,
            leakshield::Command::Feed { .. } | leakshield::Command::Live { apply: true, .. }
        ),
        Command::HomeAssistant { command } => !matches!(
            command,
            homeassistant::Command::Status | homeassistant::Command::Pairing
        ),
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
            quadro::Command::Feed { .. }
            | quadro::Command::SingleColour { .. }
            | quadro::Command::DuplicateSingleColour { .. }
            | quadro::Command::DuplicateEffect { .. }
            | quadro::Command::RemoveEffect { .. } => return None,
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
        Command::Leakshield {
            command: leakshield::Command::Feed { .. },
            ..
        } => leakshield::HEARD,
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

fn service_octo() -> Result<Option<String>, Box<dyn Error>> {
    let Some(mut service) = service()? else {
        return Ok(None);
    };
    let selected = service.held(|event| match event {
        Event::Device { device, .. } => Some(device.map(|info| info.serial)),
        _ => None,
    })?;
    if selected.is_none() {
        eprintln!(
            "coldplatectl: the service has no OCTO open. Direct readings may come from another controller."
        );
    }
    Ok(selected)
}

struct OctoRead {
    device: Octo,
    report: Option<Vec<u8>>,
}

fn open_octo(serial: Option<&str>, features: bool) -> Result<OctoRead, Box<dyn Error>> {
    if serial.is_some() {
        let target = Target::find(serial)?.ok_or("the OCTO selected by the service is missing")?;
        let mut device = open_octo_at(target.node(), Access::ReadOnly)?;
        let report = device.read_status_report(STATUS_TIMEOUT)?;
        target.check_status(&Status::parse(&report)?)?;
        target.recheck()?;
        return Ok(OctoRead {
            device,
            report: Some(report),
        });
    }
    let nodes = Octo::find()?;
    let node = match nodes.as_slice() {
        [] => return Err("no OCTO is connected".into()),
        [node] => node,
        _ => {
            return Err(
                "several OCTOs are connected. Choose one on the Service page or with coldplatectl octo remember SERIAL".into(),
            );
        }
    };
    let mut device = open_octo_at(node, Access::ReadOnly)?;
    let report = match device.read_status_report(STATUS_TIMEOUT) {
        Ok(report) => Some(report),
        Err(OctoError::NoStatus) => None,
        Err(error) => return Err(error.into()),
    };
    if features {
        let heard = listen::Heard {
            name: "OCTO",
            find: Octo::find,
            report_id: STATUS_REPORT_ID,
            firmware_offset: STATUS_FIRMWARE_OFFSET,
            known_len: STATUS_REPORT_LEN,
            firmware_offset_confirmed: true,
        };
        let look = report.as_ref().map(|bytes| {
            versions::look(
                bytes,
                STATUS_REPORT_ID,
                STATUS_FIRMWARE_OFFSET,
                STATUS_REPORT_LEN,
            )
        });
        if let Some(warning) = listen::refuse_firmware_1(&heard, look)? {
            eprintln!("coldplatectl: {warning}");
        }
    }
    Ok(OctoRead { device, report })
}

fn open_octo_at(node: &Path, access: Access) -> Result<Octo, Box<dyn Error>> {
    let opened = match access {
        Access::ReadOnly => Octo::open_read_only(node),
        Access::ReadWrite => Octo::open_read_write(node),
    };
    opened.map_err(|error| {
        if error.kind() == io::ErrorKind::ResourceBusy {
            busy(&error)
        } else {
            hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install).into()
        }
    })
}

struct OctoGuard {
    target: Target,
    last: Status,
    report: Vec<u8>,
}

impl OctoGuard {
    fn require_stopped() -> CommandResult {
        if coldplate_ipc::connect().is_some() {
            return Err("The Coldplate service is running. This direct OCTO command requires it to be stopped.".into());
        }
        Ok(())
    }

    fn open(access: Access) -> Result<(Octo, Self), Box<dyn Error>> {
        Self::require_stopped()?;
        let target = Target::find(None)?.ok_or("no OCTO is connected")?;
        let mut device = open_octo_at(target.node(), access)?;
        let report = device.read_status_report(STATUS_TIMEOUT)?;
        let last = Status::parse(&report)?;
        target.check_status(&last)?;
        target.recheck()?;
        Ok((
            device,
            Self {
                target,
                last,
                report,
            },
        ))
    }

    fn bulk(
        &self,
        device: &Octo,
    ) -> Result<(OctoBulk, coldplate_proto::octo::DeviceInfo), Box<dyn Error>> {
        Self::require_stopped()?;
        let bulk = open_bulk(device)?;
        self.target.recheck()?;
        let info = bulk.query()?;
        self.target.check_query(&self.last, &info)?;
        Ok((bulk, info))
    }

    fn read(&mut self, device: &mut Octo, timeout: Duration) -> Result<Status, OctoError> {
        let status = device.read_status(timeout)?;
        self.target.check_status(&status)?;
        if !same_run(&self.last, &status) {
            return Err(io::Error::other("the OCTO changed or restarted").into());
        }
        self.last.uptime_deciseconds = status.uptime_deciseconds;
        Ok(status)
    }

    fn before_write(&mut self, device: &mut Octo) -> CommandResult {
        let until = Instant::now() + STATUS_TIMEOUT;
        loop {
            match self.read(device, Duration::ZERO) {
                Err(OctoError::NoStatus) => break,
                Err(error) => return Err(error.into()),
                Ok(_) if Instant::now() >= until => return Err(OctoError::NoStatus.into()),
                Ok(_) => {}
            }
        }
        self.target.recheck()?;
        self.target.pin();
        Ok(())
    }

    fn save(&mut self, device: &mut Octo) -> CommandResult {
        self.before_write(device)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the OCTO save after the same device and run check; OctoGuard::save is listed, so each caller is marked"
        )]
        device.save()?;
        Ok(())
    }
}

fn same_run(last: &Status, now: &Status) -> bool {
    last.serial == now.serial
        && last.hardware == now.hardware
        && last.firmware == now.firmware
        && last.starts == now.starts
        && last.uptime_deciseconds <= now.uptime_deciseconds
}

fn open_bulk(device: &Octo) -> Result<OctoBulk, Box<dyn Error>> {
    OctoBulk::open(device.path()).map_err(|error| {
        if error.kind() == io::ErrorKind::ResourceBusy {
            busy(&error)
        } else {
            error.into()
        }
    })
}

fn busy(error: &io::Error) -> Box<dyn Error> {
    if coldplate_ipc::connect().is_some() {
        "the Coldplate service is using the device; stop it or use the window".into()
    } else {
        package::held_elsewhere(coldplate_device::hidraw::held_by_coldplate(error)).into()
    }
}

struct Service<R, W> {
    reader: R,
    writer: W,
}

fn service() -> io::Result<Option<Service<BufReader<UnixStream>, UnixStream>>> {
    let Some(stream) = coldplate_ipc::connect() else {
        return Ok(None);
    };
    stream.set_read_timeout(Some(SERVICE_TIMEOUT))?;
    let writer = stream.try_clone()?;
    Ok(Some(Service {
        reader: BufReader::new(stream),
        writer,
    }))
}

fn saved_by_service(save: bool) -> CommandResult {
    if save {
        return Ok(());
    }
    Err(
        "--no-save is not possible while the Coldplate service runs: the service saves what \
         it writes. Stop the service to try changes without saving them"
            .into(),
    )
}

fn refusal(message: &str) -> Box<dyn Error> {
    format!("the Coldplate service answered: {message}").into()
}

fn written_by_service() -> CommandResult {
    // i18n: printed by coldplatectl after the service wrote changed settings or names to the device
    let text = tr("Written and read back by the Coldplate service, which also saves it.");
    print(&format!("{text}\n"))
}

impl<R: BufRead, W: io::Write> Service<R, W> {
    fn next(&mut self, until: Instant) -> Result<Event, Box<dyn Error>> {
        const LATE: &str = "the Coldplate service did not answer in time";
        loop {
            if Instant::now() > until {
                return Err(LATE.into());
            }
            match read_message::<Event>(&mut self.reader, MOST_EVENT_LINE) {
                Ok(Some(event)) => return Ok(event),
                Ok(None) => return Err("the Coldplate service closed the connection".into()),
                Err(error) => match error.kind() {
                    io::ErrorKind::InvalidData => {}
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                        return Err(LATE.into());
                    }
                    _ => {
                        return Err(
                            format!("cannot read from the Coldplate service: {error}").into()
                        );
                    }
                },
            }
        }
    }

    fn held<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> Result<T, Box<dyn Error>> {
        write_message(&mut self.writer, &Request::Subscribe)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match self.next(until)? {
                event @ Event::Device { device: None, .. } => {
                    return pick(event).ok_or_else(|| {
                        "the Coldplate service is running and has no OCTO open at the moment".into()
                    });
                }
                Event::Failed { message } => return Err(refusal(&message)),
                event => {
                    if let Some(found) = pick(event) {
                        return Ok(found);
                    }
                }
            }
        }
    }

    fn settings(&mut self) -> Result<Settings, Box<dyn Error>> {
        let report = self.held(|event| match event {
            Event::Settings { report } => hex::decode(&report),
            _ => None,
        })?;
        Ok(Settings::from_report(&report)?)
    }

    fn status_report(&mut self) -> Result<Vec<u8>, Box<dyn Error>> {
        self.held(|event| match event {
            Event::History { samples } => hex::decode(samples.last()?.report.as_deref()?),
            Event::Sample(sample) => hex::decode(&sample.report?),
            _ => None,
        })
    }

    fn status(&mut self) -> Result<Status, Box<dyn Error>> {
        Ok(Status::parse(&self.status_report()?)?)
    }

    fn device(&mut self) -> Result<(String, Settings, Names), Box<dyn Error>> {
        let (mut serial, mut settings) = (String::new(), None);
        let names = self.held(|event| match event {
            Event::Device {
                device: Some(device),
                ..
            } => {
                serial = device.serial;
                None
            }
            Event::Settings { report } => {
                settings = hex::decode(&report);
                None
            }
            Event::Names { report } if settings.is_some() && !serial.is_empty() => {
                hex::decode(&report)
            }
            _ => None,
        })?;
        let settings = Settings::from_report(&settings.unwrap_or_default())?;
        Ok((serial, settings, Names::from_report(&names)?))
    }

    fn reviewed(&mut self) -> Result<(Review, Settings, Names), Box<dyn Error>> {
        let (mut protocol, mut device, mut settings) = (0, None, None);
        let names = self.held(|event| match event {
            Event::Hello { protocol: number, .. } => {
                protocol = number;
                None
            }
            Event::Device { device: Some(info), .. } => {
                if protocol < coldplate_ipc::OCTO_REVIEW_SINCE {
                    return Some(Err("This service cannot check the reviewed settings and names together. Update and restart the Coldplate service.".to_string()));
                }
                device = Some(info);
                settings = None;
                None
            }
            Event::Settings { report } => {
                settings = hex::decode(&report);
                None
            }
            Event::Names { report } if device.is_some() && settings.is_some() => {
                Some(hex::decode(&report).ok_or_else(|| "Invalid names from service".to_string()))
            }
            _ => None,
        })??;
        let settings = Settings::from_report(&settings.unwrap_or_default())?;
        let names = Names::from_report(&names)?;
        let review = Review::new(&device.ok_or("No OCTO connected")?, &settings, &names);
        Ok((review, settings, names))
    }

    fn ask(&mut self, request: &Request) -> CommandResult {
        write_message(&mut self.writer, request)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match self.next(until)? {
                Event::Done => return Ok(()),
                Event::Failed { message } => return Err(refusal(&message)),
                _ => {}
            }
        }
    }
}

fn state_recovery(choice: Option<StateChoice>, confirm: bool) -> CommandResult {
    use coldplate_ipc::state::Recovery;
    let mut service = service()?.ok_or("start the Coldplate service to review its state")?;
    let recovery = service.held(|event| match event {
        Event::Hello { protocol, .. } if protocol < coldplate_ipc::STATE_RECOVERY_SINCE => Some(
            Err("update and restart the Coldplate service to review its state"),
        ),
        Event::StateRecovery { recovery } => Some(Ok(recovery)),
        _ => None,
    })??;
    let Some(recovery) = recovery else {
        return print("No service state needs a decision now.\n");
    };
    print(&format!("{}\n", recovery.text()))?;
    if let Some(question) = recovery.question() {
        print(&format!("{question}\n"))?;
    }
    let request = match (&recovery, choice) {
        (Recovery::Alarms { .. }, None) => {
            return print("Use state-recovery accept-alarms --confirm to allow saves.\n");
        }
        (Recovery::Inaccessible, None) => {
            return print("Use state-recovery retry after restoring access.\n");
        }
        (Recovery::Damaged { .. }, None) => {
            return print(
                "Use state-recovery retry after restoring the file, or state-recovery reset --confirm to start fresh.\n",
            );
        }
        (Recovery::Inaccessible | Recovery::Damaged { .. }, Some(StateChoice::Retry)) => {
            Request::ReadState
        }
        (Recovery::Damaged { .. }, Some(StateChoice::Reset))
        | (Recovery::Alarms { .. }, Some(StateChoice::AcceptAlarms)) => {
            if !confirm {
                return print("Nothing changed. Add --confirm to accept.\n");
            }
            Request::ConfirmState { recovery }
        }
        _ => return Err("this choice does not apply. Review coldplatectl state-recovery".into()),
    };
    service.ask(&request)?;
    print(
        "State decision accepted. Run coldplatectl state-recovery to check for any remaining alarm review.\n",
    )
}

fn alarm_recovery(choice: Option<AlarmChoice>, confirm: bool) -> CommandResult {
    let mut service = service()?.ok_or("start the Coldplate service to review the alarm")?;
    let recovery = service.held(|event| match event {
        Event::Hello { protocol, .. } if protocol < coldplate_ipc::ALARM_RECOVERY_SINCE => Some(
            Err("update and restart the Coldplate service to review the alarm"),
        ),
        Event::AlarmRecovery { recovery } => Some(Ok(recovery)),
        _ => None,
    })??;
    let Some(recovery) = recovery else {
        return print("No alarm needs a decision.\n");
    };
    print(&format!("{}\n", recovery.text()))?;
    let Some(choice) = choice else {
        return print(
            "Choose alarm-recovery switch-on or alarm-recovery leave-off to review the effect.\n",
        );
    };
    let switch_on = matches!(choice, AlarmChoice::SwitchOn);
    print(&format!("{}\n", recovery.question(switch_on)))?;
    if !confirm {
        return print("Nothing changed. Add --confirm to accept.\n");
    }
    service.ask(&Request::ResolveAlarm {
        recovery,
        switch_on,
    })?;
    print("Alarm decision accepted.\n")
}

fn check_alarm_file(path: &Path, serial: &str) -> CommandResult {
    let records = coldplate_ipc::state::read(path)
        .and_then(|bytes| {
            bytes
                .map(|bytes| coldplate_ipc::state::Stored::decode(&bytes))
                .transpose()
        })
        .map_err(|error| {
            format!(
                "cannot check {}: {error}. Start the service and run coldplatectl state-recovery",
                path.display()
            )
        })?;
    let Some(records) = records else {
        return Ok(());
    };
    if records.check_alarms {
        return Err(
            "review the OCTO alarms first. Start the service and run coldplatectl state-recovery"
                .into(),
        );
    }
    if records.alarms_off.contains_key(serial) {
        return Err("an OCTO alarm may still be off. Start the Coldplate service and run coldplatectl alarm-recovery".into());
    }
    Ok(())
}

fn check_direct_alarm(device: &mut Octo, guard: &mut OctoGuard) -> CommandResult {
    guard.read(device, STATUS_TIMEOUT)?;
    let serial = guard.target.serial();
    let named = folders::named().map(|root| Folders::under(&root));
    let own = Folders::own();
    let shared = Folders::shared();
    if named.is_none() && own.is_none() && shared.is_none() {
        return Err("cannot find the service state to check for a pending alarm".into());
    }
    if let (None, Some(own), Some(shared)) = (&named, &own, &shared)
        && shared.missing(own)
    {
        return Err(
            "the Coldplate folder is missing. Restore access before writing settings or names"
                .into(),
        );
    }
    let flatpak = env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".var/app")
            .join(APP_ID)
            .join("data/coldplate/state.json")
    });
    for path in [named, own, shared]
        .into_iter()
        .flatten()
        .map(|folders| folders.state)
        .chain(flatpak)
    {
        check_alarm_file(&path, serial)?;
    }
    Ok(())
}

fn status() -> CommandResult {
    let OctoRead { device, report } = open_octo(service_octo()?.as_deref(), false)?;
    let report = report.ok_or(OctoError::NoStatus)?;
    let look = versions::look(
        &report,
        STATUS_REPORT_ID,
        STATUS_FIRMWARE_OFFSET,
        STATUS_REPORT_LEN,
    );
    if report.len() < STATUS_REPORT_LEN
        && let Look::Not(not) = look
    {
        if let Some(firmware) = report
            .get(STATUS_FIRMWARE_OFFSET..STATUS_FIRMWARE_OFFSET + 2)
            .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
        {
            print(&format!(
                "OCTO on {}, firmware {firmware}\n",
                device.path().display()
            ))?;
        }
        return Err(coldplate_device::octo::not_running(not).into());
    }
    let status = Status::parse(&report)?;

    let mut text = String::new();
    writeln!(
        text,
        "OCTO on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::OCTO, status.firmware)
    )?;
    if let Look::Not(not) = look {
        // i18n: printed by coldplatectl status; {0} says why Coldplate sends the device nothing
        let line = trf(
            "Coldplate sends nothing to this OCTO: {0}.",
            &[&coldplate_device::octo::not_running(not)],
        );
        writeln!(text, "{line}")?;
    }
    for (index, sensor) in status.temperatures.iter().enumerate() {
        if let Some(temperature) = sensor {
            writeln!(
                text,
                "Temperature {}:      {:6.2} °C",
                index + 1,
                temperature.celsius()
            )?;
        }
    }
    for (index, sensor) in status.software_sensors.iter().enumerate() {
        if let Some(temperature) = sensor {
            writeln!(
                text,
                "Software sensor {:2}: {:6.2} °C",
                index + 1,
                temperature.celsius()
            )?;
        }
    }
    for (index, fan) in status.fans.iter().enumerate() {
        writeln!(
            text,
            "Fan {}: {:5} rpm  {:6.2} %  {:5.2} V  {:5.3} A  {:5.2} W",
            index + 1,
            fan.rpm,
            fan.power_percent(),
            fan.volts(),
            fan.amps(),
            fan.watts()
        )?;
    }
    if let Some(held) = overrides::active(&status) {
        writeln!(text, "Overrides: {held}")?;
    }
    print(&text)
}

fn shown(setting: Setting, raw: i32) -> String {
    match setting.unit() {
        "" => setting.format(raw),
        unit => format!("{} {unit}", setting.format(raw)),
    }
}

pub(crate) fn unknown_setup_bits(fan: usize, bits: u8) -> Option<String> {
    (bits != 0).then(|| {
        // i18n: coldplatectl get (OCTO) and coldplatectl quadro get, after an output's start-boost line; {0} is an output such as fan3, {1} bits in hex such as 0x04
        trf(
            "{0}: the setup byte also holds bits {1}, which Coldplate does not know. It \
             knows 0x01 (hold-minimum-power) and 0x02 (start-boost).",
            &[&format!("fan{fan}"), &format!("{bits:#04x}")],
        )
    })
}

fn get(filter: Option<&str>) -> CommandResult {
    let device = open_octo(service_octo()?.as_deref(), true)?.device;
    let settings = device.read_settings()?;
    let names = device.read_names()?;
    let wanted = |key: &str| filter.is_none_or(|filter| key.contains(filter));

    let mut text = String::new();
    for setting in Setting::all() {
        let key = setting.to_string();
        if wanted(&key) {
            writeln!(text, "{key} = {}", shown(setting, settings.get(setting)))?;
        }
        if let Setting::StartBoost(fan) = setting
            && (wanted(&key) || wanted(&Setting::HoldMinimumPower(fan).to_string()))
            && let Some(line) = unknown_setup_bits(fan.number(), settings.unknown_setup_bits(fan))
        {
            writeln!(text, "{line}")?;
        }
    }
    for slot in NameSlot::all() {
        let key = format!("name.{slot}");
        if wanted(&key) {
            writeln!(text, "{key} = {:?}", names.get(slot))?;
        }
    }
    print(&text)
}

fn list_differences(differences: &[Difference]) -> String {
    let mut text = String::new();
    for difference in differences {
        let setting = difference.setting;
        let _ = writeln!(
            text,
            "{setting}: {} -> {}",
            shown(setting, difference.from),
            shown(setting, difference.to)
        );
    }
    text
}

fn finish_write(device: &mut Octo, guard: &mut OctoGuard, save: bool) -> CommandResult {
    if !save {
        return print("Written and read back. Not saved: a power loss will undo this.\n");
    }
    let told = print(&format!(
        "Written and read back. Saving in {:.1} s.\n",
        SAVE_DELAY.as_secs_f32()
    ));
    save_after(SAVE_DELAY, told, || {
        guard.read(device, STATUS_TIMEOUT)
            .map_err(Box::<dyn Error>::from)
            .and_then(|_| guard.before_write(device))
            .map_err(|why| format!("The change may still be active. It was not saved because the OCTO could not be verified. {why}"))?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the delayed OCTO save, after the OCTO is read and checked again; finish_write is listed, so each caller is marked"
        )]
        device.save()?;
        Ok(())
    })
}

fn save_after(
    wait: Duration,
    told: CommandResult,
    save: impl FnOnce() -> CommandResult,
) -> CommandResult {
    thread::sleep(wait);
    save()?;
    told?;
    print("Saved.\n")
}

fn warn_flow_source() {
    eprintln!(
        "coldplatectl: a flow source is not confirmed on a device: Coldplate assumes the \
         controller reads the flow as a temperature, 10 l/h as 1 °C"
    );
}

fn set(changes: &[String], save: bool, force: bool, alarm_now: bool, keep: Keep) -> CommandResult {
    let mut wanted = Vec::new();
    for change in changes {
        let (key, value) = change
            .split_once('=')
            .ok_or_else(|| format!("{change:?} is not of the form NAME=VALUE"))?;
        let setting: Setting = key.parse()?;
        let raw = setting
            .parse(value)
            .map_err(|error| format!("{setting} cannot be set to {value:?}: {error}"))?;
        wanted.push((setting, raw));
    }
    if wanted
        .iter()
        .any(|&(setting, raw)| matches!(setting, Setting::Source(_)) && raw == 4)
    {
        warn_flow_source();
    }

    let pumps = Pumps::read(force, &engine_files(force)?)?;
    if let Some(mut service) = service()? {
        saved_by_service(save)?;
        return set_through(&mut service, &wanted, pumps.as_ref(), alarm_now);
    }
    let (mut device, mut guard) = OctoGuard::open(Access::ReadWrite)?;
    let before = device.read_settings()?;
    let Some(after) = changed(&before, &wanted)? else {
        return Ok(());
    };
    if let Some(pumps) = &pumps {
        pumps.check_on(
            &device,
            guard.target.serial(),
            &before,
            &touched(&before, &after),
        )?;
    }
    check_alarms(&before, &after, alarm_now, || {
        Ok(guard.read(&mut device, STATUS_TIMEOUT)?)
    })?;
    check_direct_alarm(&mut device, &mut guard)?;
    keep_before_write(keep, "octo", device.path(), before.as_report(), false)?;
    guard.before_write(&mut device)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "OCTO settings from set, without a service"
    )]
    device.write_settings(&after)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the save after the write of set, after the unfinished-alarm check; none with --no-save"
    )]
    finish_write(&mut device, &mut guard, save)
}

fn changed(
    before: &Settings,
    wanted: &[(Setting, i32)],
) -> Result<Option<Settings>, Box<dyn Error>> {
    let mut after = before.clone();
    for &(setting, raw) in wanted {
        after.set(setting, raw)?;
    }
    let differences = before.differences(&after);
    if differences.is_empty() {
        print("The device already holds these values. Nothing written.\n")?;
        return Ok(None);
    }
    print(&list_differences(&differences))?;
    warn_octo_if_aquaero_present()?;
    Ok(Some(after))
}

fn set_through<R: BufRead, W: io::Write>(
    service: &mut Service<R, W>,
    wanted: &[(Setting, i32)],
    pumps: Option<&Pumps>,
    alarm_now: bool,
) -> CommandResult {
    let (before, after) = if let Some(pumps) = pumps {
        let (serial, before, names) = service.device()?;
        let Some(after) = changed(&before, wanted)? else {
            return Ok(());
        };
        pumps.check(&serial, &before, &names, &touched(&before, &after))?;
        (before, after)
    } else {
        let before = service.settings()?;
        let Some(after) = changed(&before, wanted)? else {
            return Ok(());
        };
        (before, after)
    };
    check_alarms(&before, &after, alarm_now, || service.status())?;
    let changes = wanted
        .iter()
        .map(|&(setting, value)| SettingChange {
            name: setting.to_string(),
            value,
        })
        .collect();
    service.ask(&Request::SetSettings { changes })?;
    written_by_service()
}

fn retry_save() -> CommandResult {
    let mut service = service()?.ok_or("The Coldplate service is not running.")?;
    let (review, _, _) = service.reviewed()?;
    service.ask(&Request::ApplyOcto {
        review: Box::new(review),
        change: Change::RetrySave,
    })?;
    print("Save sent for the current settings and names.\n")
}

fn name(names: &[String], save: bool, force: bool, keep: Keep) -> CommandResult {
    let mut wanted = Vec::new();
    for entry in names {
        let (key, text) = entry.split_once('=').ok_or_else(|| {
            // i18n: error printed by coldplatectl; {0} is what was typed, in quotes. SLOT=TEXT stays as it is
            trf("{0} is not of the form SLOT=TEXT", &[&format!("{entry:?}")])
        })?;
        wanted.push((key.parse::<NameSlot>()?, text));
    }

    if let Some(mut service) = service()? {
        saved_by_service(save)?;
        let (review, _, names) = service.reviewed()?;
        if renamed(&names, &wanted)?.is_none() {
            return Ok(());
        }
        let changes = wanted
            .into_iter()
            .map(|(slot, name)| (slot.to_string(), name.to_owned()))
            .collect();
        service.ask(&Request::ApplyOcto {
            review: Box::new(review),
            change: Change::Rename { changes },
        })?;
        return written_by_service();
    }
    let pumps = Pumps::read(force, &engine_files(force)?)?;
    let (mut device, mut guard) = OctoGuard::open(Access::ReadWrite)?;
    let before = device.read_names()?;
    let Some(after) = renamed(&before, &wanted)? else {
        return Ok(());
    };
    if let Some(pumps) = &pumps {
        pumps.check_names(guard.target.serial(), &before, &after)?;
    }
    check_direct_alarm(&mut device, &mut guard)?;
    keep_before_write(keep, "octo", device.path(), before.as_report(), true)?;
    guard.before_write(&mut device)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "OCTO names from name, without a service"
    )]
    let written = device.write_names(&after);
    if let Err(error) = written {
        let settings = device.read_settings();
        let names = device.read_names();
        let result = match names {
            Ok(names) if names == before => "The previous names are still on the OCTO.",
            Ok(names) if names == after => {
                "The requested names are on the OCTO but have not been saved."
            }
            _ => "The names on the OCTO are uncertain.",
        };
        let check = if settings.is_ok() {
            ""
        } else {
            " Settings could not be read."
        };
        return Err(
            format!("{error}. {result}{check} Check the device before another write.").into(),
        );
    }
    if !save {
        #[expect(
            clippy::disallowed_methods,
            reason = "with --no-save finish_write sends nothing and only prints"
        )]
        return finish_write(&mut device, &mut guard, false);
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the save that follows an OCTO names write"
    )]
    let saved = guard.save(&mut device);
    if let Err(error) = saved {
        let settings = device.read_settings();
        let names = device.read_names();
        let check = if settings.is_ok() && names.as_ref().is_ok_and(|names| names == &after) {
            "The OCTO holds the requested names. They may be lost at power off."
        } else {
            "Check the settings and names before writing again."
        };
        return Err(format!("The save was not confirmed. {check} {error}").into());
    }
    print("Names written and read back. Save sent.\n")
}

fn renamed(before: &Names, wanted: &[(NameSlot, &str)]) -> Result<Option<Names>, Box<dyn Error>> {
    let mut after = before.clone();
    let mut text = String::new();
    for &(slot, new_name) in wanted {
        let old_name = before.get(slot);
        after.set(slot, new_name).map_err(|error| {
            // i18n: error printed by coldplatectl; {0} is a name slot such as flow or led1, {1} the name asked for in quotes, {2} the reason
            trf(
                "{0} cannot be named {1}: {2}",
                &[&slot, &format!("{new_name:?}"), &error],
            )
        })?;
        if old_name != new_name {
            writeln!(text, "name.{slot}: {old_name:?} -> {new_name:?}")?;
        }
    }
    if after == *before {
        print(&format!(
            "{}\n",
            // i18n: printed by coldplatectl
            tr("The device already holds these names. Nothing written.")
        ))?;
        return Ok(None);
    }
    print(&text)?;
    Ok(Some(after))
}

#[derive(Default, Deserialize)]
struct EngineFile {
    #[serde(default)]
    pump_outputs: BTreeMap<String, BTreeMap<String, bool>>,
}

#[derive(Debug, Default)]
struct Pumps(Vec<BTreeMap<String, BTreeMap<Fan, bool>>>);

fn named(fan: Fan, names: &Names) -> String {
    match names.get(NameSlot::Fan(fan)) {
        name if name.is_empty() => format!("fan{}", fan.number()),
        name => format!("fan{} ({name:?})", fan.number()),
    }
}

fn loses_pump_name(fan: Fan, mark: Option<bool>, before: &Names, after: &Names) -> bool {
    let slot = NameSlot::Fan(fan);
    is_pump(mark, &before.get(slot)) && !is_pump(mark, &after.get(slot))
}

fn engine_files(skip: bool) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    if skip {
        return Ok(Vec::new());
    }
    let flatpak = env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".var/app")
            .join(APP_ID)
            .join("config/coldplate/engine.toml")
    });
    marks_files(
        folders::named().map(|folder| Folders::under(&folder)),
        Folders::own(),
        Folders::shared(),
        flatpak,
    )
}

fn marks_files(
    named: Option<Folders>,
    own: Option<Folders>,
    shared: Option<Folders>,
    flatpak: Option<PathBuf>,
) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    if let (None, Some(own), Some(shared)) = (&named, &own, &shared) {
        marks_reachable(own, shared)?;
    }
    let mut files = Vec::new();
    for file in [named, shared, own]
        .into_iter()
        .flatten()
        .map(|folders| folders.engine_file())
        .chain(flatpak)
    {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    Ok(files)
}

fn marks_reachable(own: &Folders, shared: &Folders) -> Result<(), Box<dyn Error>> {
    if shared.missing(own) {
        return Err(format!(
            "the settings folder {} is missing, so which fans are pumps is not known. \
             Add --force to go on without",
            shared.root.display()
        )
        .into());
    }
    Ok(())
}

impl Pumps {
    fn read(skip: bool, files: &[PathBuf]) -> Result<Option<Self>, Box<dyn Error>> {
        let mut pumps = Self::default();
        if skip {
            return Ok(None);
        }
        let mut guards = Vec::new();
        let mut missing = Vec::new();
        for file in files {
            let folder = coldplate_ipc::settings::parent(file);
            match coldplate_ipc::settings::read(folder).map_err(|error| {
                format!("cannot check pump marks in {}: {error}", file.display())
            })? {
                Some(guard) => guards.push(guard),
                None => {
                    missing.push(folder);
                    continue;
                }
            }
            let text = match fs::read_to_string(file) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot read {} to learn which fans are pumps: {error}. \
                         Add --force to go on without",
                        file.display()
                    )
                    .into());
                }
            };
            pumps.add(&text).map_err(|error| {
                format!(
                    "cannot learn from {} which fans are pumps: {}. Add --force to go on without",
                    file.display(),
                    error.message()
                )
            })?;
        }
        for folder in missing {
            if folder.try_exists()? {
                return Err(format!(
                    "{} appeared while checking pump marks. Try again",
                    folder.display()
                )
                .into());
            }
        }
        Ok(Some(pumps))
    }

    fn add(&mut self, text: &str) -> Result<(), toml::de::Error> {
        let file: EngineFile = toml::from_str(text)?;
        let mut serials = BTreeMap::new();
        for (serial, marks) in file.pump_outputs {
            let fans: &mut BTreeMap<Fan, bool> = serials.entry(serial).or_default();
            for (key, pump) in marks {
                let fan = key
                    .strip_prefix("fan")
                    .and_then(|number| number.parse().ok())
                    .and_then(Fan::from_number);
                if let Some(fan) = fan {
                    *fans.entry(fan).or_insert(pump) |= pump;
                }
            }
        }
        self.0.push(serials);
        Ok(())
    }

    fn marks(&self, serial: &str, fan: Fan) -> Vec<Option<bool>> {
        if self.0.is_empty() {
            return vec![None];
        }
        self.0
            .iter()
            .map(|file| file.get(serial).and_then(|marks| marks.get(&fan).copied()))
            .collect()
    }

    fn check_names(&self, serial: &str, before: &Names, after: &Names) -> CommandResult {
        if !Fan::all().any(|fan| loses_pump_name(fan, None, before, after)) {
            return Ok(());
        }
        for fan in Fan::all() {
            let marks = self.marks(serial, fan);
            if marks
                .into_iter()
                .any(|mark| loses_pump_name(fan, mark, before, after))
            {
                return Err(format!(
                    "{} is a pump by its name in Coldplate, and the new name would make it a fan; \
                     nothing was changed. Add --force to rename it anyway",
                    named(fan, before)
                )
                .into());
            }
        }
        Ok(())
    }

    fn check_on(
        &self,
        device: &Octo,
        serial: &str,
        settings: &Settings,
        touched: &[Fan],
    ) -> CommandResult {
        if touched.is_empty() {
            return Ok(());
        }
        self.check(serial, settings, &device.read_names()?, touched)
    }

    fn check(
        &self,
        serial: &str,
        settings: &Settings,
        names: &Names,
        touched: &[Fan],
    ) -> CommandResult {
        let named = |fan: Fan| named(fan, names);
        let pumps = Fan::all().filter(|&fan| {
            let name = names.get(NameSlot::Fan(fan));
            self.marks(serial, fan)
                .into_iter()
                .any(|mark| is_pump(mark, &name))
        });
        for pump in pumps {
            let mut fan = pump;
            let mut why = if self.marks(serial, pump).contains(&Some(true)) {
                format!("{} is marked as a pump in Coldplate", named(pump))
            } else {
                format!("{} is a pump by its name in Coldplate", named(pump))
            };
            for _ in 0..Fan::COUNT {
                if touched.contains(&fan) {
                    return Err(format!(
                        "{why}; nothing was changed. Add --force to change it anyway"
                    )
                    .into());
                }
                let leader = settings.mode(fan).leader();
                let Some(leader) = leader.filter(|leader| *leader != pump) else {
                    break;
                };
                why = format!(
                    "{} gives its settings to the pump {}",
                    named(leader),
                    named(pump)
                );
                fan = leader;
            }
        }
        Ok(())
    }
}

fn load_settings(file: &Path) -> Result<Settings, Box<dyn Error>> {
    let report =
        fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    Settings::from_report(&report).map_err(|error| format!("{}: {error}", file.display()).into())
}

fn describe_differences(from: &Settings, to: &Settings) -> (usize, String) {
    let differences = from.differences(to);
    let unexplained = from.unexplained_differences(to);
    let mut text = list_differences(&differences);
    text.push_str(&unknown_bytes(
        &unexplained,
        from.as_report(),
        to.as_report(),
        |_| None,
    ));
    (differences.len() + unexplained.len(), text)
}

fn diff(file: &Path, other: Option<&Path>) -> CommandResult {
    let from = load_settings(file)?;
    let to = match other {
        Some(other) => load_settings(other)?,
        None => open_octo(service_octo()?.as_deref(), true)?
            .device
            .read_settings()?,
    };
    let (count, text) = describe_differences(&from, &to);
    if count == 0 {
        return print("No differences.\n");
    }
    print(&text)
}

fn check_alarms(
    before: &Settings,
    after: &Settings,
    alarm_now: bool,
    status: impl FnOnce() -> Result<Status, Box<dyn Error>>,
) -> CommandResult {
    if alarm_now || !alarm_settings_differ(before, after) {
        return Ok(());
    }
    let status = status().map_err(|error| {
        format!(
            "cannot read what the alarms would see: {error}. Nothing written. Add --alarm-now \
             to write it anyway"
        )
    })?;
    let risks = alarms_raised_at_once(before, after, Some(&status));
    if risks.is_empty() {
        return Ok(());
    }
    let mut text = String::new();
    for risk in &risks {
        text.push_str(&highflow::wrapped(&format!("WARNING: {risk}")));
    }
    print(&text)?;
    Err(
        "this would act on the signal output at once; nothing written. Add --alarm-now to \
         write it anyway"
            .into(),
    )
}

#[derive(Clone, Copy)]
struct Lifted {
    pumps: bool,
    alarms: bool,
    unknown_bytes: bool,
}

fn own_octo_dump(
    file: &Path,
    unknown: usize,
    device_status: impl FnOnce() -> Option<Vec<u8>>,
) -> (bool, String) {
    if unknown == 0 {
        return (true, String::new());
    }
    if own_dump(file, device_status, |report| {
        Status::parse(report).ok().map(|s| s.serial)
    }) {
        return (true, String::new());
    }
    (false, dump_warning())
}

fn restore(file: &Path, apply: bool, save: bool, lifted: Lifted, keep: Keep) -> CommandResult {
    let wanted = load_settings(file)?;
    let pumps = Pumps::read(
        lifted.pumps || !apply,
        &engine_files(lifted.pumps || !apply)?,
    )?;
    if let Some(mut service) = service()? {
        if apply {
            saved_by_service(save)?;
        }
        let (review, current, names) = service.reviewed()?;
        let serial = &review.device.serial;
        let (count, mut text) = describe_differences(&current, &wanted);
        if count == 0 {
            return print("The device already matches this file. Nothing written.\n");
        }
        let unknown = current.unexplained_differences(&wanted).len();
        let (own, line) = own_octo_dump(file, unknown, || service.status_report().ok());
        text.push_str(&line);
        print(&text)?;
        if !apply {
            return preview_restore(count, own, lifted.unknown_bytes);
        }
        warn_octo_if_aquaero_present()?;
        check_limits(&wanted, &current)?;
        refuse_foreign_bytes(own, unknown, lifted.unknown_bytes)?;
        if let Some(pumps) = &pumps {
            pumps.check(serial, &current, &names, &touched(&current, &wanted))?;
        }
        check_alarms(&current, &wanted, lifted.alarms, || service.status())?;
        service.ask(&Request::ApplyOcto {
            review: Box::new(review),
            change: Change::Restore {
                settings: hex::encode(wanted.as_report()),
                force: lifted.pumps,
                alarm_now: lifted.alarms,
            },
        })?;
        return written_by_service();
    }
    let (mut device, guard, preview_report) = if apply {
        let (device, guard) = OctoGuard::open(Access::ReadWrite)?;
        (device, Some(guard), None)
    } else {
        let OctoRead { device, report } = open_octo(None, true)?;
        (device, None, report)
    };
    let current = device.read_settings()?;

    let (count, mut text) = describe_differences(&current, &wanted);
    if count == 0 {
        return print("The device already matches this file. Nothing written.\n");
    }
    let unknown = current.unexplained_differences(&wanted).len();
    let (own, line) = own_octo_dump(file, unknown, || match &guard {
        Some(guard) => Some(guard.report.clone()),
        None => preview_report,
    });
    text.push_str(&line);
    print(&text)?;
    let Some(mut guard) = guard else {
        return preview_restore(count, own, lifted.unknown_bytes);
    };
    warn_octo_if_aquaero_present()?;
    check_limits(&wanted, &current)?;
    refuse_foreign_bytes(own, unknown, lifted.unknown_bytes)?;
    if let Some(pumps) = &pumps {
        pumps.check_on(
            &device,
            guard.target.serial(),
            &current,
            &touched(&current, &wanted),
        )?;
    }
    check_alarms(&current, &wanted, lifted.alarms, || {
        Ok(guard.read(&mut device, STATUS_TIMEOUT)?)
    })?;
    check_direct_alarm(&mut device, &mut guard)?;
    keep_before_write(keep, "octo", device.path(), current.as_report(), false)?;
    guard.before_write(&mut device)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "OCTO settings from restore --apply, without a service"
    )]
    device.write_settings(&wanted)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the save after the write of restore --apply, after the unfinished-alarm check; none with --no-save"
    )]
    finish_write(&mut device, &mut guard, save)
}

fn check_limits(wanted: &Settings, current: &Settings) -> CommandResult {
    let refused = wanted.refused_changes(current);
    if refused.is_empty() {
        return Ok(());
    }
    Err(refused
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
        .into())
}

fn info() -> CommandResult {
    let (device, guard) = OctoGuard::open(Access::ReadOnly)?;
    let (_, info) = guard.bulk(&device)?;
    print(&format!(
        "Serial number:    {}\nHardware version: {}\nFirmware:         {}\nActive profile:   {}\n",
        info.serial_text(),
        info.hardware,
        info.firmware,
        info.active_profile
    ))
}

fn hex_lines(bytes: &[u8]) -> String {
    let mut text = String::new();
    for line in bytes.chunks(32) {
        text.push_str("    ");
        for byte in line {
            let _ = write!(text, "{byte:02x}");
        }
        text.push('\n');
    }
    text
}

pub(crate) fn serial_bytes(text: &str) -> Option<[u8; 4]> {
    let (first, second) = text.trim().split_once('-')?;
    let [a, b] = first.parse::<u16>().ok()?.to_be_bytes();
    let [c, d] = second.parse::<u16>().ok()?.to_be_bytes();
    Some([a, b, c, d])
}

pub(crate) fn without_serial(report: &mut [u8], octo: bool, serial: Option<[u8; 4]>) {
    if octo && report.first() == Some(&STATUS_REPORT_ID) {
        blank_serial(report);
    }
    let Some(serial) = serial else {
        return;
    };
    let mut at = 0;
    while at + serial.len() <= report.len() {
        if report[at..at + serial.len()] == serial {
            report[at..at + serial.len()].fill(0);
            at += serial.len();
        } else {
            at += 1;
        }
    }
}

pub(crate) const STATUS_FILE: &str = "input-01.bin";

fn own_dump(
    file: &Path,
    device_status: impl FnOnce() -> Option<Vec<u8>>,
    serial: impl Fn(&[u8]) -> Option<(u16, u16)>,
) -> bool {
    let Ok(saved) = fs::read(file.with_file_name(STATUS_FILE)) else {
        return false;
    };
    let Some(expected) = serial(&saved).filter(|pair| *pair != (0, 0)) else {
        return false;
    };
    device_status().is_some_and(|live| live.len() == saved.len() && serial(&live) == Some(expected))
}

fn dump_warning() -> String {
    // i18n: coldplatectl restore. input-01.bin is the status file saved by the dump command
    let line = tr(
        "Coldplate cannot match input-01.bin beside this file to the connected device. Check the report length and serial number.",
    );
    highflow::wrapped(&line)
}

fn preview_restore(count: usize, own: bool, allowed: bool) -> CommandResult {
    print(&format!(
        "Nothing written. Add --apply to write these {count} differences.\n"
    ))?;
    if !own && !allowed {
        // i18n: coldplatectl restore without --apply, after the line that the file may not be the device's own dump. --apply and --unknown-bytes stay as they are
        let line = tr("For these bytes, --apply needs --unknown-bytes too.");
        print(&format!("{line}\n"))?;
    }
    Ok(())
}

pub(crate) fn refuse_foreign_bytes(own: bool, unknown: usize, allowed: bool) -> CommandResult {
    if own || unknown == 0 || allowed {
        return Ok(());
    }
    // i18n: coldplatectl restore --apply of an OCTO, QUADRO, high flow NEXT or farbwerk 360; follows the line that the file may not be the device's own dump. --unknown-bytes stays as it is
    let refused = tr("Refused: nothing written. To write these bytes, add --unknown-bytes.");
    Err(refused.into())
}

pub(crate) fn unknown_bytes(
    offsets: &[usize],
    from: &[u8],
    to: &[u8],
    note: impl Fn(usize) -> Option<String>,
) -> String {
    if offsets.is_empty() {
        return String::new();
    }
    // i18n: coldplatectl restore and diff, before one line per byte such as "0x1a3: 40 -> 00"; {n} is a count of bytes
    let mut text = trn(
        "{n} byte outside the known settings differs:",
        "{n} bytes outside the known settings differ:",
        offsets.len(),
        &[],
    );
    text.push('\n');
    for &offset in offsets {
        let _ = write!(
            text,
            "{offset:#05x}: {:02x} -> {:02x}",
            from[offset], to[offset]
        );
        if let Some(note) = note(offset) {
            let _ = write!(text, " ({note})");
        }
        text.push('\n');
    }
    text
}

type Heard = Vec<(Vec<u8>, usize)>;

struct Legacy {
    product_id: u16,
    report_id: u8,
    len: usize,
    serial_at: usize,
}

const LEGACY: [Legacy; 3] = [
    Legacy {
        product_id: coldplate_proto::highflow_usb::USB_PRODUCT_ID,
        report_id: coldplate_proto::highflow_usb::STATUS_REPORT_ID,
        len: coldplate_proto::highflow_usb::STATUS_REPORT_LEN + 1,
        serial_at: coldplate_proto::highflow_usb::SERIAL_OFFSET,
    },
    Legacy {
        product_id: coldplate_proto::aquastream_xt::USB_PRODUCT_ID,
        report_id: coldplate_proto::aquastream_xt::STATUS_REPORT_ID,
        len: coldplate_proto::aquastream_xt::STATUS_REPORT_LEN + 1,
        serial_at: coldplate_proto::aquastream_xt::SERIAL_OFFSET,
    },
    Legacy {
        product_id: coldplate_proto::poweradjust3::USB_PRODUCT_ID,
        report_id: coldplate_proto::poweradjust3::STATUS_REPORT_ID,
        len: coldplate_proto::poweradjust3::STATUS_REPORT_LEN + 1,
        serial_at: coldplate_proto::poweradjust3::SERIAL_OFFSET,
    },
];

const LEGACY_SERIAL_AND_KEY: usize = 8;

const QUADRO: u16 = 0xf00d;

struct AddedToLinux {
    product_id: u16,
    release: (u32, u32),
    later: &'static str,
}

const fn added(product_id: u16, release: (u32, u32), later: &'static str) -> AddedToLinux {
    AddedToLinux {
        product_id,
        release,
        later,
    }
}

const ADDED_TO_LINUX: [AddedToLinux; 12] = [
    added(
        coldplate_proto::d5next::USB_PRODUCT_ID,
        (5, 15),
        "; its pwm files in 6.0",
    ),
    added(coldplate_proto::farbwerk360::USB_PRODUCT_ID, (5, 18), ""),
    added(coldplate_proto::farbwerk_usb::USB_PRODUCT_ID, (5, 19), ""),
    added(USB_PRODUCT_ID, (5, 19), "; its flow sensor in 6.10"),
    added(
        QUADRO,
        (6, 0),
        "; on 6.0 itself a write to its pwm files changes the fan's mode byte, fixed in 6.0.1",
    ),
    added(coldplate_proto::highflow::USB_PRODUCT_ID, (6, 1), ""),
    added(AQUAERO, (6, 3), "; its pwm files in 6.4"),
    added(coldplate_proto::aquastream::USB_PRODUCT_ID, (6, 3), ""),
    added(coldplate_proto::poweradjust3::USB_PRODUCT_ID, (6, 3), ""),
    added(coldplate_proto::aquastream_xt::USB_PRODUCT_ID, (6, 4), ""),
    added(coldplate_proto::leakshield::USB_PRODUCT_ID, (6, 5), ""),
    added(coldplate_proto::highflow_usb::USB_PRODUCT_ID, (6, 7), ""),
];

fn linux_release(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.').map(|part| {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    Some((parts.next()??, parts.next()??))
}

fn added_to_linux(product_id: u16, running: Option<(u32, u32)>) -> String {
    if product_id == coldplate_proto::ampinel::USB_PRODUCT_ID {
        return "Linux readings depend on the installed aquacomputer_d5next driver".to_string();
    }
    let Some(added) = ADDED_TO_LINUX
        .iter()
        .find(|added| added.product_id == product_id)
    else {
        return "not in the kernel's aquacomputer_d5next".to_string();
    };
    let (major, minor) = added.release;
    let older = match running {
        Some(running) if running < added.release => {
            "; this kernel is older, so the device needs the out-of-tree driver or a distribution that added it"
        }
        _ => "",
    };
    format!(
        "in Linux {major}.{minor} (aquacomputer_d5next){}{older}",
        added.later
    )
}

struct Asked {
    report_id: u8,
    answer: io::Result<Vec<u8>>,
}

struct Probed {
    descriptor: io::Result<Vec<u8>>,
    heard: io::Result<Heard>,
    asked: Option<Asked>,
    power: Option<String>,
}

fn status_serial_offset(product_id: u16) -> Option<usize> {
    use coldplate_proto::{aquaero, aquastream, d5next, farbwerk360, highflow, leakshield, quadro};

    match product_id {
        aquaero::USB_PRODUCT_ID => Some(0x07),
        coldplate_proto::ampinel::USB_PRODUCT_ID
        | coldplate_proto::farbwerk_usb::USB_PRODUCT_ID
        | aquastream::USB_PRODUCT_ID
        | USB_PRODUCT_ID
        | quadro::USB_PRODUCT_ID
        | d5next::USB_PRODUCT_ID
        | farbwerk360::USB_PRODUCT_ID
        | highflow::USB_PRODUCT_ID
        | leakshield::USB_PRODUCT_ID => Some(0x03),
        _ => None,
    }
}

pub(crate) fn serial_is_blanked(product_id: u16, serial: Option<[u8; 4]>) -> bool {
    serial.is_some() || status_serial_offset(product_id).is_some()
}

pub(crate) fn blank_status_serial(report: &mut [u8], product_id: u16, serial: Option<[u8; 4]>) {
    without_serial(report, false, serial);
    let legacy = LEGACY.iter().find(|legacy| legacy.product_id == product_id);
    if let (Some(_), Some([a, b, c, d])) = (legacy, serial) {
        without_serial(report, false, Some([b, a, d, c]));
    }
    let (at, width) = match legacy {
        Some(legacy) if report.first() == Some(&legacy.report_id) => {
            (legacy.serial_at, LEGACY_SERIAL_AND_KEY)
        }
        Some(_) => return,
        None => match status_serial_offset(product_id) {
            Some(at) if report.first() == Some(&STATUS_REPORT_ID) => (at, 4),
            _ => return,
        },
    };
    let end = report.len().min(at + width);
    if let Some(bytes) = report.get_mut(at..end) {
        bytes.fill(0);
    }
}

fn usb_power(usb_device: &str) -> Option<String> {
    if usb_device.is_empty() {
        return None;
    }
    let folder = Path::new("/sys/bus/usb/devices")
        .join(usb_device)
        .join("power");
    let read = |file: &str| {
        fs::read_to_string(folder.join(file)).map_or_else(
            |error| format!("cannot be read ({error})"),
            |text| text.trim().to_string(),
        )
    };
    Some(format!(
        "control {}, runtime status {}; read before probe opened anything",
        read("control"),
        read("runtime_status")
    ))
}

fn interface_kinds(descriptor: &[u8]) -> String {
    use coldplate_proto::hid_descriptor::applications;

    let (found, stopped) = applications(descriptor);
    let partial = stopped.map_or_else(String::new, |at| {
        format!("; the report descriptor was read only up to byte {at}")
    });
    if found.is_empty() {
        return match stopped {
            Some(_) => format!("Interface kinds: not known{partial}\n"),
            None => "Interface kinds: none found in the report descriptor\n".to_string(),
        };
    }
    let kinds: Vec<String> = found
        .iter()
        .map(|&(page, usage)| match (page, usage) {
            (0x01, 0x06) => "keyboard".to_string(),
            (0x01, 0x02) => "mouse".to_string(),
            (0x01, 0x80) => "system control".to_string(),
            (0x0c, 0x01) => "consumer control".to_string(),
            (0xff00.., _) => "vendor-defined".to_string(),
            (page, usage) => format!("usage page 0x{page:04x} usage 0x{usage:04x}"),
        })
        .collect();
    let keyboard = if found.contains(&(0x01, 0x06)) {
        "; can send keys"
    } else {
        ""
    };
    let power = if found.contains(&(0x01, 0x80)) {
        "; system control can send the power key"
    } else {
        ""
    };
    format!(
        "Interface kinds: {}{keyboard}{power}{partial}\n",
        kinds.join(", ")
    )
}

fn describe_descriptor(report: &mut String, descriptor: io::Result<Vec<u8>>) {
    match descriptor {
        Ok(descriptor) => {
            let _ = writeln!(report, "Report descriptor, {} bytes:", descriptor.len());
            report.push_str(&hex_lines(&descriptor));
            described_lengths(report, &descriptor);
            report.push_str(&interface_kinds(&descriptor));
        }
        Err(error) => {
            let _ = writeln!(report, "Report descriptor: cannot be read ({error})");
        }
    }
}

fn describe_device(
    report: &mut String,
    node: &Found,
    probed: Probed,
    seconds: u64,
    with_serial: bool,
    linux: Option<(u32, u32)>,
) {
    use coldplate_proto::{aquaero::USB_INTERFACE, devices};

    const UNUSED: &str = "carries the reports\n";
    if node.product_id == AQUAERO
        && node.node.is_none()
        && let Some(number) = coldplate_device::aquaero::interface_number(&node.usb_interface)
        && number != USB_INTERFACE
    {
        if !report.ends_with(UNUSED) {
            report.push('\n');
        }
        let _ = write!(
            report,
            "{} USB interface {number} ({}): Coldplate does not use it; interface \
             {USB_INTERFACE} {UNUSED}",
            devices::display_name(node.product_id, &node.name),
            node.usb_interface,
        );
        return;
    }
    let Probed {
        descriptor,
        heard,
        asked,
        power,
    } = probed;

    let known = devices::lookup(node.product_id)
        .copied()
        .or_else(|| devices::legacy(node.product_id, &node.name));
    let bytes = serial_bytes(&node.serial);
    let mut serial = match (node.serial.is_empty(), with_serial) {
        (true, _) => "not given".to_string(),
        (false, true) => node.serial.clone(),
        (false, false) => "#####-#####".to_string(),
    };
    if !with_serial && !serial_is_blanked(node.product_id, bytes) {
        serial.push_str(" (if the reports below hold it, it is still in them)");
    }
    let _ = write!(
        report,
        "\n== {} ==\nUSB ID:        {:04x}:{:04x}\nCarried name:  {}\nSerial number: {serial}\n\
         Known as:      {}\nUSB interface: {}\nUSB power:     {}\nKernel driver: {}\n\
         Driver added:  {}\nNode:          {}\n",
        devices::display_name(node.product_id, &node.name),
        devices::USB_VENDOR_ID,
        node.product_id,
        node.name,
        known.map_or_else(
            || "not in Coldplate's list".to_string(),
            |known| format!(
                "{} ({}), {}",
                known.name,
                known.kind,
                match known.support {
                    devices::Support::Full => "supported",
                    devices::Support::Recognised
                        if node.product_id == coldplate_proto::ampinel::USB_PRODUCT_ID =>
                        "USB readings only",
                    devices::Support::Recognised if devices::lookup(node.product_id).is_none() =>
                        "recognised by name only",
                    devices::Support::Recognised => "recognised, not supported yet",
                }
            )
        ),
        if node.usb_interface.is_empty() {
            "not known"
        } else {
            &node.usb_interface
        },
        power.as_deref().unwrap_or("not known"),
        if node.driver.is_empty() {
            "none"
        } else {
            &node.driver
        },
        added_to_linux(node.product_id, linux),
        node.node.as_ref().map_or_else(
            || "none (Linux made no hidraw node for this interface)".to_string(),
            |node| node.display().to_string()
        ),
    );
    for (chip, readings) in hwmon_lines(&node.hid) {
        let _ = writeln!(report, "Kernel sensors: {chip}");
        for reading in readings {
            let _ = writeln!(report, "    {reading}");
        }
    }
    describe_descriptor(report, descriptor);
    if node.node.is_none() {
        return;
    }
    if let Some(Asked { report_id, answer }) = asked {
        match answer {
            Ok(mut answer) => {
                if !with_serial {
                    blank_status_serial(&mut answer, node.product_id, bytes);
                }
                let _ = writeln!(
                    report,
                    "Feature report 0x{report_id:02x}, asked for once, {} bytes:",
                    answer.len()
                );
                report.push_str(&hex_lines(&answer));
            }
            Err(error) => {
                let _ = writeln!(
                    report,
                    "Feature report 0x{report_id:02x}: cannot be read ({error})"
                );
            }
        }
    }
    match heard {
        Ok(kinds) if kinds.is_empty() => {
            let _ = writeln!(report, "Input reports in {seconds} s: none");
        }
        Ok(kinds) => {
            for (mut first, count) in kinds {
                if !with_serial {
                    blank_status_serial(&mut first, node.product_id, bytes);
                }
                let _ = writeln!(
                    report,
                    "Input report 0x{:02x}, {} bytes, {count} in {seconds} s; the first:",
                    first.first().copied().unwrap_or(0),
                    first.len()
                );
                report.push_str(&hex_lines(&first));
            }
        }
        Err(error) => {
            let hint = if error.kind() == io::ErrorKind::PermissionDenied {
                " Is the udev rule installed?"
            } else if (node.node.as_deref())
                .is_some_and(|path| hidraw::hidden_from_dev(path, &error))
            {
                " The kernel has the node, but this environment's /dev does not show it: \
                 run coldplatectl probe from a normal terminal."
            } else {
                ""
            };
            let _ = writeln!(
                report,
                "Input reports: the node cannot be opened ({error}).{hint}"
            );
        }
    }
}

fn described_lengths(report: &mut String, descriptor: &[u8]) {
    use coldplate_proto::hid_descriptor::{ReportKind, report_len};

    for (kind, word) in [
        (ReportKind::Input, "Input"),
        (ReportKind::Output, "Output"),
        (ReportKind::Feature, "Feature"),
    ] {
        for id in 0..=u8::MAX {
            if let Some(len) = report_len(descriptor, kind, id) {
                let _ = writeln!(report, "{word} report 0x{id:02x}: {len} bytes as described");
            }
        }
    }
}

fn usb_devices(report: &mut String, found: &io::Result<Vec<coldplate_device::usbfs::UsbSeen>>) {
    use coldplate_proto::devices;

    report.push_str("\n== USB devices of the vendor ==\n");
    let found = match found {
        Ok(found) => found,
        Err(error) => {
            let _ = writeln!(report, "/sys/bus/usb/devices cannot be read ({error})");
            return;
        }
    };
    if found.is_empty() {
        report.push_str("none\n");
    }
    for device in found {
        let classes: Vec<String> = device
            .interface_classes
            .iter()
            .map(|class| format!("{class:02x}"))
            .collect();
        let _ = writeln!(
            report,
            "USB ID {:04x}:{:04x} at port {}: product \"{}\", bcdDevice {}, {} interfaces, classes {}",
            devices::USB_VENDOR_ID,
            device.product_id,
            device.port,
            device.product,
            device
                .bcd_device
                .map_or_else(|| "not known".to_string(), |bcd| format!("{bcd:04x}")),
            device
                .interface_count
                .map_or_else(|| "?".to_string(), |count| count.to_string()),
            if classes.is_empty() {
                "none".to_string()
            } else {
                classes.join(" ")
            },
        );
        if let Some(model) = devices::legacy(device.product_id, &device.product) {
            let _ = writeln!(
                report,
                "  Device family: {} ({}), {}",
                model.name,
                model.kind,
                if devices::lookup(device.product_id).is_some() {
                    "identification only"
                } else {
                    "recognised by name only"
                }
            );
        }
        let usb_id = format!("{:04x}:{:04x}", devices::USB_VENDOR_ID, device.product_id);
        match device.has_hid() {
            Some(true) => {}
            Some(false) => {
                let _ = writeln!(report, "  {usb_id} shows no HID interface");
            }
            None => {
                let _ = writeln!(report, "  the interfaces of {usb_id} cannot be read");
            }
        }
    }
}

fn explain_unreachable(report: &mut String, found: &[Found]) {
    use coldplate_proto::devices;

    let mut seen: Vec<&str> = Vec::new();
    for device in found {
        let usb = device.usb_device();
        if seen.contains(&usb) {
            continue;
        }
        seen.push(usb);
        let functions: Vec<&Found> = found
            .iter()
            .filter(|other| other.usb_device() == usb && other.product_id == device.product_id)
            .collect();
        if functions.iter().any(|function| function.node.is_some()) {
            continue;
        }
        let _ = write!(
            report,
            "\n== Why {} at USB port {usb} has no node ==\n",
            devices::display_name(device.product_id, &device.name),
        );
        if device.product_id == AQUAERO
            && functions.iter().all(|function| function.driver.is_empty())
        {
            report.push_str(
                "The aquaero shows Linux three HID interfaces. The kernel's aquacomputer_d5next \
                 driver takes the one that carries the sensors and leaves the other two alone, \
                 so that one gets a hidraw node. Here the driver took none of them: since Linux \
                 7.3.5, 6.18.64, 6.12.118 and 6.6.163 it turns down the sensor interface of \
                 some aquaero units as well. The fix, commit 0fa2474dd3d0, is in Linux 7.4 \
                 from rc5 on; a stable release has it once its changelog names that commit. \
                 Until your kernel has it, three ways bring the node back. Each is set up \
                 on the host, not in the Flatpak.\n\
                 - An earlier kernel.\n\
                 - The driver from https://github.com/aleksamagicka/aquacomputer_d5next-hwmon, \
                 which brings back the aquaero's sensors too. Under Secure Boot, Linux loads \
                 it only once its signing key is enrolled; until then loading it fails with \
                 \"Key was rejected by service\".\n\
                 - No aquacomputer_d5next driver: sudo modprobe -r aquacomputer_d5next. To \
                 keep it out after a replug or a restart, put the line \"blacklist \
                 aquacomputer_d5next\" in a file in /etc/modprobe.d. Linux's generic HID \
                 driver then takes all three interfaces, and Coldplate finds the sensor \
                 interface by its USB interface number. This follows from the kernel's source \
                 and has not been tried on an aquaero. While the driver is out, no Aqua \
                 Computer device has pwm files, and their readings are gone from sensors and \
                 from this computer's sensors in Coldplate, and so from the pages, logs and \
                 automation that use them. Do not use this where a fan program drives the pwm \
                 files. Removing the line and sudo modprobe aquacomputer_d5next bring the \
                 driver back.\n",
            );
        } else {
            report.push_str(
                "No HID driver took this device, so Linux made no hidraw node for it and nothing \
                 can listen to it. The kernel log (journalctl -k) may say why.\n",
            );
        }
    }
}

fn probe(seconds: u64, with_serial: bool) -> CommandResult {
    use coldplate_device::hidraw::Hidraw;
    use coldplate_proto::devices;

    let nodes = hidraw::nodes(devices::USB_VENDOR_ID)?;
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map_or_else(|_| "not known".to_string(), |text| text.trim().to_string());
    let linux = linux_release(&kernel);
    let mut report = format!(
        "Coldplate {} device report\nLinux {kernel}\nNothing was written to any device.\n{}\n",
        env!("CARGO_PKG_VERSION"),
        if with_serial {
            "The reports below include serial numbers. Keep this output private."
        } else {
            "Keep these diagnostics private. Serial numbers are masked where recognised, but \
             raw reports may still contain identifiers. For a public report, use the collector \
             at https://github.com/sknowledge1/Coldplate/issues/68"
        }
    );
    report.push_str(&kernel_driver());
    let usb = coldplate_device::usbfs::usb_devices(devices::USB_VENDOR_ID);
    if nodes.is_empty() {
        report.push_str(match &usb {
            Ok(usb) if !usb.is_empty() => {
                "\nA device from Aqua Computer is plugged in, but Linux shows no HID device for \
                 it. The USB devices of the vendor are listed below.\n"
            }
            _ => "\nNo Aqua Computer device was found.\n",
        });
    }
    let power: Vec<Option<String>> = nodes
        .iter()
        .map(|node| usb_power(node.usb_device()))
        .collect();
    for (node, power) in nodes.iter().zip(power) {
        if node.product_id == coldplate_proto::ampinel::USB_PRODUCT_ID
            && !coldplate_device::ampinel::Ampinel::status_interface(node)
        {
            let _ = writeln!(
                report,
                "AMPINEL USB interface {} skipped (no matching sensor report).",
                node.usb_interface
            );
            describe_descriptor(&mut report, hidraw::report_descriptor(node));
            continue;
        }
        let Some(path) = &node.node else {
            let probed = Probed {
                descriptor: hidraw::report_descriptor(node),
                heard: Ok(Vec::new()),
                asked: None,
                power,
            };
            describe_device(&mut report, node, probed, seconds, with_serial, linux);
            continue;
        };
        let heard = Hidraw::open_read_only(path).and_then(|device| {
            let until = Instant::now() + Duration::from_secs(seconds);
            let mut kinds: Heard = Vec::new();
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                let Some(input) = device.read_input_report(left)? else {
                    break;
                };
                match kinds
                    .iter_mut()
                    .find(|(first, _)| first.first() == input.first() && first.len() == input.len())
                {
                    Some((_, count)) => *count += 1,
                    None => kinds.push((input, 1)),
                }
            }
            Ok(kinds)
        });
        let asked = LEGACY
            .iter()
            .find(|legacy| legacy.product_id == node.product_id)
            .map(|legacy| Asked {
                report_id: legacy.report_id,
                answer: Hidraw::open_read_only(path)
                    .and_then(|device| device.get_feature_report(legacy.report_id, legacy.len)),
            });
        let probed = Probed {
            descriptor: hidraw::report_descriptor(node),
            heard,
            asked,
            power,
        };
        describe_device(&mut report, node, probed, seconds, with_serial, linux);
    }
    usb_devices(&mut report, &usb);
    explain_unreachable(&mut report, &nodes);
    warn_aquabus(&mut report, &nodes);
    report.push_str(&other_programs(&nodes));
    print(&report)
}

fn kernel_driver() -> String {
    let module = Path::new("/sys/module/aquacomputer_d5next");
    if !module.exists() {
        if Path::new("/sys/bus/hid/drivers/aquacomputer_d5next").exists() {
            return "Kernel driver aquacomputer_d5next: loaded; whether in-tree or out-of-tree \
                    cannot be seen without /sys/module, which the Flatpak hides\n"
                .to_string();
        }
        return "Kernel driver aquacomputer_d5next: not loaded\n".to_string();
    }
    let taint = fs::read_to_string(module.join("taint")).unwrap_or_default();
    let version = fs::read_to_string(module.join("version"))
        .map(|version| format!(", version {}", version.trim()))
        .unwrap_or_default();
    format!(
        "Kernel driver aquacomputer_d5next: loaded, {}{version}\n",
        if taint.contains('O') {
            "out-of-tree"
        } else {
            "in-tree"
        }
    )
}

const READING_KINDS: [&str; 5] = ["temp", "fan", "power", "in", "curr"];

fn hwmon_readings(chip: &Path, files: &[String]) -> Vec<String> {
    let mut found: Vec<(usize, u32, &str)> = files
        .iter()
        .filter_map(|file| {
            let name = file.strip_suffix("_input")?;
            READING_KINDS.iter().enumerate().find_map(|(order, kind)| {
                let number = name.strip_prefix(kind)?;
                if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                Some((order, number.parse().ok()?, name))
            })
        })
        .collect();
    found.sort_unstable();
    found
        .into_iter()
        .map(|(_, _, name)| {
            let label = fs::read_to_string(chip.join(format!("{name}_label")))
                .map_or_else(|_| String::new(), |label| format!(" \"{}\"", label.trim()));
            let value = fs::read_to_string(chip.join(format!("{name}_input"))).map_or_else(
                |error| format!("cannot be read ({error})"),
                |value| value.trim().to_string(),
            );
            format!("{name}{label} = {value}")
        })
        .collect()
}

fn kernel_pwm_note(chip: &str) -> &'static str {
    match chip {
        "aquaero" => " (pwmN is preset N, not output N)",
        "octo" | "quadro" => {
            " (pwmN sets output N's power preset, which acts only in power-preset mode; each \
             write saves the whole settings)"
        }
        "d5next" => {
            " (pwmN sets output N's power preset, which acts only in power-preset mode; each \
             write saves the whole settings; pwm1 is the pump, pwm2 the fan)"
        }
        _ => "",
    }
}

fn hwmon_lines(hid: &Path) -> Vec<(String, Vec<String>)> {
    let Ok(hid) = fs::canonicalize(hid) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let chip = entry.path();
        if fs::canonicalize(chip.join("device")).ok().as_ref() != Some(&hid) {
            continue;
        }
        let name = fs::read_to_string(chip.join("name")).unwrap_or_default();
        let files: Vec<String> = fs::read_dir(&chip)
            .map(|files| {
                files
                    .filter_map(Result::ok)
                    .map(|file| file.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        let is_pwm = |file: &&String| {
            file.strip_prefix("pwm")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        };
        let pwm = files.iter().filter(is_pwm).count();
        let has = |suffix: &str| {
            files
                .iter()
                .any(|file| file.starts_with("pwm") && file.ends_with(suffix))
        };
        let name = name.trim();
        let mut line = format!(
            "{}, name \"{name}\", {pwm} pwm files{}, pwmN_enable {}",
            entry.file_name().to_string_lossy(),
            kernel_pwm_note(name),
            match (has("_enable"), name) {
                (false, _) => "absent",
                (true, "octo" | "quadro" | "d5next") => {
                    "present (the out-of-tree driver; it sets output N's mode)"
                }
                (true, "aquaero") => {
                    "present (the out-of-tree driver; it picks output N's controller)"
                }
                (true, _) => "present (the out-of-tree driver)",
            }
        );
        if name == "aquaero" && has("_mode") {
            line.push_str(
                ", pwmN_mode present (it sets output N's DC or PWM; it reads DC with speed \
                 regulation, mode byte 0x01, as 1, which hwmon calls PWM; any write clears speed \
                 regulation)",
            );
        }
        lines.push((line, hwmon_readings(&chip, &files)));
    }
    lines.sort();
    lines
}

fn warn_aquabus(report: &mut String, found: &[Found]) {
    let present = |id: u16| found.iter().any(|device| device.product_id == id);
    if present(QUADRO) && (present(AQUAERO) || present(AQUAERO_4)) {
        report.push_str(
            "\n== A QUADRO and an aquaero ==\nIf the QUADRO is connected to the aquaero by \
             aquabus, the aquaero controls it. The QUADRO then keeps settings written over USB \
             but does not act on them (issue 113 of the out-of-tree kernel driver).\n",
        );
    }
    let d5_next = coldplate_proto::d5next::USB_PRODUCT_ID;
    for (product, article, name) in [(USB_PRODUCT_ID, "An", "OCTO"), (d5_next, "A", "D5 NEXT")] {
        if present(product) && present(AQUAERO) {
            let _ = write!(
                report,
                "\n== {article} {name} and an aquaero ==\nIf the {name} is connected to the aquaero by \
                 aquabus, the aquaero controls its outputs. Settings written over USB then have \
                 no effect on them (the maker's product page).\n",
            );
        }
    }
}

fn connected(products: &[u16]) -> bool {
    coldplate_device::hidraw::nodes(coldplate_proto::devices::USB_VENDOR_ID).is_ok_and(|found| {
        found
            .iter()
            .any(|device| products.contains(&device.product_id))
    })
}

pub(crate) fn aquaero_present() -> bool {
    connected(&[AQUAERO])
}

pub(crate) fn aquaero_for_quadro_present() -> bool {
    connected(&[AQUAERO, AQUAERO_4])
}

fn warn_octo_if_aquaero_present() -> CommandResult {
    if !aquaero_present() {
        return Ok(());
    }
    // i18n: coldplatectl set, restore and override of the OCTO, before writing; aquabus is the name of a connection between devices
    let text = tr(
        "Warning: an aquaero is connected too. If the OCTO is connected to it by aquabus, the \
         aquaero controls the OCTO's outputs, and what is written here has no effect on them.",
    );
    print(&format!("{text}\n"))
}

struct Seen {
    running: Vec<(String, String)>,
    holding: Vec<(String, String, PathBuf)>,
    unreadable: usize,
}

fn in_flatpak() -> bool {
    env::var_os("FLATPAK_ID").is_some()
}

fn look_around(watched: &[PathBuf]) -> Option<Seen> {
    let own = std::process::id().to_string();
    let mut seen = Seen {
        running: Vec::new(),
        holding: Vec::new(),
        unreadable: 0,
    };
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.filter_map(Result::ok) {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == own {
            continue;
        }
        let process = entry.path();
        let Ok(comm) = fs::read_to_string(process.join("comm")) else {
            continue;
        };
        let comm = comm.trim().to_string();
        let arguments = fs::read(process.join("cmdline")).unwrap_or_default();
        let program = arguments
            .split(|&b| b == 0)
            .take(2)
            .filter_map(|argument| Path::new(std::str::from_utf8(argument).ok()?).file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .chain([comm.clone()])
            .find(|name| FAN_PROGRAMS.contains(&name.as_str()));
        if let Some(program) = program {
            seen.running.push((program, pid.clone()));
        }
        let Ok(fds) = fs::read_dir(process.join("fd")) else {
            seen.unreadable += 1;
            continue;
        };
        for fd in fds.filter_map(Result::ok) {
            if let Ok(target) = fs::read_link(fd.path())
                && watched.contains(&target)
            {
                seen.holding.push((comm.clone(), pid.clone(), target));
            }
        }
    }
    seen.running.sort();
    seen.holding.sort();
    seen.holding.dedup();
    Some(seen)
}

fn watched_nodes(hidraw: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut watched: Vec<PathBuf> = hidraw.into_iter().collect();
    let usb: Vec<PathBuf> = watched
        .iter()
        .filter_map(|node| coldplate_device::usbfs::node_of_hidraw(node).ok())
        .collect();
    watched.extend(usb);
    watched
}

fn aquaero_chip() -> bool {
    fs::read_dir("/sys/class/hwmon").is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            fs::read_to_string(entry.path().join("name")).is_ok_and(|name| name.trim() == "aquaero")
        })
    })
}

fn other_programs(found: &[Found]) -> String {
    let watched = watched_nodes(found.iter().filter_map(|f| f.node.clone()));
    let Some(seen) = look_around(&watched) else {
        return "\n== Other programs ==\n/proc cannot be read\n".to_string();
    };
    let sandboxed = in_flatpak();
    let mut text = String::from("\n== Other programs ==\n");
    if sandboxed {
        text.push_str("Run from inside the Flatpak: programs outside it cannot be seen.\n");
    }
    let running: Vec<String> = seen
        .running
        .iter()
        .map(|(program, pid)| format!("{program} (pid {pid})"))
        .collect();
    let _ = writeln!(
        text,
        "Fan control programs running: {}",
        match (running.is_empty(), sandboxed) {
            (false, _) => running.join(", "),
            (true, false) => "none".to_string(),
            (true, true) => "none seen".to_string(),
        }
    );
    if !running.is_empty() && aquaero_chip() {
        text.push_str(
            "A fan program writing the aquaero's pwm files changes controller presets, and one \
             preset can drive several outputs. From the driver's source, a fan program driving \
             pwmN also points output N at preset N, with minimum power 0 %.\n",
        );
    }
    if seen.holding.is_empty() {
        text.push_str(if sandboxed {
            "No other program seen holding an Aqua Computer device node.\n"
        } else {
            "No other program holds an Aqua Computer device node.\n"
        });
    }
    for (comm, pid, target) in &seen.holding {
        let _ = writeln!(text, "{comm} (pid {pid}) holds {}", target.display());
    }
    if seen.unreadable > 0 {
        let _ = writeln!(
            text,
            "The open files of {} processes of other users cannot be read without root.",
            seen.unreadable
        );
    }
    text
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DriverPwm {
    Apart,
    Outputs,
    Presets,
}

pub(crate) fn before_write_notice(node: &Path, driver: DriverPwm) -> CommandResult {
    let mut text = String::new();
    let mut driver_writers = false;
    if let Some(seen) = look_around(&watched_nodes([node.to_path_buf()])) {
        if !seen.running.is_empty() {
            let running: Vec<String> = seen
                .running
                .iter()
                .map(|(program, pid)| format!("{program} (pid {pid})"))
                .collect();
            // i18n: coldplatectl, before it writes to a device; {0} is a list of programs such as "fan2go (pid 812)"
            let line = trf("Fan programs running: {0}.", &[&running.join(", ")]);
            writeln!(text, "{line}")?;
        }
        let mut holders: Vec<(&String, &String)> = seen
            .holding
            .iter()
            .map(|(comm, pid, _)| (comm, pid))
            .collect();
        holders.dedup();
        for (comm, pid) in holders {
            // i18n: coldplatectl, before it writes to a device; {0} is a program's name, {1} its process number
            let line = trf("{0} (pid {1}) holds this device.", &[comm, pid]);
            writeln!(text, "{line}")?;
        }
        if driver != DriverPwm::Apart && !seen.running.is_empty() {
            // i18n: coldplatectl, after the line naming the fan programs running
            let line = tr(
                "Through the kernel driver they can set this device too. Let one program own it.",
            );
            writeln!(text, "{line}")?;
            driver_writers = true;
        }
    }
    if in_flatpak() {
        // i18n: coldplatectl run from the Flatpak, before it writes to a device
        let line = tr("From inside the Flatpak, fan programs outside it cannot be seen.");
        writeln!(text, "{line}")?;
        driver_writers = true;
    }
    if driver == DriverPwm::Presets && driver_writers {
        // i18n: coldplatectl, before it writes to an aquaero; pwm is the name of the kernel driver's files
        let line = tr(
            "On an aquaero, the driver's source shows that a write to its pwm files changes a controller preset, which may drive several outputs.",
        );
        writeln!(text, "{line}")?;
    }
    print(&text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    Copy,
    Nothing,
}

impl Keep {
    pub(crate) fn unless(no_keep: bool) -> Self {
        if no_keep { Self::Nothing } else { Self::Copy }
    }
}

const KEPT_OF_EACH: usize = 20;

fn serial_key(serial: &str) -> String {
    format!("{:08x}", coldplate_ipc::short_hash(serial.trim()))
}

fn device_key(node: &Path) -> String {
    coldplate_device::hidraw::nodes(coldplate_proto::devices::USB_VENDOR_ID)
        .ok()
        .and_then(|found| {
            found
                .into_iter()
                .find(|device| device.node.as_deref() == Some(node))
        })
        .map(|device| device.serial)
        .filter(|serial| !serial.trim().is_empty())
        .map_or_else(|| "unknown".to_string(), |serial| serial_key(&serial))
}

fn keep_before(device: &str, key: &str, report_id: u8, report: &[u8]) -> io::Result<PathBuf> {
    let folders = Folders::current().ok_or_else(|| {
        // i18n: reason coldplatectl gives when it cannot keep a copy; HOME stays as it is
        io::Error::new(io::ErrorKind::NotFound, tr("HOME is not set"))
    })?;
    let folder = folders.before_write.join(format!("{device}-{key}"));
    fs::create_dir_all(&folder)?;
    let kind = format!("-feature-{report_id:02x}.bin");
    let time = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S%.3fZ");
    let file = folder.join(format!("{time}{kind}"));
    if let Err(error) = fs::write(&file, report) {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    let mut older: Vec<PathBuf> = fs::read_dir(&folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            *path != file
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&kind))
        })
        .collect();
    older.sort();
    let surplus = older.len().saturating_sub(KEPT_OF_EACH - 1);
    for old in &older[..surplus] {
        let _ = fs::remove_file(old);
    }
    Ok(file)
}

pub(crate) fn aquabus_address_warning(from: &dyn fmt::Display, to: &dyn fmt::Display) -> String {
    // i18n: coldplatectl, before a write that changes the address; aquabus is the name of a connection between devices; {0} and {1} are addresses
    let line = trf(
        "Warning: the aquabus address changes from {0} to {1}.",
        &[from, to],
    );
    format!("{line}\n")
}

fn without_home(path: &Path) -> String {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}

pub(crate) fn keep_before_write(
    keep: Keep,
    device: &str,
    node: &Path,
    report: &[u8],
    names: bool,
) -> CommandResult {
    if keep == Keep::Nothing {
        return Ok(());
    }
    keep_copy(device, &device_key(node), report, names)
}

fn keep_copy(device: &str, key: &str, report: &[u8], names: bool) -> CommandResult {
    let report_id = report.first().copied().unwrap_or_default();
    let kept = keep_before(device, key, report_id, report).map_err(|error| {
        // i18n: error printed by coldplatectl before a write; {0} is the reason. --no-keep stays as it is
        trf(
            "cannot keep a copy of what the device holds now: {0}. Nothing written. Commands that offer --no-keep can skip the copy.",
            &[&error],
        )
    })?;
    let kept = without_home(&kept);
    let line = if names {
        // i18n: coldplatectl, before it writes names to a device; {0} is a file
        trf("The names as they were are kept in {0}.", &[&kept])
    } else {
        // i18n: coldplatectl, before it writes settings to a device; {0} is a file
        trf("The settings as they were are kept in {0}.", &[&kept])
    };
    print(&format!("{line}\n"))
}

fn parse_feed_value(text: &str) -> Option<SoftwareSensorValue> {
    let (number, percent) = match text.strip_suffix('%') {
        Some(number) => (number, true),
        None => (text, false),
    };
    let hundredths = (number.trim().parse::<f64>().ok()? * 100.0).round();
    if !(-32_768.0..32_767.0).contains(&hundredths) {
        return None;
    }
    let hundredths = hundredths as i16;
    Some(if percent {
        SoftwareSensorValue::Percent(hundredths)
    } else {
        SoftwareSensorValue::Temperature(Temperature(hundredths))
    })
}

fn feed(entries: &[String], seconds: u32, watch_after: u32) -> CommandResult {
    let mut values = [None; SoftwareSensor::COUNT];
    for entry in entries {
        let (key, value) = entry
            .split_once('=')
            .ok_or_else(|| format!("{entry:?} is not of the form SOFTn=VALUE"))?;
        let sensor = key
            .strip_prefix("soft")
            .and_then(|number| number.parse().ok())
            .and_then(SoftwareSensor::from_number)
            .ok_or_else(|| format!("{key:?} is not one of soft1 to soft16"))?;
        values[sensor.index()] = Some(
            parse_feed_value(value)
                .ok_or_else(|| format!("{value:?} is not a temperature or a percentage"))?,
        );
    }

    let (mut device, mut guard) = OctoGuard::open(Access::ReadOnly)?;
    let (bulk, _) = guard.bulk(&device)?;
    for second in 1..=seconds + watch_after {
        let sending = second <= seconds;
        if sending {
            guard.before_write(&mut device)?;
            #[expect(
                clippy::disallowed_methods,
                reason = "OCTO software sensor values from feed, sent each second"
            )]
            bulk.send_software_sensors(&values)?;
        }
        let status = guard.read(&mut device, STATUS_TIMEOUT)?;
        let seen: Vec<String> = status
            .software_sensors
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                value.map(|v| format!("soft{}={:.2}", index + 1, v.celsius()))
            })
            .collect();
        print(&format!(
            "{second:3} s  {}  device reports: {}\n",
            if sending { "sent   " } else { "silent " },
            if seen.is_empty() {
                "no software sensor values".to_string()
            } else {
                seen.join(" ")
            }
        ))?;
    }
    Ok(())
}

fn dump(dir: &Path) -> CommandResult {
    let OctoRead { device, report } = open_octo(service_octo()?.as_deref(), true)?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = report.ok_or(OctoError::NoStatus)?;
    save_file(dir, "input-01.bin", &status, &mut summary)?;
    let mut unread = Vec::new();
    let settings = feature_bytes(&device, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, |bytes| {
        Settings::from_report(bytes)
            .err()
            .map(|error| error.to_string())
    });
    save_feature(dir, SETTINGS_REPORT_ID, settings, &mut summary, &mut unread)?;
    let names = feature_bytes(&device, NAMES_REPORT_ID, NAMES_REPORT_LEN, |bytes| {
        Names::from_report(bytes)
            .err()
            .map(|error| error.to_string())
    });
    save_feature(dir, NAMES_REPORT_ID, names, &mut summary, &mut unread)?;
    print(&summary)?;
    if unread.is_empty() {
        Ok(())
    } else {
        Err(unread.join("; ").into())
    }
}

fn save_feature(
    dir: &Path,
    report_id: u8,
    read: io::Result<(Vec<u8>, Option<String>)>,
    summary: &mut String,
    unread: &mut Vec<String>,
) -> CommandResult {
    match read {
        Ok((report, error)) => {
            save_file(
                dir,
                &format!("feature-{report_id:02x}.bin"),
                &report,
                summary,
            )?;
            understood(error, summary)
        }
        Err(error) => {
            unread.push(format!(
                "cannot read feature report 0x{report_id:02x}: {error}"
            ));
            Ok(())
        }
    }
}

fn feature_bytes(
    device: &Octo,
    report_id: u8,
    known: usize,
    check: impl Fn(&[u8]) -> Option<String>,
) -> io::Result<(Vec<u8>, Option<String>)> {
    let described = || {
        device
            .described_feature_len(report_id)
            .filter(|&len| len != known)
    };
    let read = |len| {
        device.read_feature_report(report_id, len).map(|report| {
            let error = check(&report);
            (report, error)
        })
    };
    let first = match read(known) {
        Ok(first) => first,
        Err(error) => return described().and_then(|len| read(len).ok()).ok_or(error),
    };
    if first.1.is_none() {
        return Ok(first);
    }
    match described() {
        Some(len) => Ok(read(len).unwrap_or(first)),
        None => Ok(first),
    }
}

fn understood(error: Option<String>, summary: &mut String) -> CommandResult {
    let line = match error {
        // i18n: coldplatectl dump, after the line naming a saved report file
        None => tr("Coldplate understands these bytes."),
        // i18n: coldplatectl dump, after the line naming a saved report file; {0} is the reason, which starts with a small letter
        Some(error) => trf(
            "Coldplate does not understand these bytes: {0}. They are saved as the device sent them.",
            &[&error],
        ),
    };
    writeln!(summary, "    {line}")?;
    Ok(())
}

fn save_file(dir: &Path, name: &str, report: &[u8], summary: &mut String) -> CommandResult {
    let path = dir.join(name);
    fs::write(&path, report)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    writeln!(summary, "{} ({} bytes)", path.display(), report.len())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use coldplate_ipc::{DeviceInfo, MOST_REQUEST_LINE};
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::FanMode;
    use coldplate_proto::{highflow, quadro};

    use super::*;

    const DUMP_SERIAL: std::ops::Range<usize> = 0x03..0x07;

    #[test]
    fn unknown_bytes_from_a_file_that_is_not_the_devices_own_dump_need_a_flag() {
        let folder = env::temp_dir().join(format!("coldplate-dump-check-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("feature-03.bin");
        let path = folder.join(STATUS_FILE);
        let check = |size, serial: fn(&[u8]) -> Option<(u16, u16)>| {
            let mut device = vec![0; size];
            device[0] = 1;
            device[DUMP_SERIAL].copy_from_slice(&[1, 2, 3, 4]);
            let own = || own_dump(&file, || Some(device.clone()), serial);
            assert!(!own());
            fs::write(&path, &device).unwrap();
            assert!(own());
            fs::write(&path, &device[..7]).unwrap();
            assert!(!own());
            let mut other = device.clone();
            other[DUMP_SERIAL.end - 1] = 5;
            fs::write(&path, other).unwrap();
            assert!(!own());
            fs::remove_file(&path).unwrap();
        };
        check(quadro::STATUS_REPORT_MIN_LEN, |report| {
            quadro::Status::parse(report).ok().map(|s| s.serial)
        });
        check(highflow::STATUS_REPORT_MIN_LEN, |report| {
            highflow::Status::parse(report).ok().map(|s| s.serial)
        });
        fs::remove_dir_all(&folder).unwrap();

        assert!(refuse_foreign_bytes(false, 1, false).is_err());
        assert!(refuse_foreign_bytes(false, 1, true).is_ok());
    }

    #[test]
    fn an_octo_file_with_unknown_bytes_is_its_own_dump_only_beside_its_status() {
        let folder = env::temp_dir().join(format!("coldplate-own-dump-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("feature-03.bin");
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[DUMP_SERIAL].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        let mut other = status.clone();
        other[DUMP_SERIAL.end - 1] = 0x05;

        assert!(own_octo_dump(&file, 0, || None).0);
        assert!(!own_octo_dump(&file, 1, || Some(status.clone())).0);
        fs::write(folder.join(STATUS_FILE), &status).unwrap();
        assert!(own_octo_dump(&file, 1, || Some(status.clone())).0);
        assert!(!own_octo_dump(&file, 1, || Some(other)).0);
        assert!(!own_octo_dump(&file, 1, || None).0);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_fan_marked_as_a_pump_and_the_fan_it_follows_are_left_alone_without_force() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let mut settings = Settings::from_report(&report).unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        settings.set_mode(fan(7), FanMode::Follows(fan(3))).unwrap();
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        let mut names = Names::from_report(&names).unwrap();
        names.set(NameSlot::Fan(fan(7)), "Pump").unwrap();
        names.set(NameSlot::Fan(fan(2)), "Old pump").unwrap();
        let mut pumps = Pumps::default();
        pumps
            .add(
                "[service]\nstart-delay = 5\n\n[pump_outputs.\"12345-00042\"]\n\
                 fan7 = true\nfan2 = false\n\n[pump_outputs.\"12345-00043\"]\nfan1 = true\n",
            )
            .unwrap();
        let check = |fans: &[usize]| {
            let fans: Vec<Fan> = fans.iter().map(|number| fan(*number)).collect();
            pumps
                .check("12345-00042", &settings, &names, &fans)
                .map_err(|error| error.to_string())
        };

        let refused = check(&[1, 7]).unwrap_err();
        assert!(
            refused.contains("fan7 (\"Pump\") is marked as a pump"),
            "{refused}"
        );
        let refused = check(&[3]).unwrap_err();
        assert!(
            refused.contains("fan3 gives its settings to the pump fan7"),
            "{refused}"
        );
        check(&[1, 2, 8]).unwrap();
        let unmarked = Pumps::default()
            .check("12345-00042", &settings, &names, &[fan(7)])
            .unwrap_err()
            .to_string();
        assert!(
            unmarked.contains("fan7 (\"Pump\") is a pump by its name"),
            "{unmarked}"
        );
    }

    fn service_with(
        settings: &Settings,
        names: &Names,
        last: &[Event],
    ) -> Service<Cursor<Vec<u8>>, Vec<u8>> {
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[0x3F..0x41].copy_from_slice(&0x7FFFu16.to_be_bytes());
        let mut answers = Vec::new();
        let events = [
            Event::Device {
                connection: 1,
                device: Some(DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                }),
            },
            Event::Settings {
                report: hex::encode(settings.as_report()),
            },
            Event::Names {
                report: hex::encode(names.as_report()),
            },
            Event::History {
                samples: vec![coldplate_ipc::Sample {
                    time: 1,
                    report: Some(hex::encode(&status)),
                    host: Vec::new(),
                }],
            },
        ];
        for event in events.iter().chain(last) {
            write_message(&mut answers, event).unwrap();
        }
        Service {
            reader: Cursor::new(answers),
            writer: Vec::new(),
        }
    }

    fn sent(service: Service<Cursor<Vec<u8>>, Vec<u8>>) -> Vec<Request> {
        let mut sent = Cursor::new(service.writer);
        std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap())
            .collect()
    }

    #[test]
    fn an_alarm_change_that_would_act_at_once_is_sent_only_with_alarm_now() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        let names = blank_names();
        let wanted = [
            (Setting::SignalOutput, 1),
            ("alarm.sensor2".parse().unwrap(), 1),
        ];

        let mut service = service_with(&settings, &names, &[]);
        let refused = set_through(&mut service, &wanted, Some(&Pumps::default()), false)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("act on the signal output at once"),
            "{refused}"
        );
        assert_eq!(sent(service), [Request::Subscribe, Request::Subscribe]);

        let mut service = service_with(&settings, &names, &[]);
        let refused = set_through(&mut service, &[(Setting::SignalOutput, 3)], None, false)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("act on the signal output at once"),
            "{refused}"
        );
        assert_eq!(sent(service), [Request::Subscribe, Request::Subscribe]);

        let mut service = service_with(&settings, &names, &[Event::Done]);
        set_through(&mut service, &wanted, Some(&Pumps::default()), true).unwrap();
        let requests = sent(service);
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert!(matches!(&requests[1], Request::SetSettings { changes } if changes.len() == 2));
    }

    #[test]
    fn alarm_now_does_not_let_a_change_to_a_pump_through() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        let mut names = blank_names();
        names
            .set(NameSlot::Fan(Fan::from_number(7).unwrap()), "Pump")
            .unwrap();
        let pumps = pumps_from(&["[pump_outputs.\"12345-00042\"]\nfan7 = true\n"]);
        let wanted = [
            ("fan7.power".parse().unwrap(), 2500),
            (Setting::SignalOutput, 1),
        ];

        let mut service = service_with(&settings, &names, &[Event::Done]);
        let refused = set_through(&mut service, &wanted, Some(&pumps), true)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("--force"), "{refused}");
        assert_eq!(sent(service), [Request::Subscribe]);
    }

    pub(super) fn pumps_from(files: &[&str]) -> Pumps {
        let mut pumps = Pumps::default();
        for file in files {
            pumps.add(file).unwrap();
        }
        pumps
    }

    pub(super) fn blank_names() -> Names {
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        Names::from_report(&names).unwrap()
    }

    #[test]
    fn a_fan_is_a_pump_when_either_engine_file_makes_it_one() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        let mut names = blank_names();
        names.set(NameSlot::Fan(fan(2)), "Old pump").unwrap();
        let freed = "[pump_outputs.\"12345-00042\"]\nfan2 = false\nfan7 = false\n";
        let marked = "[pump_outputs.\"12345-00042\"]\nfan7 = true\n";
        let check = |pumps: &Pumps, number| {
            pumps
                .check("12345-00042", &settings, &names, &[fan(number)])
                .map_err(|error| error.to_string())
        };

        check(&pumps_from(&[freed]), 2).unwrap();
        check(&pumps_from(&[freed]), 7).unwrap();
        let both = pumps_from(&[freed, marked]);
        check(&both, 2).unwrap_err();
        check(&both, 7).unwrap_err();
        check(&pumps_from(&[marked, freed]), 2).unwrap_err();
        let twice = "[pump_outputs.\"12345-00042\"]\nfan02 = true\nfan2 = false\n";
        check(&pumps_from(&[twice]), 2).unwrap_err();
    }

    pub(super) fn blank_settings() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    #[test]
    fn pump_marks_are_never_read_halfway_through_a_settings_change() {
        let folder = env::temp_dir().join(format!("coldplate-marks-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let files = [folder.join("engine.toml")];
        fs::write(&files[0], "[pump_outputs.\"12345-00042\"]\nfan2 = true\n").unwrap();
        let held = coldplate_ipc::settings::Locked::open(&folder).unwrap();
        assert!(Pumps::read(false, &files).is_err());
        drop(held);
        assert!(Pumps::read(false, &files).unwrap().is_some());
        fs::create_dir(folder.join(".coldplate-pending")).unwrap();
        assert!(Pumps::read(false, &files).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pumps_come_from_the_engine_files_and_one_that_cannot_be_read_stops_the_change() {
        let folder = env::temp_dir().join(format!("coldplate-pumps-{}", std::process::id()));
        let unreadable = folder.join("engine.toml.d");
        fs::create_dir_all(&unreadable).unwrap();
        let file = folder.join("engine.toml");
        fs::write(&file, "[pump_outputs.\"12345-00042\"]\nfan2 = true\n").unwrap();
        let files = [folder.join("missing.toml"), file.clone()];
        let fan2 = [Fan::from_number(2).unwrap()];

        let pumps = Pumps::read(false, &files).unwrap().unwrap();
        let settings = blank_settings();
        pumps
            .check("12345-00042", &settings, &blank_names(), &fan2)
            .unwrap_err();
        assert!(Pumps::read(false, &[unreadable, file]).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pump_marks_in_the_settings_folder_count_while_older_files_wait_to_be_moved() {
        let base = env::temp_dir().join(format!("coldplate-waiting-{}", std::process::id()));
        let own = Folders::apart(&base.join("config"), &base.join("data"), &base);
        let shared = Folders::under(&base.join("documents/Coldplate"));
        let marked = "[pump_outputs.\"12345-00042\"]\nfan2 = true\n";
        fs::create_dir_all(&shared.settings).unwrap();
        fs::write(shared.engine_file(), marked).unwrap();
        folders::Note::write(&own, &shared).unwrap();
        fs::write(own.engine_file(), "").unwrap();
        let files = || marks_files(None, Some(own.clone()), Some(shared.clone()), None);

        let pumps = Pumps::read(false, &files().unwrap()).unwrap().unwrap();
        let fan2 = [Fan::from_number(2).unwrap()];
        pumps
            .check("12345-00042", &blank_settings(), &blank_names(), &fan2)
            .unwrap_err();
        fs::remove_dir_all(&shared.root).unwrap();
        assert!(files().is_err());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_new_name_takes_no_fan_out_of_the_pumps_without_force() {
        let fan = |number| Fan::from_number(number).unwrap();
        let mut before = blank_names();
        before.set(NameSlot::Fan(fan(3)), "Pump").unwrap();
        let rename = |text: &str| {
            let mut after = before.clone();
            after.set(NameSlot::Fan(fan(3)), text).unwrap();
            after
        };
        let check = |pumps: &Pumps, text: &str| {
            pumps
                .check_names("12345-00042", &before, &rename(text))
                .map_err(|error| error.to_string())
        };
        let freed = "[pump_outputs.\"12345-00042\"]\nfan3 = false\n";
        let other = "[pump_outputs.\"12345-00043\"]\nfan3 = true\n";

        check(&Pumps::default(), "Rear fan").unwrap_err();
        check(&pumps_from(&[other]), "Rear fan").unwrap_err();
        check(&pumps_from(&[freed, other]), "Rear fan").unwrap_err();
        check(&pumps_from(&[freed]), "Rear fan").unwrap();
    }

    #[test]
    fn a_probe_report_holds_no_serial_number() {
        let serial = [0x30, 0x39, 0x00, 0x2A];
        let mut status = vec![0u8; STATUS_REPORT_LEN];
        status[0] = STATUS_REPORT_ID;
        status[3..7].copy_from_slice(&serial);
        let mut elsewhere = vec![0x02, 0xFF];
        elsewhere.extend(serial);
        let device = |product_id, serial: &str| Found {
            product_id,
            name: "Device".into(),
            serial: serial.into(),
            driver: String::new(),
            node: Some("/dev/hidraw0".into()),
            hid: "/sys/bus/hid/devices/0003:0C70:F011.0001".into(),
            usb_interface: "1-1:1.1".into(),
        };

        let mut report = String::new();
        for (node, heard) in [
            (device(USB_PRODUCT_ID, ""), status),
            (device(0xF00D, "12345-00042"), elsewhere),
        ] {
            let probed = Probed {
                descriptor: Ok(Vec::new()),
                heard: Ok(vec![(heard, 1)]),
                asked: None,
                power: None,
            };
            describe_device(&mut report, &node, probed, 3, false, None);
        }
        let mut legacy = vec![0u8; 118];
        legacy[0] = 0x02;
        legacy[0x09..0x0D].copy_from_slice(&[0x39, 0x30, 0x2A, 0x00]);
        let asked = Asked {
            report_id: 0x02,
            answer: Ok(legacy),
        };
        let probed = Probed {
            descriptor: Ok(Vec::new()),
            heard: Ok(Vec::new()),
            asked: Some(asked),
            power: None,
        };
        describe_device(&mut report, &device(0xF003, ""), probed, 3, false, None);

        assert!(!report.contains("12345-00042"), "{report}");
        assert!(!report.contains("3039002a"), "{report}");
        assert!(!report.contains("39302a00"), "{report}");
        assert!(report.contains("Feature report 0x02"), "{report}");
        assert!(report.contains("Serial number: #####-#####"), "{report}");
    }

    #[test]
    fn the_save_is_sent_when_the_line_before_it_could_not_be_printed() {
        let mut saved = false;
        let result = save_after(Duration::ZERO, Err(OutputClosed.into()), || {
            saved = true;
            Ok(())
        });
        assert!(saved);
        assert!(result.is_err_and(|error| error.is::<OutputClosed>()));
    }

    #[test]
    fn settings_and_names_without_a_serial_number_are_not_taken_for_a_device() {
        let mut settings = vec![0u8; SETTINGS_REPORT_LEN];
        settings[0] = SETTINGS_REPORT_ID;
        settings[2] = 2;
        seal_report(&mut settings);
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        let mut answers = Vec::new();
        for event in [
            Event::Settings {
                report: hex::encode(&settings),
            },
            Event::Names {
                report: hex::encode(&names),
            },
        ] {
            write_message(&mut answers, &event).unwrap();
        }
        let mut service = Service {
            reader: Cursor::new(answers),
            writer: Vec::new(),
        };
        assert!(service.device().is_err());
    }

    #[test]
    fn a_pending_alarm_blocks_direct_saves_only_for_its_octo() {
        let folder = env::temp_dir().join(format!("coldplate-alarm-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("state.json");
        assert!(check_alarm_file(&file, "12345-00042").is_ok());
        fs::write(
            &file,
            r#"{"alarms_off":{"12345-00042":{"alarms":128,"checksum":10}}}"#,
        )
        .unwrap();
        assert!(check_alarm_file(&file, "12345-00042").is_err());
        assert!(check_alarm_file(&file, "12345-00043").is_ok());
        for data in ["{", r#"{"check_alarms":true}"#, r#"{"shutdowns":"lost"}"#] {
            fs::write(&file, data).unwrap();
            assert!(check_alarm_file(&file, "12345-00043").is_err());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn preset_assignment_power_and_target_writes_require_fan_confirmation_through_the_service() {
        for (command, change) in [
            ("assign-preset", "4 32"),
            ("assign-preset", "1 previous"),
            ("preset", "32 61.25"),
            ("preset", "32 previous"),
            ("target", "8 35.25"),
            ("target", "8 previous"),
        ] {
            let line = format!("coldplatectl aquaero {command} --serial 12345-00042 {change}");
            let parse =
                |flags: &str| Cli::try_parse_from(format!("{line} {flags}").split_whitespace());
            let preview = parse("").unwrap();
            assert!(!writes(&preview.command));
            assert!(heard_for(&preview.command).is_none());
            assert!(parse("--apply 12345678").is_err());
            assert!(parse("--confirm-fan").is_err());
            let apply = parse("--apply 12345678 --confirm-fan").unwrap();
            assert!(writes(&apply.command));
            assert!(heard_for(&apply.command).is_none());
        }
    }

    #[test]
    fn moving_a_fan_between_groups_requires_a_review_and_group_confirmation() {
        for preset in ["1", "previous"] {
            let line = format!(
                "coldplatectl aquaero assign-shared-preset --serial 12345-00042 4 {preset}"
            );
            let parse =
                |flags: &str| Cli::try_parse_from(format!("{line} {flags}").split_whitespace());
            let preview = parse("").unwrap();
            assert!(!writes(&preview.command));
            assert!(heard_for(&preview.command).is_none());
            assert!(parse("--apply 12345678").is_err());
            assert!(parse("--confirm-fans").is_err());
            assert!(parse("--apply 12345678 --confirm-fan").is_err());
            let apply = parse("--apply 12345678 --confirm-fans").unwrap();
            assert!(writes(&apply.command));
            assert!(heard_for(&apply.command).is_none());
        }
    }

    #[test]
    fn direct_aquaero_changes_are_writes_without_a_separate_device_lookup() {
        for line in ["aquaero set output1=pwm", "aquaero speed 1 50"] {
            let cli = Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
                .unwrap();
            assert!(writes(&cli.command), "{line}");
            assert!(heard_for(&cli.command).is_none(), "{line}");
        }
    }

    #[test]
    fn octo_changes_never_check_an_unrelated_device() {
        for line in [
            "set fan1.mode=pwm",
            "alarm-recovery switch-on --confirm",
            "alarm-recovery leave-off --confirm",
            "name fan1=Front",
            "feed soft1=30",
            "override fan1.output=50",
            "override --clear-all",
            "restore settings.bin --apply",
            "octo remember 12345-00042 --apply none",
        ] {
            let cli = Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
                .unwrap();
            assert!(writes(&cli.command), "{line}");
            assert!(heard_for(&cli.command).is_none(), "{line}");
        }
    }

    #[test]
    fn commands_with_a_separate_firmware_check_use_the_write_rule_for_changes() {
        for line in [
            "quadro set fan1.mode=pwm",
            "quadro name fan1=Front",
            "quadro restore settings.bin --apply",
            "highflow set alarm.flow=50",
            "highflow copy-effect 2 7 --apply",
            "highflow name flow=Loop",
            "highflow reset-volume --yes",
            "highflow restore settings.bin --apply",
            "farbwerk360 set led1=on",
            "farbwerk360 copy-effect 1 2 --apply",
            "farbwerk360 move-controller 2 --strip 2 --first-led 9 --apply",
            "farbwerk360 duplicate-controller 2 --apply",
            "farbwerk360 remove-controller 7 --apply",
            "farbwerk360 restore settings.bin --apply",
            "leakshield feed --rpm 1000",
        ] {
            let cli = Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
                .unwrap();
            assert!(matches!(heard_for(&cli.command), Some((_, true))), "{line}");
        }
    }
}
