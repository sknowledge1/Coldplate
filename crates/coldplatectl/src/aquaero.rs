use std::error::Error;
use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::aquaero::{Aquaero, Error as DeviceError, status_interface, unique_status};
use coldplate_device::hidraw::{self, Found};
use coldplate_i18n::{tr, trf, trn};
use coldplate_ipc::aquaero::{software_state_name, source_name};
use coldplate_proto::aquaero::{
    self, Controller, FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, OUTPUT_COUNT,
    OutputControl, Readings, Settings, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::versions;

use crate::{CommandResult, STATUS_TIMEOUT, firmware_note, listen, print};

#[derive(clap::Args)]
pub struct Reader {
    #[arg(
        long,
        value_name = "NUMBER",
        help = "USB serial number from the System page. Required when several aquaeros are connected"
    )]
    serial: Option<String>,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(
        about = "Print temperatures, flows, fans, aquabus pumps and raw LED, relay and power output readings. Skip missing readings. Only reads"
    )]
    Status(Reader),
    #[command(
        about = "Print the model, firmware and each output's PWM or DC mode, mode byte, flags, limits, boost, fuse, controller and sensor source. Only reads"
    )]
    Get(Reader),
    #[command(
        about = "Print stored curves, PID targets, two-point sources, presets, local and aquabus fan assignments, software sensor settings and what reads each software sensor. Only reads"
    )]
    Controllers(Reader),
    #[command(
        about = "Print the status and settings reports of the connected aquaero as hex, each line with its offset, and the serial number set to zero. Only reads"
    )]
    Dump(Reader),
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status(reader) => status(reader.serial.as_deref()),
        Command::Get(reader) => get(reader.serial.as_deref()),
        Command::Controllers(reader) => controllers(reader.serial.as_deref()),
        Command::Dump(reader) => dump(reader.serial.as_deref()),
    }
}

#[derive(Clone, Copy)]
struct Access<'a>(Option<&'a str>);

impl Access<'_> {
    fn select(self, nodes: &[Found]) -> Result<&Found, String> {
        let serial = self.0;
        let mut matching = nodes.iter().filter(|f| {
            f.product_id == USB_PRODUCT_ID
                && serial.is_none_or(|s| !s.trim().is_empty() && f.serial == s)
        });
        let Some(first) = matching.next() else {
            return Err(if serial.is_some() {
                tr("No aquaero matches that USB serial number.")
            } else {
                tr("no aquaero is connected")
            });
        };
        if matching.any(|f| f.usb_device() != first.usb_device()) {
            return Err(match serial {
                // i18n: --serial NUMBER is a command option.
                None => tr(
                    "Several aquaeros are connected. Add --serial NUMBER after the command. The System page shows the USB serial number.",
                ),
                Some(_) => tr("Several aquaeros have that USB serial number."),
            });
        }
        let mut interfaces = nodes
            .iter()
            .filter(|f| f.usb_device() == first.usb_device() && status_interface(f));
        let Some(found) = interfaces.next() else {
            // i18n: `coldplatectl probe` is a command.
            return Err(tr(
                "The aquaero has no USB interface 2. `coldplatectl probe` lists its interfaces.",
            ));
        };
        if interfaces.next().is_some()
            || serial.is_some_and(|s| s != found.serial || !unique_status(nodes, found))
        {
            return Err(tr(
                "Coldplate cannot identify a unique status interface for this aquaero.",
            ));
        }
        Ok(found)
    }

    fn check(self, found: &Found) -> CommandResult {
        if self.select(&hidraw::nodes(USB_VENDOR_ID)?).ok() != Some(found) {
            return Err(
                tr("The selected aquaero changed. Check the System page and try again.").into(),
            );
        }
        Ok(())
    }

    fn check_firmware(self, status: Option<&[u8]>) -> CommandResult {
        const HEARD: listen::Heard = listen::Heard {
            name: "aquaero",
            find: Aquaero::find,
            report_id: aquaero::STATUS_REPORT_ID,
            firmware_offset: aquaero::FIRMWARE_OFFSET,
            known_len: aquaero::STATUS_MIN_LEN,
            firmware_offset_confirmed: true,
        };
        let look = status.map(|bytes| {
            versions::look(
                bytes,
                HEARD.report_id,
                HEARD.firmware_offset,
                HEARD.known_len,
            )
        });
        if let Some(warning) = listen::refuse_firmware_1(&HEARD, look)? {
            eprintln!("coldplatectl: {warning}");
        }
        Ok(())
    }

    fn connect(self) -> Result<(Aquaero, Found), Box<dyn Error>> {
        let nodes = hidraw::nodes(USB_VENDOR_ID)?;
        let found = self.select(&nodes)?;
        let node = found.node.as_ref().ok_or_else(|| {
            // i18n: error; `coldplatectl probe` is a command
            tr("the aquaero is connected, but its USB interface 2, which carries the settings, has no hidraw node. `coldplatectl probe` lists its interfaces")
        })?;
        let device = Aquaero::open_read_only(node).map_err(|error| {
            hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install)
        })?;
        self.check(found)?;
        Ok((device, found.clone()))
    }
}

