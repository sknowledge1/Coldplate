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
            help = "How long to keep supplying the values"
        )]
        seconds: u32,
        #[arg(
            long,
            default_value_t = 0,
            help = "How long to keep watching the device after the last value was sent"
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
        about = "List fan and pump speed scales or change one in the service. Reset forgets the highest sustained speed. No device setting changes"
    )]
    SpeedScale {
        #[arg(help = "A speed ID from the list, for example octo/fan1/speed")]
        id: Option<String>,
        #[arg(value_enum, requires = "id")]
        action: Option<through::ScaleAction>,
    },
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
        Command::SpeedScale { id, action } => through::speed_scale(id.as_deref(), action),
        Command::PumpMark {
            fan,
            choice,
            confirm,
        } => pump_marks::run(fan, choice, confirm),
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
        | Command::SpeedScale {
            action: Some(_), ..
        }
        | Command::PumpMark {
            choice: Some(_), ..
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
        Command::Leakshield {
            command: leakshield::Command::Live { apply, .. },
            ..
        } => *apply,
        #[cfg(feature = "bench")]
        Command::Leakshield {
            command: leakshield::Command::Feed(_),
            ..
        } => true,
        #[cfg(feature = "bench")]
        Command::Feed { .. } => true,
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
mod tests {
    use super::*;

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
        let mut lines = vec![
            "set fan1.mode=pwm",
            "alarm-recovery switch-on --confirm",
            "alarm-recovery leave-off --confirm",
            "settings-recovery keep --confirm",
            "settings-recovery put-back --confirm",
            "name fan1=Front",
            "override --clear-all",
            "restore settings.bin --apply",
            "octo remember 12345-00042 --apply none",
        ];
        if cfg!(feature = "bench") {
            lines.extend(["feed soft1=30", "override fan1.output=50"]);
        }
        for line in lines {
            let cli = Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
                .unwrap();
            assert!(writes(&cli.command), "{line}");
            assert!(heard_for(&cli.command).is_none(), "{line}");
        }
    }

    #[test]
    fn commands_with_a_separate_firmware_check_use_the_write_rule_for_changes() {
        let mut lines = vec![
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
        ];
        if cfg!(feature = "bench") {
            lines.push("leakshield feed --rpm 1000");
        }
        for line in lines {
            let cli = Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
                .unwrap();
            assert!(matches!(heard_for(&cli.command), Some((_, true))), "{line}");
        }
    }

    #[cfg(not(feature = "bench"))]
    #[test]
    fn a_shipped_build_sends_no_test_values() {
        let parse = |line: &str| {
            Cli::try_parse_from(std::iter::once("coldplatectl").chain(line.split(' ')))
        };
        for line in [
            "feed soft1=30",
            "override fan1.output=50",
            "override fan1.output=50 --clear-all",
            "override --clear-all --seconds 5",
            "override",
            "leakshield feed --rpm 1000",
            "homeassistant feed room 21",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
        assert!(writes(&parse("override --clear-all").unwrap().command));
    }
}
