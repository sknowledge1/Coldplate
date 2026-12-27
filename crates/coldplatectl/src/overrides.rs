use std::error::Error;

use coldplate_i18n::trf;
use coldplate_proto::octo::{FIRST_STRIP_CHANNEL, Fan, OVERRIDE_CHANNELS, Override, Status};
use coldplate_proto::versions::OCTO_OVERRIDE_FROM;

use crate::{
    Access, CommandResult, OctoGuard, Pumps, engine_files, print, warn_octo_if_aquaero_present,
};

const NEUTRAL: [Override; OVERRIDE_CHANNELS] = [Override::NONE; OVERRIDE_CHANNELS];

#[derive(clap::Args)]
pub struct Options {
    #[arg(
        long,
        required = true,
        help = "Reset all eight fan overrides and both strip brightness scales once. They stay neutral until changed again"
    )]
    clear_all: bool,
    #[arg(
        long,
        help = "Allow changes to pumps and the fans whose settings they use"
    )]
    force: bool,
}

impl Options {
    pub fn run(self) -> CommandResult {
        let ((mut device, mut guard), pumps) = Pumps::read_holding(
            || OctoGuard::open(Access::ReadWrite),
            self.force,
            engine_files,
        )?;
        warn_octo_if_aquaero_present()?;
        let (bulk, _) = guard.bulk(&device)?;
        let status = guard.fresh(&mut device)?;
        let Some(changed) = held_fans(&status)? else {
            return Ok(());
        };
        if let Some(pumps) = pumps
            && !changed.is_empty()
        {
            let settings = device.read_settings()?;
            pumps.check_on(&device, guard.target.serial(), &settings, &changed)?;
        }
        guard.before_write(&mut device)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "all OCTO overrides reset, sent after the pump check unless --force"
        )]
        let sent = bulk.send_overrides(&NEUTRAL);
        let now = guard.fresh(&mut device).map_err(|error| {
            format!("{error}. The overrides are unknown. No further packet was sent")
        })?;
        confirmed(sent, &now)?;
        print("All eight fan overrides and both strip scales are neutral.\n")
    }
}

fn held_fans(status: &Status) -> Result<Option<Vec<Fan>>, Box<dyn Error>> {
    if status.firmware < OCTO_OVERRIDE_FROM {
        // i18n: printed by coldplatectl; {0} is the firmware version the OCTO reports, {1} a version number such as 1017
        return Err(trf(
            "the OCTO reports firmware {0}; Coldplate sends override packets only from firmware {1} on, so nothing was sent",
            &[&status.firmware, &OCTO_OVERRIDE_FROM],
        ).into());
    }
    if matches!(status.serial, (0, 0) | (u16::MAX, u16::MAX)) {
        return Err("the OCTO could not be identified, so nothing was sent".into());
    }
    let held = status.overrides();
    Ok((held != NEUTRAL).then(|| {
        Fan::all()
            .filter(|fan| held[fan.index()] != Override::NONE)
            .collect()
    }))
}

fn confirmed(sent: Result<(), impl Error + 'static>, now: &Status) -> CommandResult {
    if let Some(held) = active(now) {
        let why = sent.err().map_or_else(
            || "the OCTO did not confirm the override".into(),
            |error| error.to_string(),
        );
        return Err(format!("{why}. The OCTO still holds {held}").into());
    }
    Ok(sent?)
}

pub(super) fn active(status: &Status) -> Option<String> {
    if status.firmware < OCTO_OVERRIDE_FROM {
        return None;
    }
    let mut changes = Vec::new();
    for (index, held) in status.overrides().into_iter().enumerate() {
        if held == Override::NONE {
            continue;
        }
        if index < FIRST_STRIP_CHANNEL {
            changes.push(format!(
                "fan{} input={:.2} output={:.2} scale={:.3}",
                index + 1,
                f64::from(held.input_offset) / 100.0,
                f64::from(held.output_offset) / 100.0,
                f64::from(held.output_scale as u16) / 1000.0
            ));
        } else {
            changes.push(format!(
                "strip{} scale={:.3}",
                index + 1 - FIRST_STRIP_CHANNEL,
                f64::from(held.output_scale as u16) / 1000.0
            ));
        }
    }
    (!changes.is_empty()).then(|| changes.join(", "))
}