struct Reports {
    device: Aquaero,
    found: Found,
    status: Option<Vec<u8>>,
    settings: Vec<u8>,
}

fn open(access: Access<'_>) -> Result<Reports, Box<dyn Error>> {
    let (mut device, found) = access.connect()?;
    let status = match device.read_status_report(STATUS_TIMEOUT) {
        Ok(report) => Some(report),
        Err(DeviceError::NoStatus) => None,
        Err(error) => return Err(error.into()),
    };
    access.check_firmware(status.as_deref())?;
    access.check(&found)?;
    let settings = device.read_settings_report().map_err(|error| {
        // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason
        trf(
            "{0} did not give report 0x0b: {1}",
            &[&device.path().display(), &error],
        )
    })?;
    access.check(&found)?;
    Ok(Reports {
        device,
        found,
        status,
        settings,
    })
}

fn refused(error: impl std::fmt::Display) -> Box<dyn Error> {
    // i18n: {0} is the reason, {1} is the link to the page about the device collector
    trf(
        "{0}. Nothing was written. To share a copy of your devices, use the collector at {1}",
        &[
            &error,
            &"https://github.com/sknowledge1/Coldplate/issues/68",
        ],
    )
    .into()
}

fn get(serial: Option<&str>) -> CommandResult {
    let Reports {
        device,
        settings: report,
        status,
        ..
    } = open(Access(serial))?;
    let settings = Settings::from_report(&report).map_err(refused)?;

    // i18n: printed by coldplatectl; {0} is a device file such as /dev/hidraw3
    let mut text = trf("aquaero on {0}", &[&device.path().display()]);
    text.push('\n');
    let mut not_writable: Option<String> = None;
    match status
        .as_deref()
        .ok_or(DeviceError::NoStatus)
        .and_then(|report| Status::from_report(report).map_err(DeviceError::from))
    {
        Ok(status) => {
            writeln!(text, "{}", model_line(&status))?;
            if let Err(error) = status.writable_model() {
                not_writable = Some(error.to_string());
            }
        }
        Err(error) => not_writable = Some(error.to_string()),
    }
    let controls = settings.controls().map(|bank| bank.outputs);
    for index in 0..OUTPUT_COUNT {
        writeln!(text, "{}", output_line(&settings, index))?;
        if let Some(controls) = &controls {
            let control = &controls[index];
            writeln!(text, "  {}", control_line(control))?;
            let flags = settings.flags(index).unwrap_or_default();
            let boost = if flags & FLAG_START_BOOST != 0 {
                trf(
                    "{0} % for {1} s",
                    &[
                        &(f64::from(control.boost_power) / 100.0),
                        &control.boost_seconds,
                    ],
                )
            } else {
                tr("off")
            };
            let fuse = if flags & FLAG_FUSE != 0 {
                trf("{0} mA", &[&control.fuse_ma])
            } else {
                tr("off")
            };
            let limits = trf(
                "speed limits {0} to {1} rpm, start boost {2}, fuse {3}",
                &[&control.min_rpm, &control.max_rpm, &boost, &fuse],
            );
            writeln!(text, "  {limits}")?;
            if let Some(line) = controller_source(control.controller) {
                writeln!(text, "  {line}")?;
            }
        }
    }
    if let Some(controls) = &controls {
        for group in aquaero::shared_controllers(controls) {
            let outputs: Vec<String> = group.iter().map(|i| format!("output{}", i + 1)).collect();
            let id = format!("{:#06x}", controls[group[0]].id);
            // i18n: printed by coldplatectl; {0} is a list of outputs such as "output3, output4", {1} a controller's id such as 0x005e
            let line = trf(
                "{0} follow the same controller ({1}): a change to it moves each of them.",
                &[&outputs.join(", "), &id],
            );
            writeln!(text, "{line}")?;
        }
    }
    let open: Vec<String> = settings
        .open_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // i18n: printed by coldplatectl; {0} is four bytes in hexadecimal such as "00 00 1a 2b"
    let line = trf(
        "Settings bytes 0x03 to 0x06: {0}. Most likely the time of the last save from the manufacturer's software, in seconds since 2009-01-01.",
        &[&open.join(" ")],
    );
    writeln!(text, "{line}")?;
    let descriptor = device.report_descriptor().unwrap_or_default();
    if let Err(error) = aquaero::check_writable(&descriptor) {
        not_writable.get_or_insert(error.to_string());
    }
    if let Some(reason) = not_writable {
        // i18n: printed by coldplatectl; {0} is the reason, which starts with a small letter
        let line = trf(
            "Not writable: {0}. `coldplatectl aquaero set` refuses to write to it.",
            &[&reason],
        );
        writeln!(text, "{line}")?;
    }
    print(&text)
}

