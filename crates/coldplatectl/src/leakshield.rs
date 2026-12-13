use std::error::Error;
use std::fmt::Write as _;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::leakshield::{LeakShield, LeakShieldFeed};
use coldplate_i18n::{tr, trf};
use coldplate_proto::leakshield::{
    FEED_NONE, FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, Status, feed_packet,
};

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

const FEED_INTERVAL: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_millis(1500);
const PUMP_RPM_FLOOR: u16 = 1000;

#[derive(Subcommand)]
pub enum Command {
    /// Print the current readings of the connected LEAKSHIELD. Only reads
    Status,
    /// Tell the LEAKSHIELD the pump's real speed and flow, which it uses to
    /// judge the pressure. It keeps a value for about 5 minutes
    Feed {
        /// The pump's real speed in rpm. Below 1000 needs --force
        #[arg(long)]
        rpm: Option<u16>,
        /// Flow in l/h, for example 150.5
        #[arg(long)]
        flow: Option<f64>,
        /// Keep sending every 10 s for this long, instead of once
        #[arg(long, default_value_t = 0)]
        seconds: u32,
        /// Allow --rpm below 1000, for a pump that really runs this slowly
        #[arg(long)]
        force: bool,
    },
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
        Command::Feed {
            rpm,
            flow,
            seconds,
            force,
        } => feed(serial, rpm, flow, seconds, force),
    }
}

fn open(serial: Option<&str>) -> Result<(LeakShield, hidraw::Found), Box<dyn Error>> {
    let found = LeakShield::selected(serial)?;
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| tr("The LEAKSHIELD has no hidraw device file."))?;
    let device = LeakShield::open_read_only(node)
        .map_err(|error| hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install))?;
    Ok((device, found))
}

fn decimal(raw: i32, places: u32) -> String {
    let scale = 10u32.pow(places);
    let sign = if raw < 0 { "-" } else { "" };
    let magnitude = raw.unsigned_abs();
    format!(
        "{sign}{}.{:0width$}",
        magnitude / scale,
        magnitude % scale,
        width = places as usize
    )
}

fn given(value: Option<String>) -> String {
    // i18n: shown in place of a reading the LEAKSHIELD has not been given
    value.unwrap_or_else(|| tr("no value"))
}

fn pump_text(status: &Status) -> String {
    given(status.pump_rpm.map(|rpm| format!("{rpm} rpm")))
}

fn flow_text(status: &Status) -> String {
    given(
        status
            .flow_decilitres_per_hour
            .map(|flow| format!("{} l/h", decimal(i32::from(flow), 1))),
    )
}

fn status(serial: Option<&str>) -> CommandResult {
    let (mut device, found) = open(serial)?;
    let status = device.read_status(STATUS_TIMEOUT)?;
    LeakShield::confirm(
        (!found.serial.is_empty()).then_some(found.serial.as_str()),
        &status,
    )?;
    let mbar = |raw: i16| format!("{} mbar", decimal(i32::from(raw), 1));
    let mut rows = vec![
        (
            // i18n: label of the LEAKSHIELD's firmware version
            tr("Firmware"),
            // i18n: {0} is the firmware version, read where the kernel driver reads it; that place has not been checked on a real LEAKSHIELD
            trf("{0} (not confirmed on a device)", &[&status.firmware]),
        ),
        // i18n: the coolant pressure the LEAKSHIELD measures, corrected for the air pressure
        (tr("Pressure"), mbar(status.pressure_decimillibar)),
        (
            tr("Minimum pressure"),
            mbar(status.pressure_min_decimillibar),
        ),
        (
            tr("Target pressure"),
            mbar(status.pressure_target_decimillibar),
        ),
        (
            tr("Maximum pressure"),
            mbar(status.pressure_max_decimillibar),
        ),
        (
            tr("Pressure change"),
            format!(
                "{} mbar/min",
                decimal(i32::from(status.pressure_change_decimillibar_per_minute), 1)
            ),
        ),
    ];
    for (index, temperature) in status.temperatures_centidegrees.iter().enumerate() {
        rows.push((
            // i18n: {0} is the number of one of the LEAKSHIELD's two temperature sensors, both on its electronics
            trf("Electronics temperature {0}", &[&(index + 1)]),
            given(temperature.map(|raw| format!("{} °C", decimal(i32::from(raw), 2)))),
        ));
    }
    rows.extend([
        // i18n: the pump speed the computer last sent to the LEAKSHIELD
        (tr("Pump speed received"), pump_text(&status)),
        // i18n: the flow the computer last sent to the LEAKSHIELD
        (tr("Flow received"), flow_text(&status)),
        (
            tr("Reservoir volume"),
            format!("{} ml", status.reservoir_volume_millilitres),
        ),
        (
            // i18n: how much coolant is in the LEAKSHIELD's reservoir now
            tr("Reservoir filled"),
            format!("{} ml", status.reservoir_filled_millilitres),
        ),
        (
            tr("Fill level"),
            given(
                status
                    .fill_centipercent()
                    .map(|n| format!("{} %", decimal(i32::from(n), 2))),
            ),
        ),
        (
            tr("Volume change"),
            format!("{} ml/h", status.volume_change_millilitres_per_hour),
        ),
    ]);

    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let mut text = trf("LEAKSHIELD on {0}", &[&device.path().display()]);
    text.push('\n');
    for (label, value) in rows {
        let pad = width - label.chars().count();
        writeln!(text, "{label}: {}{value}", " ".repeat(pad))?;
    }
    print(&text)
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

fn feed(
    serial: Option<&str>,
    rpm: Option<u16>,
    flow_lph: Option<f64>,
    seconds: u32,
    force: bool,
) -> CommandResult {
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
        let shown = rpm.is_none_or(|rpm| status.pump_rpm == Some(rpm))
            && flow.is_none_or(|flow| status.flow_decilitres_per_hour == Some(flow));
        if !shown {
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
    fn a_feed_needs_a_running_device_with_the_selected_serial() {
        let mut status = Status {
            serial: (0, 4),
            firmware: 1018,
            ..Status::default()
        };
        assert!(LeakShield::confirm(Some("00000-00004"), &status).is_ok());
        assert!(LeakShield::confirm(Some("00000-00005"), &status).is_err());
        assert!(LeakShield::confirm(Some(""), &status).is_err());
        status.firmware = 1;
        assert!(LeakShield::confirm(Some("00000-00004"), &status).is_err());
    }

    #[test]
    fn a_pump_speed_below_the_floor_needs_force() {
        assert!(rpm_allowed(Some(999), false).is_err());
        assert!(rpm_allowed(Some(1000), false).is_ok());
    }
}
