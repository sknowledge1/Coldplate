use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coldplate_device::octo::Error as DeviceError;
use coldplate_proto::octo::{Fan, Override, Status};

use super::{Channels, Checked, Port, fresh, remaining, same_run, send_and_confirm};
use crate::{CommandResult, STATUS_TIMEOUT};

#[derive(clap::Args)]
pub(super) struct Timed {
    #[arg(
        required_unless_present = "clear_all",
        value_name = "FANn.WHAT=VALUE",
        help = "input adds -100 to 100 K, output adds -100 to 100 percentage points, scale multiplies by 0 to 10. Unspecified values stay as they are"
    )]
    values: Vec<Change>,
    #[arg(
        long,
        default_value_t = 10,
        help = "How long to keep the override before restoring the starting values"
    )]
    pub(super) seconds: u32,
    #[arg(long, help = "Send once instead of once a second")]
    once: bool,
    #[arg(
        long,
        help = "Leave the requested values on the device after the command exits"
    )]
    keep: bool,
}

#[derive(Clone)]
struct Change {
    fan: Fan,
    part: Part,
}

#[derive(Clone)]
enum Part {
    Input(i16),
    Output(i16),
    Scale(i16),
}

impl FromStr for Change {
    type Err = String;

    fn from_str(entry: &str) -> Result<Self, String> {
        let parsed = entry.split_once('=').and_then(|(key, value)| {
            let (fan, what) = key.split_once('.')?;
            let fan = Fan::from_number(fan.strip_prefix("fan")?.parse().ok()?)?;
            Some((fan, what, value.trim().parse::<f64>().ok()?))
        });
        let Some((fan, what, value)) = parsed else {
            return Err(format!("{entry:?} is not of the form FANn.WHAT=VALUE"));
        };
        let part = match what {
            "input" => Override::typed_offset(value).map(Part::Input),
            "output" => Override::typed_offset(value).map(Part::Output),
            "scale" => Override::typed_scale(value).map(Part::Scale),
            _ => return Err(format!("{what:?} is not input, output or scale")),
        };
        let part = part.ok_or_else(|| format!("{value} is out of range for {what}"))?;
        Ok(Self { fan, part })
    }
}

impl Timed {
    pub(super) fn wanted(&self, mut held: Channels) -> Channels {
        for change in &self.values {
            let fan = &mut held[change.fan.index()];
            match change.part {
                Part::Input(value) => fan.input_offset = value,
                Part::Output(value) => fan.output_offset = value,
                Part::Scale(value) => fan.output_scale = value,
            }
        }
        held
    }

    pub(super) fn hold(
        &self,
        port: &mut impl Port,
        mut checked: Checked,
        changed: &[Fan],
        stop: &AtomicBool,
        mut show: impl FnMut(&str) -> CommandResult,
    ) -> CommandResult {
        let seconds = self.seconds;
        let mut result = Ok(());
        for second in 1..=seconds {
            if stop.load(Ordering::Relaxed) {
                if second == 1 {
                    return Ok(());
                }
                break;
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "the requested OCTO overrides, sent after the pump check unless --force"
            )]
            let sent = send_and_confirm(port, &mut checked, second == 1 || !self.once)?;
            result = sent;
            if result.is_err() {
                break;
            }
            result = show(&readings(&checked.last, second, changed));
            if !self.keep || second < seconds {
                check_after_printing(port, &mut checked.last, &checked.before)?;
            }
            if result.is_err() {
                break;
            }
        }

        if self.keep {
            return result.map_err(|why| {
                format!("{why}. {}", remaining(&checked.before, &checked.last)).into()
            });
        }
        restore(port, &checked.last, &checked.before)?;
        result
    }
}

fn check_after_printing(
    port: &mut impl Port,
    last: &mut Status,
    before: &Channels,
) -> CommandResult {
    let until = Instant::now() + STATUS_TIMEOUT;
    loop {
        let now = match port.read(Duration::ZERO) {
            Err(DeviceError::NoStatus) => return Ok(()),
            Err(error) => return Err(format!("{error}. The overrides are unknown").into()),
            Ok(status) => status,
        };
        same_run(last, &now)?;
        if now.overrides() != last.overrides() {
            return Err(format!("the overrides changed. {}", remaining(before, &now)).into());
        }
        *last = now;
        if Instant::now() >= until {
            return Err("cannot get a current status. The overrides are unknown".into());
        }
    }
}

fn restore(port: &mut impl Port, last: &Status, before: &Channels) -> CommandResult {
    #[expect(
        clippy::disallowed_methods,
        reason = "the starting OCTO overrides, sent back at the end"
    )]
    let sent = port.send(before);
    let now = fresh(port).map_err(|why| {
        format!("{why}. Could not confirm the starting values. The overrides are unknown")
    })?;
    same_run(last, &now)?;
    if now.overrides() != *before {
        return Err(format!(
            "could not restore the starting values. {}",
            remaining(before, &now)
        )
        .into());
    }
    sent.map_err(|why| format!("{why}. The OCTO confirmed the starting values").into())
}

fn readings(status: &Status, second: u32, changed: &[Fan]) -> String {
    let fans: Vec<String> = changed
        .iter()
        .map(|fan| {
            let reading = &status.fans[fan.index()];
            format!(
                "fan{}: controller {:.2} %, output {:.2} %",
                fan.number(),
                f64::from(reading.controller_centipercent) / 100.0,
                f64::from(reading.power_centipercent) / 100.0
            )
        })
        .collect();
    format!("{second:3} s  {}\n", fans.join("  "))
}