fn assigned_outputs(bank: &aquaero::Controls, follows: impl Fn(Controller) -> bool) -> String {
    let slots: Vec<usize> = (1..)
        .zip(
            bank.outputs
                .iter()
                .map(|output| output.controller)
                .chain(bank.aquabus),
        )
        .filter(|&(_, controller)| follows(controller))
        .map(|(slot, _)| slot)
        .collect();
    slot_outputs(&slots)
}

fn slot_outputs(slots: &[usize]) -> String {
    let numbers = |local: bool| {
        slots
            .iter()
            .filter(|&&slot| (slot <= OUTPUT_COUNT) == local)
            .map(usize::to_string)
            .collect::<Vec<_>>()
    };
    let local = numbers(true);
    let local = if local.is_empty() {
        tr("No local outputs")
    } else {
        // i18n: {0} lists the aquaero's own outputs, such as "1, 3"
        trf("Local outputs: {0}", &[&local.join(", ")])
    };
    let bus = numbers(false);
    if bus.is_empty() {
        local
    } else {
        // i18n: {0} lists aquabus fan slots, such as "5, 6, 7"
        let bus = trf("aquabus slots: {0}", &[&bus.join(", ")]);
        format!("{local}  {bus}")
    }
}

fn controller_name(controller: Controller) -> Option<String> {
    match controller {
        Controller::Pid { number, .. } => Some(trf("PID {0}", &[&number])),
        Controller::TwoPoint { number, .. } => Some(trf("Two-point {0}", &[&number])),
        Controller::Curve { number, .. } => Some(trf("Curve {0}", &[&number])),
        _ => None,
    }
}

