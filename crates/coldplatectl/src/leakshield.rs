use std::error::Error;
use std::fmt::Write as _;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::hidraw;
use coldplate_device::leakshield::{LeakShield, LeakShieldFeed};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::leakshield::{Input, PUMP_RPM_FLOOR, PressureComparison, Sources, Values};
use coldplate_ipc::{Event, Request, write_message};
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

const FEED_INTERVAL: Duration = Duration::from_secs(coldplate_ipc::leakshield::INTERVAL);
const SETTLE: Duration = Duration::from_millis(1500);

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Print the current readings of the connected LEAKSHIELD. Only reads")]
    Status,
    #[command(
        about = "List live sources, preview sending them through the service or stop the feed"
    )]
    Live {
        #[arg(long, help = "Pump speed ID listed by live")]
        pump: Option<String>,
        #[arg(long, help = "Flow ID listed by live")]
        flow: Option<String>,
        #[arg(long, conflicts_with_all = ["pump", "flow"], help = "Stop the service feed")]
        stop: bool,
        #[arg(long, help = "Carry out the previewed change")]
        apply: bool,
    },
    #[command(
        about = "Tell the LEAKSHIELD the pump's real speed and flow, which it uses to judge the pressure. It keeps a value for about 5 minutes"
    )]
    Feed {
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
    },
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
        Command::Live {
            pump,
            flow,
            stop,
            apply,
        } => live(serial, Sources { pump, flow }, stop, apply),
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
    let raw_mbar = |raw: u16| format!("{} mbar", decimal(i32::from(raw), 2));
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
            // i18n: label of Coldplate's own comparison of the pressure with the reported minimum and maximum
            tr("Pressure vs. limits (calculated)"),
            PressureComparison::from_decimillibars(
                status.pressure_decimillibar,
                status.pressure_min_decimillibar,
                status.pressure_max_decimillibar,
            )
            .text(),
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
        (
            tr("Raw pressure 1 (unverified)"),
            raw_mbar(status.raw_pressure_centimillibar[0]),
        ),
        (
            tr("Raw pressure 2 (unverified)"),
            raw_mbar(status.raw_pressure_centimillibar[1]),
        ),
        (
            tr("Average pressure (unverified)"),
            mbar(status.pressure_average_decimillibar),
        ),
        (
            tr("Air pressure correction (unverified)"),
            mbar(status.air_correction_decimillibar),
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

fn live_input(input: &Input) -> String {
    let device = format!("{} {}", input.model, input.serial);
    format!("{}  ({})", input.id, device.trim_start())
}

fn live(serial: Option<&str>, sources: Sources, stop: bool, apply: bool) -> CommandResult {
    let serial = serial.ok_or("select the LEAKSHIELD with --serial NUMBER before live")?;
    let mut service = crate::service()?.ok_or("start the Coldplate service first")?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let mut sensors = Vec::new();
    let find = |devices: Vec<coldplate_ipc::SeenDevice>| {
        devices
            .into_iter()
            .find(|d| {
                d.product == coldplate_proto::leakshield::USB_PRODUCT_ID && d.serial == serial
            })
            .and_then(|d| d.leak_feed)
            .ok_or(
                "wait for live LEAKSHIELD readings, check Mainboard monitoring and leave safe mode",
            )
    };
    let state = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < coldplate_ipc::LEAKSHIELD_FEED_SINCE => {
                return Err("update the Coldplate service to use live LEAKSHIELD feeds".into());
            }
            Event::HostSensors { sensors: list } => sensors = list,
            Event::Devices { devices } => break find(devices)?,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    };
    let mut text = format!("LEAKSHIELD {serial}  firmware {}\n", state.firmware);
    let selected = |source: &Option<String>| {
        let Some(id) = source else {
            return "off".to_owned();
        };
        state
            .inputs
            .iter()
            .find(|i| &i.id == id)
            .map_or_else(|| id.clone(), live_input)
    };
    if let Some(saved) = &state.active {
        writeln!(
            text,
            "Service feed on. Pump {}  Flow {}",
            selected(&saved.pump),
            selected(&saved.flow)
        )?;
        if let Some(warning) = saved.mps_warning(&state.inputs) {
            writeln!(text, "{warning}")?;
        }
    } else {
        text.push_str("Service feed off.\n");
    }
    if !state.problem.is_empty() {
        writeln!(text, "{}", state.problem)?;
    }
    if let Some(sent) = state.sent {
        writeln!(
            text,
            "{}  {}",
            if sent.confirmed {
                "Confirmed"
            } else {
                "Unconfirmed"
            },
            describe(sent.values)
        )?;
    }
    if sources == Sources::default() && !stop {
        if apply {
            return Err("choose --pump, --flow or --stop before --apply".into());
        }
        for input in &state.inputs {
            writeln!(
                text,
                "{} {}",
                if input.pump { "--pump" } else { "--flow" },
                live_input(input)
            )?;
        }
        return print(&text);
    }
    if stop != state.active.is_some() {
        return Err("check live first. Stop a running feed before changing its sources".into());
    }
    if stop {
        text.push_str("Stop sending. The device can keep each value for about five minutes.\n");
    } else {
        let sample = loop {
            match service.next(until)? {
                Event::History { mut samples } if !samples.is_empty() => {
                    break samples.pop().ok_or("no reading")?;
                }
                Event::Sample(sample) => break sample,
                Event::Failed { message } => return Err(crate::refusal(&message)),
                _ => {}
            }
        };
        let status = sample
            .report
            .as_deref()
            .and_then(coldplate_ipc::hex::decode)
            .and_then(|bytes| coldplate_proto::octo::Status::parse(&bytes).ok());
        let values = sources.values(&state.inputs, |id| {
            coldplate_ipc::values::Source::parse(id, &sensors, &[])?
                .read(status.as_ref(), &sample.host)
        })?;
        writeln!(
            text,
            "Pump {}  Flow {}\n{}",
            selected(&sources.pump),
            selected(&sources.flow),
            describe(values)
        )?;
        if sources.aquastream_flow() {
            text.push_str("Coldplate cannot tell whether the flow is measured or calculated.\n");
        }
        if let Some(warning) = sources.mps_warning(&state.inputs) {
            writeln!(text, "{warning}")?;
        }
        text.push_str("Untested on hardware. The pump speed unit is unconfirmed. Check the loop and stop other feeders. The service sends readings every 10 s with the window closed. Sleep, a restart or a failed check stops the feed. Values can stay on the device for about five minutes.\n");
    }
    if !apply {
        text.push_str("Preview only. Add --apply to make this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_message(
        &mut service.writer,
        &Request::SetLeakshieldFeed {
            serial: serial.into(),
            revision: state.revision,
            sources: (!stop).then_some(sources),
        },
    )?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let mut revision = None;
    let mut accepted = false;
    loop {
        match service.next(until)? {
            Event::Done if stop => return print("Feed stopped.\n"),
            Event::Done => accepted = true,
            Event::Devices { devices } if !stop => {
                let result = find(devices)?;
                if !accepted {
                    revision = Some(result.revision);
                    continue;
                }
                if !result.problem.is_empty() {
                    return Err(crate::refusal(&result.problem));
                }
                if result.active.is_none() || Some(result.revision) != revision {
                    return Err("the feed changed. Check live again".into());
                }
                if let Some(sent) = result.sent.filter(|s| s.confirmed) {
                    return print(&format!(
                        "Confirmed by the LEAKSHIELD. {}\n",
                        describe(sent.values)
                    ));
                }
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

fn describe(values: Values) -> String {
    format!(
        "Pump {}  Flow {}",
        given(values.rpm.map(|v| format!("{v} rpm"))),
        given(
            values
                .flow
                .map(|v| format!("{} l/h", decimal(i32::from(v), 1)))
        )
    )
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
