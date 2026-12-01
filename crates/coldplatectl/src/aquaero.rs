use std::error::Error;
use std::fmt::Write as _;
use std::io;

use clap::Subcommand;
use coldplate_device::aquaero::Aquaero;
use coldplate_proto::aquaero::{self, OUTPUT_COUNT, OutputMode, SETTINGS_REPORT_LEN, Settings};

use crate::{CommandResult, print};

const UNTESTED: &str = "Not yet tested on real hardware: this does what aquacontrol does, which \
                        its author tested on an aquaero 6 LT with firmware 2104.\n";

#[derive(Subcommand)]
pub enum Command {
    /// Print whether each output of the connected aquaero is in PWM or DC
    /// mode. Only reads
    Get,
    /// Switch outputs between PWM and DC, for example: output1=pwm
    /// output2=dc
    Set {
        #[arg(required = true, value_name = "OUTPUTn=pwm|dc")]
        changes: Vec<String>,
        /// Allow switching an output to DC. A pump or fan that needs a PWM
        /// signal can stop in DC mode
        #[arg(long)]
        force: bool,
    },
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Get => get(),
        Command::Set { changes, force } => set(&changes, force),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    ReadOnly,
    ReadWrite,
}

fn open(access: Access) -> Result<(Aquaero, Vec<u8>), Box<dyn Error>> {
    let nodes = Aquaero::find()?;
    if nodes.is_empty() {
        return Err("no aquaero is connected".into());
    }
    let mut failure = String::new();
    for node in &nodes {
        let opened = match access {
            Access::ReadOnly => Aquaero::open_read_only(node),
            Access::ReadWrite => Aquaero::open_read_write(node),
        };
        let device = match opened {
            Ok(device) => device,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Err(format!(
                    "no permission to open {}. Install the Coldplate udev rule \
                     (packaging/udev/install-udev-rule.sh) and try again",
                    node.display()
                )
                .into());
            }
            Err(error) => {
                failure = format!("cannot open {}: {error}", node.display());
                continue;
            }
        };
        match device.read_settings_report() {
            Ok(report) => return Ok((device, report)),
            Err(error) => {
                failure = format!("{} did not give report 0x0b: {error}", node.display());
            }
        }
    }
    Err(failure.into())
}

fn refused(error: impl std::fmt::Display) -> Box<dyn Error> {
    format!(
        "{error}. Nothing was written. The aquaero's firmware may differ from the one \
         aquacontrol was tested with (2104); please open an issue with the output of `coldplatectl probe`"
    )
    .into()
}

fn get() -> CommandResult {
    let (device, report) = open(Access::ReadOnly)?;
    let settings = Settings::from_report(&report).map_err(refused)?;

    let mut text = format!("aquaero on {}\n", device.path().display());
    for index in 0..OUTPUT_COUNT {
        let shown = match settings.mode(index) {
            Ok(mode) => mode.key().to_string(),
            Err(_) => format!(
                "unknown ({:#04x})",
                settings.mode_byte(index).unwrap_or_default()
            ),
        };
        writeln!(text, "output{} = {shown}", index + 1)?;
    }
    let described = device
        .report_descriptor()
        .ok()
        .and_then(|descriptor| aquaero::described_length(&descriptor));
    if described != Some(SETTINGS_REPORT_LEN) {
        let length = described.map_or_else(
            || "of unknown length".to_string(),
            |len| format!("{len} bytes"),
        );
        writeln!(
            text,
            "Report 0x0b is {length} on this aquaero, not {SETTINGS_REPORT_LEN}: \
             `coldplatectl aquaero set` refuses to write to it."
        )?;
    }
    print(&text)
}

fn parse_changes(changes: &[String]) -> Result<Vec<(usize, OutputMode)>, Box<dyn Error>> {
    let mut wanted: Vec<(usize, OutputMode)> = Vec::new();
    for change in changes {
        let invalid = || format!("{change:?} is not of the form outputN=pwm or outputN=dc");
        let (key, value) = change.split_once('=').ok_or_else(invalid)?;
        let index = key
            .strip_prefix("output")
            .and_then(|number| number.parse::<usize>().ok())
            .filter(|number| (1..=OUTPUT_COUNT).contains(number))
            .map(|number| number - 1)
            .ok_or_else(|| format!("there is no {key}: the aquaero has output1 to output4"))?;
        let mode = OutputMode::from_key(value).ok_or_else(invalid)?;
        if wanted.iter().any(|&(other, _)| other == index) {
            return Err(format!("{key} is given more than once").into());
        }
        wanted.push((index, mode));
    }
    Ok(wanted)
}

fn switched_to_dc(before: &Settings, after: &Settings) -> Vec<usize> {
    (0..OUTPUT_COUNT)
        .filter(|&index| {
            before.mode(index) == Ok(OutputMode::Pwm) && after.mode(index) == Ok(OutputMode::Dc)
        })
        .collect()
}

fn dc_allowed(to_dc: &[usize], force: bool) -> CommandResult {
    if to_dc.is_empty() || force {
        return Ok(());
    }
    let outputs: Vec<String> = to_dc.iter().map(|i| format!("output{}", i + 1)).collect();
    Err(format!(
        "{} would switch from PWM to DC. A pump or fan that needs a PWM signal can stop \
         in DC mode. If nothing on it needs PWM, repeat with --force",
        outputs.join(", ")
    )
    .into())
}

fn set(changes: &[String], force: bool) -> CommandResult {
    let wanted = parse_changes(changes)?;
    print(UNTESTED)?;

    let (device, report) = open(Access::ReadWrite)?;
    device.check_writable().map_err(refused)?;
    let before = Settings::from_report(&report).map_err(refused)?;
    let after = before.with_modes(&wanted).map_err(refused)?;
    let to_dc = switched_to_dc(&before, &after);
    dc_allowed(&to_dc, force)?;
    if after == before {
        return print("Nothing to change.\n");
    }
    for index in &to_dc {
        print(&format!(
            "Warning: output{} goes to DC; a pump or fan that needs PWM can stop.\n",
            index + 1
        ))?;
    }

    let stored = device.write_settings(&after)?;
    let mut text = String::from("Written and read back.");
    let others = after
        .as_report()
        .iter()
        .zip(stored.as_report())
        .filter(|(a, b)| a != b)
        .count();
    if others > 0 {
        write!(
            text,
            " {others} other bytes of the report read back differently."
        )?;
    }
    text.push_str(
        " Not saved separately: aquacontrol sends no save command, and whether the aquaero \
         keeps this after a power loss is not known.\n",
    );
    print(&text)
}

#[cfg(test)]
mod tests {
    use coldplate_proto::aquaero::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    use super::*;

    #[test]
    fn switching_an_output_from_pwm_to_dc_needs_force() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        let all_dc = Settings::from_report(&report).unwrap();
        let all_pwm = all_dc
            .with_modes(
                &(0..OUTPUT_COUNT)
                    .map(|i| (i, OutputMode::Pwm))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        let wanted = parse_changes(&["output2=dc".into(), "output3=pwm".into()]).unwrap();

        let after = all_pwm.with_modes(&wanted).unwrap();
        assert_eq!(switched_to_dc(&all_pwm, &after), [1]);
        assert!(dc_allowed(&switched_to_dc(&all_pwm, &after), false).is_err());
        assert!(dc_allowed(&switched_to_dc(&all_pwm, &after), true).is_ok());

        let after = all_dc.with_modes(&wanted).unwrap();
        assert!(dc_allowed(&switched_to_dc(&all_dc, &after), false).is_ok());
    }
}