fn controllers(serial: Option<&str>) -> CommandResult {
    let Reports {
        device,
        settings: report,
        ..
    } = open(Access(serial))?;
    let settings = Settings::from_report(&report)?;
    let bank = settings
        .controls()
        .ok_or_else(|| tr("Coldplate does not recognise this aquaero settings layout."))?;
    let temperature = |value: Option<i16>| {
        value.map_or_else(
            || tr("Unavailable"),
            |raw| format!("{:.2} °C", f64::from(raw) / 100.0),
        )
    };
    let power = |raw: u16| {
        if raw > 10_000 {
            trf("Unknown ({0})", &[&format!("{raw:#06x}")])
        } else {
            format!("{:.2} %", f64::from(raw) / 100.0)
        }
    };

    let mut text = trf("aquaero on {0}", &[&device.path().display()]);
    let note = tr("Stored aquabus assignments do not show whether fans are connected.");
    writeln!(text, "\n{note}")?;
    for (i, controller) in bank.aquabus.iter().enumerate() {
        let status = match controller {
            Controller::None => tr("Unassigned (0xffff)"),
            Controller::Unknown(id) => trf("Unknown controller ({0})", &[&format!("{id:#06x}")]),
            _ => continue,
        };
        let slot = OUTPUT_COUNT + i + 1;
        let line = trf("aquabus slot {0}: {1}", &[&slot, &status]);
        writeln!(text, "{line}")?;
    }
    for (i, curve) in bank.curves.iter().enumerate() {
        let n = i + 1;
        let outputs = assigned_outputs(
            &bank,
            |c| matches!(c, Controller::Curve { number, .. } if usize::from(number) == n),
        );
        let name = trf("Curve {0}", &[&n]);
        let source = source_name(curve.source);
        let start = trf("Start {0}", &[&temperature(curve.start)]);
        writeln!(text, "\n{name}  {source}  {start}  {outputs}")?;
        for (j, point) in curve.points.iter().enumerate() {
            let label = trf("Point {0}", &[&(j + 1)]);
            let degrees = temperature(point.temperature);
            let output = power(point.power);
            writeln!(text, "  {label:<9}  {degrees:>10}  {output:>8}")?;
        }
    }
    text.push('\n');
    for (i, pid) in bank.targets.iter().enumerate() {
        let n = i + 1;
        let outputs = assigned_outputs(
            &bank,
            |c| matches!(c, Controller::Pid { number, .. } if usize::from(number) == n),
        );
        let name = trf("PID {0}", &[&n]);
        let source = source_name(pid.source);
        let target = trf("Target {0}", &[&temperature(pid.target)]);
        writeln!(text, "{name}  {source}  {target}  {outputs}")?;
    }
    text.push('\n');
    for (i, &raw) in bank.two_point.iter().enumerate() {
        let n = i + 1;
        let outputs = assigned_outputs(
            &bank,
            |c| matches!(c, Controller::TwoPoint { number, .. } if usize::from(number) == n),
        );
        let name = trf("Two-point {0}", &[&n]);
        writeln!(text, "{name}  {}  {outputs}", source_name(raw))?;
    }
    text.push('\n');
    for (i, &raw) in bank.presets.iter().enumerate() {
        let n = i + 1;
        let outputs = assigned_outputs(
            &bank,
            |c| matches!(c, Controller::Preset { number, .. } if usize::from(number) == n),
        );
        let name = trf("Preset {0}", &[&n]);
        writeln!(text, "{name:<9}  {:>8}  {outputs}", power(raw))?;
    }
    text.push('\n');
    let users = bank.software_users();
    for (i, (sensor, reach)) in bank.software.iter().zip(&users).enumerate() {
        let name = trf("Software sensor {0}", &[&(i + 1)]);
        let state = software_state_name(sensor.state);
        let fallback = trf("Fallback {0}", &[&temperature(sensor.fallback)]);
        let timeout = trf("Timeout {0} s", &[&sensor.timeout]);
        writeln!(text, "{name}  {state}  {fallback}  {timeout}")?;
        let names: Vec<String> = reach
            .virtual_sensors
            .iter()
            .map(|n| trf("Virtual sensor {0}", &[n]))
            .chain(
                reach
                    .controllers
                    .iter()
                    .copied()
                    .filter_map(controller_name),
            )
            .collect();
        let line = if names.is_empty() {
            // i18n: printed by coldplatectl aquaero controllers under a software sensor
            tr("No known virtual sensor or controller reads this sensor")
        } else {
            // i18n: printed by coldplatectl aquaero controllers under a software sensor; {0} lists virtual sensors and controllers, such as "Virtual sensor 1, PID 1"; {1} lists outputs, such as "Local outputs: 3"
            trf(
                "Read by {0}  {1}",
                &[&names.join(", "), &slot_outputs(&reach.slots)],
            )
        };
        writeln!(text, "  {line}")?;
    }
    if users.iter().any(|sensor| sensor.unclear) {
        let note = tr(
            "The list is incomplete. Coldplate could not identify every sensor source or fan assignment.",
        );
        writeln!(text, "{note}")?;
    }
    let note = tr(
        "Coldplate cannot tell whether aquabus pumps, alarms, LED channels, the relay or power outputs use these sensors.",
    );
    writeln!(text, "{note}")?;
    print(&text)
}

fn model_line(status: &Status) -> String {
    let model = status.model().map_or_else(
        // i18n: printed by coldplatectl; {0} is a number such as 5600
        || trf("unknown hardware version {0}", &[&status.hardware]),
        |model| model.name().to_string(),
    );
    // i18n: printed by coldplatectl; {0} is the model such as "aquaero 6", {1} and {2} are version numbers
    let line = trf(
        "{0}, firmware {1}, structure version {2}",
        &[&model, &status.firmware, &status.structure],
    );
    format!(
        "{line}{}",
        firmware_note(&versions::AQUAERO, status.firmware)
    )
}

