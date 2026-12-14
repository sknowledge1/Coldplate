use std::io;
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::leakshield::{LeakShield, LeakShieldFeed};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::leakshield::{PUMP_RPM_FLOOR, Values};
use coldplate_proto::leakshield::{
    FEED_NONE, FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, feed_packet,
};

use super::{decimal, flow_text, open, pump_text};
use crate::listen::Heard;
use crate::{CommandResult, DriverPwm, STATUS_TIMEOUT, before_write_notice, print};

pub const HEARD: Heard = Heard {
    name: "LEAKSHIELD",
    find: LeakShield::find,
    report_id: STATUS_REPORT_ID,
    firmware_offset: FIRMWARE_OFFSET,
    known_len: STATUS_REPORT_MIN_LEN,
    firmware_offset_confirmed: false,
};

const FEED_INTERVAL: Duration = Duration::from_secs(coldplate_ipc::leakshield::INTERVAL);
const SETTLE: Duration = Duration::from_millis(1500);

#[derive(clap::Args)]
pub struct Options {
    #[arg(long, help = "The pump's real speed in rpm. Below 1000 needs --force")]
    rpm: Option<u16>,
    #[arg(long, help = "Flow in l/h, for example 150.5")]
    flow: Option<f64>,
    #[arg(
        long,
        default_value_t = 0,
        help = "Keep sending every 10 s for this long, instead of once"
    )]
    seconds: u32,
    #[arg(
        long,
        help = "Allow --rpm below 1000, for a pump that really runs this slowly"
    )]
    force: bool,
}

fn rpm_allowed(rpm: Option<u16>, force: bool) -> CommandResult {
    match rpm {
        Some(rpm) if rpm < PUMP_RPM_FLOOR && !force => {
            // i18n: error printed by coldplatectl; {0} is the speed given, {1} the lowest speed sent without --force; --force is an option and stays as it is
            Err(trf(
                "--rpm {0} is below {1}. Nothing was sent. If the pump really runs this slowly, repeat with --force",
                &[&rpm, &PUMP_RPM_FLOOR],
            )
            .into())
        }
        _ => Ok(()),
    }
}

pub fn feed(serial: Option<&str>, options: Options) -> CommandResult {
    let Options {
        rpm,
        flow: flow_lph,
        seconds,
        force,
    } = options;
    if rpm.is_none() && flow_lph.is_none() {
        // i18n: error printed by coldplatectl; --rpm and --flow are options and stay as they are
        return Err(tr("give --rpm, --flow or both").into());
    }
    rpm_allowed(rpm, force)?;
    let flow = match flow_lph {
        None => None,
        Some(lph) => {
            let decilitres = (lph * 10.0).round();
            if !(0.0..f64::from(FEED_NONE)).contains(&decilitres) {
                // i18n: error printed by coldplatectl; {0} is the flow given, {1} the highest flow that can be sent
                return Err(trf(
                    "--flow {0} is out of range: 0 to {1} l/h",
                    &[&lph, &decimal(i32::from(FEED_NONE - 1), 1)],
                )
                .into());
            }
            Some(decilitres as u16)
        }
    };
    let packet = feed_packet(rpm, flow).map_err(|error| format!("--rpm {error}"))?;
    // i18n: printed by coldplatectl before it writes; aquacomputer_d5next is the name of a Linux driver
    print(&tr(
        "Not yet tested on real hardware: this sends the feed packet of the out-of-tree aquacomputer_d5next driver.\n",
    ))?;

    let (mut device, found) = open(serial)?;
    before_write_notice(device.path(), DriverPwm::Apart)?;
    let sender = LeakShieldFeed::open(device.path()).map_err(|error| match error.kind() {
        // i18n: error printed by coldplatectl; {0} is the reason
        io::ErrorKind::ResourceBusy => trf(
            "cannot use the LEAKSHIELD's bulk endpoint: {0}. Another program, or a kernel driver, holds its interface",
            &[&error],
        ),
        // i18n: error printed by coldplatectl; {0} is the reason
        _ => trf("cannot use the LEAKSHIELD's bulk endpoint: {0}", &[&error]),
    })?;
    let until = Instant::now() + Duration::from_secs(u64::from(seconds));
    loop {
        let current = device.read_status(STATUS_TIMEOUT)?;
        LeakShield::confirm(Some(&found.serial), &current)?;
        if LeakShield::selected(Some(&found.serial))? != found {
            return Err(tr("The LEAKSHIELD changed or stopped. The feed has stopped.").into());
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "a LEAKSHIELD feed packet, sent each interval"
        )]
        sender.send(&packet)?;
        let settled = Instant::now() + SETTLE;
        let mut status = device.read_status(STATUS_TIMEOUT)?;
        while Instant::now() < settled {
            status = device.read_status(STATUS_TIMEOUT)?;
        }
        LeakShield::confirm(Some(&found.serial), &status)?;
        print(&format!(
            "{}\n",
            // i18n: printed by coldplatectl after sending values; {0} is a pump speed such as "2400 rpm", {1} a flow such as "150.5 l/h", each or both "no value"
            trf(
                "Sent. The LEAKSHIELD now has: pump {0}, flow {1}",
                &[&pump_text(&status), &flow_text(&status)]
            )
        ))?;
        if !(Values { rpm, flow }).matches(&status) {
            // i18n: printed by coldplatectl after "Sent. The LEAKSHIELD now has: …" when the pump speed or flow it reports differs from what was sent
            print(&tr(
                "Warning: the LEAKSHIELD does not show the values sent.\n",
            ))?;
        }
        if Instant::now() + FEED_INTERVAL > until {
            // i18n: printed by coldplatectl after the last packet of a feed
            return print(&tr("The LEAKSHIELD keeps a value for about 5 minutes.\n"));
        }
        let node = device.path().to_owned();
        drop(device);
        thread::sleep(FEED_INTERVAL);
        device = LeakShield::open_read_only(node)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pump_speed_below_the_floor_needs_force() {
        assert!(rpm_allowed(Some(999), false).is_err());
        assert!(rpm_allowed(Some(1000), false).is_ok());
    }
}