#[cfg(test)]
mod tests {
    use coldplate_proto::octo::{FanMode, NameSlot};

    use super::*;
    use crate::pumps::tests::{blank_names, blank_settings, pumps_from};

    fn holding() -> Status {
        let mut status = Status {
            serial: (12345, 42),
            firmware: 1017,
            ..Status::default()
        };
        for (i, fan) in status.fans.iter_mut().enumerate() {
            fan.input_offset = i as i16 + 1;
            fan.output_offset = -12345;
            fan.output_scale = 1500;
        }
        status.strips[0].output_scale = 1235;
        status.strips[1].output_scale = 0xf123;
        status
    }

    #[test]
    fn clearing_all_leaves_a_pump_and_its_leaders_alone() {
        let fan = |n| Fan::from_number(n).unwrap();
        let mut settings = blank_settings();
        settings.set_mode(fan(3), FanMode::Follows(fan(2))).unwrap();
        settings.set_mode(fan(2), FanMode::Follows(fan(1))).unwrap();
        let mut names = blank_names();
        names.set(NameSlot::Fan(fan(3)), "Pump").unwrap();
        let pumps = pumps_from(&["[pump_outputs.\"12345-00042\"]\nfan4 = true\n"]);
        for (held, protected) in [(1, true), (2, true), (3, true), (4, true), (8, false)] {
            let mut status = holding();
            for (i, one) in status.fans.iter_mut().enumerate() {
                if i + 1 != held {
                    (one.input_offset, one.output_offset, one.output_scale) = (0, 0, 1000);
                }
            }
            let changed = held_fans(&status).unwrap().unwrap();
            assert_eq!(changed, [fan(held)]);
            let refused = pumps.check(&status.serial_text(), &settings, &names, &changed);
            assert_eq!(refused.is_err(), protected, "fan{held}");
        }
        let all = held_fans(&holding()).unwrap().unwrap();
        assert_eq!(all, Fan::all().collect::<Vec<_>>());
    }

    #[test]
    fn held_strips_alone_touch_no_fan_and_neutral_values_need_no_packet() {
        let mut status = holding();
        for fan in &mut status.fans {
            (fan.input_offset, fan.output_offset, fan.output_scale) = (0, 0, 1000);
        }
        assert_eq!(held_fans(&status).unwrap(), Some(vec![]));
        assert_eq!(
            active(&status).unwrap(),
            "strip1 scale=1.235, strip2 scale=61.731"
        );
        for strip in &mut status.strips {
            strip.output_scale = 1000;
        }
        assert_eq!(held_fans(&status).unwrap(), None);
        assert_eq!(active(&status), None);
    }

    #[test]
    fn success_needs_both_an_accepted_packet_and_neutral_values() {
        let refused = || Err(std::io::Error::other("refused"));
        let still = confirmed(refused(), &holding()).unwrap_err().to_string();
        assert!(still.starts_with("refused. The OCTO still holds fan1 input=0.01"));
        let ignored = confirmed(Ok::<(), std::io::Error>(()), &holding()).unwrap_err();
        assert!(ignored.to_string().contains("did not confirm"));
        let mut neutral = Status {
            firmware: 1017,
            ..Status::default()
        };
        for fan in &mut neutral.fans {
            fan.output_scale = 1000;
        }
        assert_eq!(neutral.overrides(), NEUTRAL);
        assert!(confirmed(refused(), &neutral).is_err());
        assert!(confirmed(Ok::<(), std::io::Error>(()), &neutral).is_ok());
    }

    #[test]
    fn no_packet_goes_to_old_firmware_or_an_unidentified_octo() {
        for change in [
            |status: &mut Status| status.firmware = 1016,
            |status: &mut Status| status.serial = (0, 0),
            |status: &mut Status| status.serial = (u16::MAX, u16::MAX),
        ] {
            let mut status = holding();
            change(&mut status);
            assert!(held_fans(&status).is_err());
        }
    }
}