type TemperatureLine = fn(usize, &str) -> String;

fn status(serial: Option<&str>) -> CommandResult {
    let access = Access(serial);
    let (mut device, found) = access.connect()?;
    let report = device.read_status_report(STATUS_TIMEOUT).map_err(|error| {
        // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason
        trf(
            "{0} did not give report 0x01: {1}",
            &[&device.path().display(), &error],
        )
    })?;
    access.check(&found)?;
    let readings = Readings::from_report(&report)?;
    let centi = |raw: f64| format!("{:.2}", raw / 100.0);

    // i18n: printed by coldplatectl; {0} is a device file such as /dev/hidraw3
    let mut text = trf("aquaero on {0}", &[&device.path().display()]);
    text.push('\n');
    writeln!(text, "{}", model_line(&readings.status))?;
    let temperatures: [(&[Option<i16>], TemperatureLine); 6] = [
        (&readings.temperatures, |number, value| {
            // i18n: printed by coldplatectl aquaero status; {0} is the input's number, {1} a temperature such as 21.67
            trf("Temperature input {0}: {1} °C", &[&number, &value])
        }),
        (&readings.expansion_temperatures, |number, value| {
            // i18n: printed by coldplatectl aquaero status; {0} is a sensor number from 9 to 16, {1} a temperature such as 28.81
            trf(
                "Expansion temperature sensor {0}: {1} °C",
                &[&(number + 8), &value],
            )
        }),
        (&readings.software_sensors, |number, value| {
            // i18n: printed by coldplatectl aquaero status; a software sensor holds a value the computer sends; {0} is its number, {1} a temperature such as 50.00
            trf("Software sensor {0}: {1} °C", &[&number, &value])
        }),
        (&readings.virtual_sensors, |number, value| {
            // i18n: printed by coldplatectl aquaero status; a virtual sensor is a value the aquaero calculates from other sensors; {0} is its number, {1} a temperature such as 43.80
            trf("Virtual sensor {0}: {1} °C", &[&number, &value])
        }),
        (&readings.aquabus_sensors, |number, value| {
            // i18n: printed by coldplatectl aquaero status; aquabus is the name of a connection between devices; {0} is the sensor's number, {1} a temperature such as 27.50
            trf("Aquabus sensor {0}: {1} °C", &[&number, &value])
        }),
        (&readings.amplifiers, |number, value| {
            // i18n: printed by coldplatectl aquaero status; {0} is the slot's number, {1} a temperature such as 22.11
            trf("Fan amplifier temperature {0}: {1} °C", &[&number, &value])
        }),
    ];
    for (values, line) in temperatures {
        for (index, value) in values.iter().enumerate() {
            if let Some(value) = value {
                let value = centi(f64::from(*value));
                writeln!(text, "{}", line(index + 1, &value))?;
            }
        }
    }
    for (index, value) in readings.flows.iter().enumerate() {
        if let Some(value) = value {
            // i18n: printed by coldplatectl aquaero status; {0} is the flow's number, {1} a flow such as 26.3, {2} the same in tenths, such as 263
            let line = trf(
                "Flow {0}: {1} l/h ({2} dL/h)",
                &[
                    &(index + 1),
                    &format!("{:.1}", f64::from(*value) / 10.0),
                    value,
                ],
            );
            writeln!(text, "{line}")?;
        }
    }
    for (index, fan) in readings.fans.iter().enumerate() {
        if let Some(fan) = fan {
            // i18n: printed by coldplatectl aquaero status; {0} is the fan's number, then its speed, output in %, voltage, current and power, such as 741, 38.32, 4.51, 0.232 and 1.04
            let line = trf(
                "Fan {0}: {1} rpm, output {2} %, {3} V, {4} A, {5} W",
                &[
                    &(index + 1),
                    &fan.rpm,
                    &centi(f64::from(fan.power_centipercent)),
                    &centi(f64::from(fan.voltage_centivolts)),
                    &format!("{:.3}", f64::from(fan.current_milliamps) / 1000.0),
                    &centi(f64::from(fan.power_centiwatts)),
                ],
            );
            writeln!(text, "{line}")?;
        }
    }
    for (index, pump) in readings.pumps.iter().enumerate() {
        let mut values = Vec::new();
        if let Some(rpm) = pump.rpm {
            values.push(format!("{rpm} rpm"));
        }
        if let Some(voltage) = pump.voltage_centivolts {
            values.push(format!("{} V", centi(f64::from(voltage))));
        }
        if let Some(current) = pump.current_milliamps {
            values.push(format!("{current} mA"));
        }
        if !values.is_empty() {
            // i18n: printed by coldplatectl aquaero status; {0} is the slot number, {1} the available readings such as 3140 rpm, 12.01 V, 583 mA
            let line = trf("Aquabus pump {0}: {1}", &[&(index + 1), &values.join(", ")]);
            writeln!(text, "{line}")?;
        }
    }
    // i18n: heading for unscaled aquaero output values in coldplatectl
    writeln!(text, "{}", tr("Raw output readings"))?;
    for (index, value) in readings.led_channels.iter().enumerate() {
        // i18n: printed by coldplatectl aquaero status. {0} is the channel number and {1} its raw value
        let line = trf("LED channel {0}: {1}", &[&(index + 1), value]);
        writeln!(text, "{line}")?;
    }
    // i18n: printed by coldplatectl aquaero status. {0} is the raw relay value
    let line = trf("Relay: {0}", &[&readings.relay]);
    writeln!(text, "{line}")?;
    for (index, value) in readings.power_outputs.iter().enumerate() {
        // i18n: printed by coldplatectl aquaero status. {0} is the output number and {1} its raw value
        let line = trf("Power output {0}: {1}", &[&(index + 1), value]);
        writeln!(text, "{line}")?;
    }
    print(&text)
}

fn output_line(settings: &Settings, index: usize) -> String {
    let byte = format!("{:#04x}", settings.mode_byte(index).unwrap_or_default());
    let mut line = format!("output{} = ", index + 1);
    match (settings.mode(index), settings.regulates_speed(index)) {
        (Ok(mode), Ok(speed)) => {
            let regulates = if speed {
                // i18n: printed by coldplatectl after an output's mode byte
                tr("regulates speed")
            } else {
                // i18n: printed by coldplatectl after an output's mode byte
                tr("regulates power")
            };
            // i18n: printed by coldplatectl after "output1 = pwm"; {0} is a byte such as 0x02, {1} "regulates speed" or "regulates power"
            let detail = trf("mode byte {0}, {1}", &[&byte, &regulates]);
            let _ = write!(line, "{} ({detail})", mode.key());
        }
        // i18n: printed by coldplatectl after "output1 = "; {0} is a byte such as 0x05
        _ => line.push_str(&trf("unknown ({0})", &[&byte])),
    }
    let flags = settings.flags(index).unwrap_or_default();
    let mut names: Vec<String> = [
        // i18n: an aquaero output's flag, printed by coldplatectl
        (FLAG_HOLD_MINIMUM_POWER, tr("hold minimum power")),
        // i18n: an aquaero output's flag, printed by coldplatectl
        (FLAG_FUSE, tr("fuse")),
        // i18n: an aquaero output's flag, printed by coldplatectl
        (FLAG_START_BOOST, tr("start boost")),
    ]
    .into_iter()
    .filter(|(flag, _)| flags & flag != 0)
    .map(|(_, name)| name)
    .collect();
    let others = flags & !(FLAG_HOLD_MINIMUM_POWER | FLAG_FUSE | FLAG_START_BOOST);
    if others != 0 {
        // i18n: printed by coldplatectl among an output's flags; {0} is a byte such as 0x80
        names.push(trf("other bits {0}", &[&format!("{others:#04x}")]));
    }
    line.push_str("; ");
    line.push_str(&if names.is_empty() {
        // i18n: printed by coldplatectl after an output's mode; {0} is a byte such as 0x00
        trf("flags {0}: none", &[&format!("{flags:#04x}")])
    } else {
        // i18n: printed by coldplatectl after an output's mode; {0} is a byte such as 0x05, {1} a list such as "hold minimum power, start boost"
        trf(
            "flags {0}: {1}",
            &[&format!("{flags:#04x}"), &names.join(", ")],
        )
    });
    line
}

fn controller_source(controller: Controller) -> Option<String> {
    let (source, detail) = match controller {
        Controller::Pid { source, target, .. } => (
            source,
            target.map(|v| trf("target {0} °C", &[&(f64::from(v) / 100.0)])),
        ),
        Controller::Curve { source, start, .. } => (
            source,
            start.map(|v| trf("start at {0} °C", &[&(f64::from(v) / 100.0)])),
        ),
        Controller::TwoPoint { source, .. } => (source, None),
        _ => return None,
    };
    let name = source_name(source);
    Some(match detail {
        Some(setting) => trf("source: {0}, {1}", &[&name, &setting]),
        None => trf("source: {0}", &[&name]),
    })
}

fn control_line(control: &OutputControl) -> String {
    let percent = |hundredths: u16| f64::from(hundredths) / 100.0;
    let id = format!("{:#06x}", control.id);
    let controller = match control.controller {
        // i18n: printed by coldplatectl after "controller:"; {0} is a preset's number from 1 to 32, {1} its id such as 0x005c, {2} a percentage
        Controller::Preset { number, hundredths } => trf(
            "preset {0} ({1}), set to {2} %",
            &[&number, &id, &percent(hundredths)],
        ),
        // i18n: printed by coldplatectl after "controller:"; {0} is a PID controller's number from 1 to 8, {1} its id such as 0x0040
        Controller::Pid { number, .. } => trf("PID controller {0} ({1})", &[&number, &id]),
        Controller::TwoPoint { number, .. } => {
            // i18n: printed by coldplatectl after "controller:"; {0} is a two-point controller's number from 1 to 16, {1} its id such as 0x0048
            trf("two-point controller {0} ({1})", &[&number, &id])
        }
        // i18n: printed by coldplatectl after "controller:"; {0} is a curve controller's number from 1 to 4, {1} its id such as 0x0058
        Controller::Curve { number, .. } => trf("curve controller {0} ({1})", &[&number, &id]),
        // i18n: printed by coldplatectl after "controller:" for an output that follows no controller; the aquaero is reported to run such an output at 100 %
        Controller::None => tr("none: runs at 100 % (reported)"),
        // i18n: printed by coldplatectl after "controller:"; {0} is an id such as 0x0012
        Controller::Unknown(_) => trf("unknown id {0}", &[&id]),
    };
    // i18n: printed by coldplatectl under an aquaero output; {0} and {1} are percentages, {2} the controller, such as "preset 1 (0x005c), set to 38 %"
    trf(
        "min power {0} %, max power {1} %; controller: {2}",
        &[
            &percent(control.min_power),
            &percent(control.max_power),
            &controller,
        ],
    )
}

fn dump(serial: Option<&str>) -> CommandResult {
    let Reports {
        device,
        found,
        status,
        mut settings,
    } = open(Access(serial))?;
    let serial = crate::serial_bytes(&found.serial).ok_or_else(|| {
        // i18n: error of coldplatectl aquaero dump
        tr("cannot tell the aquaero's serial number, so its reports are not printed")
    })?;

    // i18n: printed by coldplatectl; {0} is a device file such as /dev/hidraw3
    let mut text = trf("aquaero on {0}", &[&device.path().display()]);
    text.push('\n');
    match status.ok_or(DeviceError::NoStatus) {
        Ok(mut status) => {
            crate::without_serial(&mut status, false, Some(serial));
            // i18n: printed by coldplatectl
            let line = trn(
                "Status report 0x01, {n} byte:",
                "Status report 0x01, {n} bytes:",
                status.len(),
                &[],
            );
            writeln!(text, "{line}")?;
            text.push_str(&numbered_hex(&status));
        }
        Err(error) => {
            // i18n: printed by coldplatectl; {0} is the reason
            let line = trf("Status report 0x01: cannot be read ({0})", &[&error]);
            writeln!(text, "{line}")?;
        }
    }
    crate::without_serial(&mut settings, false, Some(serial));
    // i18n: printed by coldplatectl
    let line = trn(
        "Settings report 0x0b, {n} byte:",
        "Settings report 0x0b, {n} bytes:",
        settings.len(),
        &[],
    );
    writeln!(text, "{line}")?;
    text.push_str(&numbered_hex(&settings));
    print(&text)
}

fn numbered_hex(bytes: &[u8]) -> String {
    let mut text = String::new();
    for (line, chunk) in bytes.chunks(16).enumerate() {
        let _ = write!(text, "{:04x} ", line * 16);
        for byte in chunk {
            let _ = write!(text, " {byte:02x}");
        }
        text.push('\n');
    }
    text
}
