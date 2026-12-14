use std::error::Error;
use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::aquaero::{Aquaero, Error as DeviceError, status_interface, unique_status};
use coldplate_device::hidraw::{self, Found};
use coldplate_i18n::{tr, trf, trn};
use coldplate_ipc::aquaero::{PointField, software_state_name, source_name};
use coldplate_ipc::package;
use coldplate_proto::aquaero::{
    self, Controller, FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, FanSpeed, OUTPUT_COUNT,
    OutputControl, OutputMode, Readings, Settings, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::versions;

use crate::before_write::{Monitoring, open_refused};
use crate::{
    CommandResult, DriverPwm, Keep, STATUS_TIMEOUT, before_write_notice, firmware_note,
    keep_before_write, listen, print,
};

mod edits;

const SHOWN_OFFSETS: usize = 16;

#[derive(clap::Args)]
pub struct CurvePoint<const FIRST: i64, const LAST: i64> {
    #[arg(
        long,
        value_name = "NUMBER",
        help = "USB serial number from Device Details"
    )]
    serial: String,
    #[arg(value_parser = clap::value_parser!(u16).range(1..=4), help = "Curve number from 1 to 4")]
    curve: u16,
    #[arg(value_parser = clap::value_parser!(u16).range(FIRST..=LAST), help = if LAST == 16 {
        "Point number from 2 to 16. Point 16 requires 100 % output and service protocol 39"
    } else {
        "Point number from 1 to 15. Point 16's output stays fixed. Point 1 requires service protocol 52"
    })]
    point: u16,
}

#[derive(clap::Args)]
pub struct Reader {
    #[arg(
        long,
        value_name = "NUMBER",
        help = "USB serial number from Device Details. Required when several aquaeros are connected"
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
        about = "Move one local fan from a preset it uses alone to an unused preset. Requires Coldplate service protocol 40"
    )]
    AssignPreset {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details"
        )]
        serial: String,
        #[arg(value_parser = clap::value_parser!(u8).range(1..=4), help = "Local fan output from 1 to 4")]
        output: u8,
        #[arg(
            value_name = "PRESET|previous",
            help = "Destination preset from 1 to 32, or previous to undo the last assignment"
        )]
        preset: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fan",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm only this fan uses either preset, no pump, and the new power is safe"
        )]
        confirm_fan: bool,
    },
    #[command(
        about = "Move one local fan between presets when another local fan uses either. Requires Coldplate service protocol 41"
    )]
    AssignSharedPreset {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details"
        )]
        serial: String,
        #[arg(value_parser = clap::value_parser!(u8).range(1..=4), help = "Local fan output from 1 to 4")]
        output: u8,
        #[arg(
            value_name = "PRESET|previous",
            help = "Destination preset from 1 to 32, or previous to undo the last assignment"
        )]
        preset: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fans",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm only the listed fans use these presets, no pump, and both powers are safe"
        )]
        confirm_fans: bool,
    },
    #[command(about = "Review a preset used by one local fan. Requires the Coldplate service")]
    Preset {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details"
        )]
        serial: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..=32), help = "Preset number from 1 to 32")]
        preset: u16,
        #[arg(
            value_name = "PERCENT|previous",
            help = "Power from 0.01 to 100 %, or previous to undo the last change"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fan",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this preset controls only this fan, no pump, and the value is safe"
        )]
        confirm_fan: bool,
    },
    #[command(
        about = "Review a shared preset used only by two to four local fans. Requires the Coldplate service"
    )]
    SharedPreset {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details"
        )]
        serial: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..=32), help = "Preset number from 1 to 32")]
        preset: u16,
        #[arg(
            value_name = "PERCENT|previous",
            help = "Power from 0.01 to 100 %, or previous to undo the last change"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fans",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm only the listed fans use this preset, no pump, and the power is safe for all of them"
        )]
        confirm_fans: bool,
    },
    #[command(
        about = "Review the target of a PID controller on one local temperature input and one local fan. Requires the Coldplate service"
    )]
    Target {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details"
        )]
        serial: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..=8), help = "PID controller number from 1 to 8")]
        pid: u16,
        #[arg(
            value_name = "CELSIUS|previous",
            help = "Coldplate accepts 1 to 80 °C with up to two decimal places (point or comma), or previous to undo the last change"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fan",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this PID controls only this fan, no pump or other load, and the target is safe"
        )]
        confirm_fan: bool,
    },
    #[command(
        about = "Review the target of a PID controller on one local temperature input and two to four local fans. Requires the Coldplate service"
    )]
    SharedTarget {
        #[arg(
            long,
            value_name = "NUMBER",
            help = "USB serial number from Device Details"
        )]
        serial: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..=8), help = "PID controller number from 1 to 8")]
        pid: u16,
        #[arg(
            value_name = "CELSIUS|previous",
            help = "Coldplate accepts 1 to 80 °C with up to two decimal places (point or comma), or previous to undo the last change"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fans",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this PID controls only the listed fans, no pump or other load, and the target is safe for every fan"
        )]
        confirm_fans: bool,
    },
    #[command(
        about = "Review one curve point's power for one local temperature input and one local fan. Requires the Coldplate service"
    )]
    Point {
        #[command(flatten)]
        selection: CurvePoint<1, 15>,
        #[arg(
            value_name = "PERCENT|previous",
            help = "Controller output from 0.01 to 100 % with up to two decimal places, or previous if the last point change was this power. Stay within the neighbouring values"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fan",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this curve controls only this fan, no pump or other load, and the power is safe"
        )]
        confirm_fan: bool,
    },
    #[command(
        about = "Review one curve point's temperature for one local temperature input and one local fan. Requires the Coldplate service"
    )]
    PointTemperature {
        #[command(flatten)]
        selection: CurvePoint<2, 16>,
        #[arg(
            value_name = "CELSIUS|previous",
            help = "Temperature from 20 to 100 °C with up to two decimal places (point or comma), or previous if the last point change was this temperature. Stay at least 0.40 °C from each neighbour and on the same side of Start. Point 16 must stay above Start and at or above 28 °C"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fan",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this curve controls only this fan, no pump or other load, and the temperature is safe"
        )]
        confirm_fan: bool,
    },
    #[command(
        about = "Review one curve point's power for one local temperature input and two to four local fans. Requires the Coldplate service"
    )]
    SharedPoint {
        #[command(flatten)]
        selection: CurvePoint<1, 15>,
        #[arg(
            value_name = "PERCENT|previous",
            help = "Controller output from 0.01 to 100 % with up to two decimal places, or previous if the last point change was this power. Stay within the neighbouring values"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fans",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this curve controls only the listed fans, no pump or other load, and the power is safe for every fan"
        )]
        confirm_fans: bool,
    },
    #[command(
        about = "Review one curve point's temperature for one local temperature input and two to four local fans. Requires the Coldplate service"
    )]
    SharedPointTemperature {
        #[command(flatten)]
        selection: CurvePoint<2, 16>,
        #[arg(
            value_name = "CELSIUS|previous",
            help = "Temperature from 20 to 100 °C with up to two decimal places (point or comma), or previous if the last point change was this temperature. Stay at least 0.40 °C from each neighbour and on the same side of Start. Point 16 must stay above Start and at or above 28 °C"
        )]
        value: String,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fans",
            help = "Apply the reviewed change without sending a save command"
        )]
        apply: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm this curve controls only the listed fans, no pump or other load, and the temperature is safe for every fan"
        )]
        confirm_fans: bool,
    },
    #[command(
        about = "Print the status and settings reports of the connected aquaero as hex, each line with its offset, and the serial number set to zero. Only reads"
    )]
    Dump(Reader),
    #[command(
        about = "Switch outputs between PWM and DC, for example: output1=pwm output2=dc. The aquaero 5 can drive only output4 with PWM"
    )]
    Set {
        #[arg(required = true, value_name = "OUTPUTn=pwm|dc")]
        changes: Vec<String>,
        #[arg(
            long,
            help = "Allow switching an output to DC. A pump or fan that needs a PWM signal can stop in DC mode"
        )]
        force: bool,
        #[arg(
            long,
            help = "Do not send report 0x06 after the write. Whether the aquaero keeps the change through a power-off is then not known"
        )]
        no_save: bool,
        #[arg(
            long,
            help = "Write without first keeping a copy of the settings read from the device in Coldplate's folder"
        )]
        no_keep: bool,
    },
    #[command(
        about = "Ask the aquaero to hold an output at a speed, or give it back to its own control with \"auto\". On firmware 2104 it changed no output in a test. Whether a hold lasts after a restart or power loss is not known"
    )]
    Speed {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=4))]
        output: u8,
        #[arg(value_name = "PERCENT|auto")]
        value: String,
        #[arg(
            long,
            help = "Allow values below 100 %. An output may drive a pump, which a low value can slow or stop"
        )]
        force: bool,
        #[arg(
            long,
            help = "Send the command, which Coldplate knows only from pyaquaero and has no recording of. Needed for every value, auto included"
        )]
        unrecorded: bool,
    },
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status(reader) => status(reader.serial.as_deref()),
        Command::Get(reader) => get(reader.serial.as_deref()),
        Command::Controllers(reader) => controllers(reader.serial.as_deref()),
        Command::AssignPreset {
            serial,
            output,
            preset,
            apply,
            confirm_fan,
        } => edits::assign_preset(&serial, output, &preset, apply.as_deref(), confirm_fan),
        Command::AssignSharedPreset {
            serial,
            output,
            preset,
            apply,
            confirm_fans,
        } => edits::assign_shared_preset(&serial, output, &preset, apply.as_deref(), confirm_fans),
        Command::Preset {
            serial,
            preset,
            value,
            apply,
            confirm_fan,
        } => edits::preset(&serial, preset, &value, apply.as_deref(), confirm_fan),
        Command::SharedPreset {
            serial,
            preset,
            value,
            apply,
            confirm_fans,
        } => edits::shared_preset(&serial, preset, &value, apply.as_deref(), confirm_fans),
        Command::Target {
            serial,
            pid,
            value,
            apply,
            confirm_fan,
        } => edits::target(&serial, pid, &value, apply.as_deref(), confirm_fan),
        Command::SharedTarget {
            serial,
            pid,
            value,
            apply,
            confirm_fans,
        } => edits::shared_target(&serial, pid, &value, apply.as_deref(), confirm_fans),
        Command::Point {
            selection,
            value,
            apply,
            confirm_fan,
        } => edits::point(
            selection,
            PointField::Output,
            &value,
            apply.as_deref(),
            confirm_fan,
        ),
        Command::PointTemperature {
            selection,
            value,
            apply,
            confirm_fan,
        } => edits::point(
            selection,
            PointField::Temperature,
            &value,
            apply.as_deref(),
            confirm_fan,
        ),
        Command::SharedPoint {
            selection,
            value,
            apply,
            confirm_fans,
        } => edits::shared_point(
            selection,
            PointField::Output,
            &value,
            apply.as_deref(),
            confirm_fans,
        ),
        Command::SharedPointTemperature {
            selection,
            value,
            apply,
            confirm_fans,
        } => edits::shared_point(
            selection,
            PointField::Temperature,
            &value,
            apply.as_deref(),
            confirm_fans,
        ),
        Command::Dump(reader) => dump(reader.serial.as_deref()),
        Command::Set {
            changes,
            force,
            no_save,
            no_keep,
        } => set(&changes, force, !no_save, Keep::unless(no_keep)),
        Command::Speed {
            output,
            value,
            force,
            unrecorded,
        } => speed(output, &value, force, unrecorded),
    }
}

#[derive(Clone, Copy)]
enum Access<'a> {
    ReadOnly(Option<&'a str>),
    ReadWrite,
}

impl Access<'_> {
    fn select(self, nodes: &[Found]) -> Result<&Found, String> {
        let serial = match self {
            Self::ReadOnly(serial) => serial,
            Self::ReadWrite => None,
        };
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
            return Err(match self {
                // i18n: --serial NUMBER is a command option.
                Self::ReadOnly(None) => tr(
                    "Several aquaeros are connected. Add --serial NUMBER after the command. Device Details shows the USB serial number.",
                ),
                Self::ReadOnly(Some(_)) => tr("Several aquaeros have that USB serial number."),
                Self::ReadWrite => tr(
                    "This direct change needs exactly one connected aquaero. Nothing was written.",
                ),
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
                tr("The selected aquaero changed. Check Device Details and try again.").into(),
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
        let warning = match self {
            Self::ReadOnly(_) => listen::refuse_firmware_1(&HEARD, look)?,
            Self::ReadWrite => listen::refuse_before_change(&HEARD, look)?,
        };
        if let Some(warning) = warning {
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
        let device = match self {
            Self::ReadOnly(_) => Aquaero::open_read_only(node),
            Self::ReadWrite => Aquaero::open_read_write(node),
        }
        .map_err(|error| open_refused(node, &error, Monitoring::Aquaero))?;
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
    // i18n: {0} is the reason, {1} is the link to the device report instructions
    trf(
        "{0}. Nothing was written. To share a device report, use the collector at {1}",
        &[
            &error,
            &"https://github.com/sknowledge1/Coldplate/issues/68",
        ],
    )
    .into()
}

fn may_write() -> CommandResult {
    if let Some(look) = package::Look::read()
        && !look.standing().may_drive()
    {
        return Err(crate::only_reads(&look).into());
    }
    Ok(())
}

fn get(serial: Option<&str>) -> CommandResult {
    let Reports {
        device,
        settings: report,
        status,
        ..
    } = open(Access::ReadOnly(serial))?;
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
    } = open(Access::ReadOnly(serial))?;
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
    let access = Access::ReadOnly(serial);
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
    } = open(Access::ReadOnly(serial))?;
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

fn parse_changes(changes: &[String]) -> Result<Vec<(usize, OutputMode)>, Box<dyn Error>> {
    let mut wanted: Vec<(usize, OutputMode)> = Vec::new();
    for change in changes {
        let invalid = || {
            // i18n: error; {0} is what was typed; outputN=pwm and outputN=dc are typed as written
            trf(
                "{0} is not of the form outputN=pwm or outputN=dc",
                &[&change],
            )
        };
        let (key, value) = change.split_once('=').ok_or_else(invalid)?;
        let number = key.strip_prefix("output").unwrap_or("");
        let mistyped_output = key.to_ascii_lowercase().starts_with("output") && !key.contains('.');
        if !key.is_empty()
            && !mistyped_output
            && (number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()))
        {
            // i18n: {0} is a key such as preset3. Keep commands in backticks as written.
            return Err(trf(
                "{0} cannot be set. `aquaero set` only switches output1 to output4 between PWM and DC. Use `aquaero assign-preset`, `aquaero preset`, `aquaero target`, `aquaero point` or `aquaero point-temperature` to review a change for one local fan through the service. For several local fans, use `aquaero assign-shared-preset`, `aquaero shared-preset`, `aquaero shared-target`, `aquaero shared-point` or `aquaero shared-point-temperature`. Power limits, calibration and offsets are read-only. Nothing was written",
                &[&key],
            )
            .into());
        }
        let index = output_index(number).ok_or_else(|| {
            // i18n: error; {0} is what was typed; output1 and output4 are typed as written
            trf(
                "there is no {0}: the aquaero has output1 to output4",
                &[&key],
            )
        })?;
        let mode = OutputMode::from_key(value).ok_or_else(invalid)?;
        if wanted.iter().any(|&(other, _)| other == index) {
            // i18n: error; {0} is an output's name such as output2
            return Err(trf("{0} is given more than once", &[&key]).into());
        }
        wanted.push((index, mode));
    }
    Ok(wanted)
}

fn output_index(number: &str) -> Option<usize> {
    number
        .parse::<usize>()
        .ok()
        .filter(|number| (1..=OUTPUT_COUNT).contains(number))
        .map(|number| number - 1)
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
    // i18n: error; {0} is a list of outputs such as "output1, output3"
    Err(trf(
        "{0} would switch from PWM to DC. A pump or fan that needs a PWM signal can stop in DC mode. If nothing on it needs PWM, repeat with --force",
        &[&outputs.join(", ")],
    )
    .into())
}

fn set(changes: &[String], force: bool, save: bool, keep: Keep) -> CommandResult {
    let wanted = parse_changes(changes)?;
    print(&if save {
        // i18n: printed by coldplatectl before it writes; aquacontrol is the name of a program
        tr(
            "Not yet tested on real hardware: this writes an output's mode byte as 0x02 for PWM, or 0x00 for DC from PWM, as aquacontrol does. The save then goes out on report 0x06, with the bytes the kernel driver sends.\n",
        )
    } else {
        // i18n: printed by coldplatectl before it writes with --no-save; aquacontrol is the name of a program
        tr(
            "Not yet tested on real hardware: this writes an output's mode byte as 0x02 for PWM, or 0x00 for DC from PWM, as aquacontrol does. Report 0x06 is not sent.\n",
        )
    })?;

    let Reports {
        mut device,
        found,
        settings: report,
        ..
    } = open(Access::ReadWrite)?;
    before_write_notice(device.path(), DriverPwm::Presets)?;
    device.check_writable().map_err(refused)?;
    let model = device
        .read_status(STATUS_TIMEOUT)
        .map_err(refused)?
        .writable_model()
        .map_err(refused)?;
    let before = Settings::from_report(&report).map_err(refused)?;
    let after = before.with_modes(&wanted, model).map_err(refused)?;
    let to_dc = switched_to_dc(&before, &after);
    dc_allowed(&to_dc, force)?;
    if after == before {
        // i18n: printed by coldplatectl
        return print(&format!("{}\n", tr("Nothing to change.")));
    }
    for index in &to_dc {
        // i18n: printed by coldplatectl; {0} is an output's number
        let warning = trf(
            "Warning: output{0} goes to DC; a pump or fan that needs PWM can stop.",
            &[&(index + 1)],
        );
        print(&format!("{warning}\n"))?;
    }
    Access::ReadWrite.check(&found)?;
    keep_before_write(keep, "aquaero", device.path(), before.as_report(), false)?;

    Access::ReadWrite.check(&found)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the aquaero output modes from aquaero set"
    )]
    let stored = device
        .write_settings(&after, save, STATUS_TIMEOUT)
        .map_err(|error| match error {
            DeviceError::NotSent(reason) => refused(reason),
            error => error.into(),
        })?;
    // i18n: printed by coldplatectl after a change to the aquaero
    let mut text = tr("Written and read back.");
    let others: Vec<usize> = after
        .as_report()
        .iter()
        .zip(stored.as_report())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(offset, _)| offset)
        .collect();
    if !others.is_empty() {
        text.push(' ');
        text.push_str(&other_bytes(&others));
    }
    text.push(' ');
    text.push_str(&if save {
        // i18n: printed by coldplatectl after a change
        tr(
            "Feature report 0x06 followed, as the kernel driver sends it. It most likely saves the settings, but whether the aquaero keeps them after a power loss is not known.",
        )
    } else {
        // i18n: printed by coldplatectl after a change made with --no-save
        tr(
            "Report 0x06 was not sent: whether the aquaero keeps the change through a power-off is not known.",
        )
    });
    text.push('\n');
    print(&text)
}

fn other_bytes(offsets: &[usize]) -> String {
    let mut listed: Vec<String> = offsets
        .iter()
        .take(SHOWN_OFFSETS)
        .map(|offset| format!("{offset:#05x}"))
        .collect();
    let more = offsets.len().saturating_sub(SHOWN_OFFSETS);
    if more > 0 {
        // i18n: printed by coldplatectl at the end of a list of offsets
        listed.push(trn("and {n} more", "and {n} more", more, &[]));
    }
    // i18n: printed by coldplatectl after a change; {n} is a count of bytes, {0} a list of offsets such as "0x0a1, 0x0b2"
    trn(
        "{n} other byte of the report read back differently, at {0}.",
        "{n} other bytes of the report read back differently, at {0}.",
        offsets.len(),
        &[&listed.join(", ")],
    )
}

fn parse_speed(value: &str) -> Option<FanSpeed> {
    if value.eq_ignore_ascii_case("auto") {
        return Some(FanSpeed::Auto);
    }
    FanSpeed::percent(value.trim_end_matches('%').trim().parse().ok()?)
}

fn speed_allowed(output: u8, speed: FanSpeed, force: bool, unrecorded: bool) -> CommandResult {
    if !unrecorded {
        // i18n: error; pyaquaero is the name of a program; --unrecorded is an option and stays as it is
        return Err(tr(
            "Coldplate knows the speed command only from pyaquaero and has no recording of it from an aquaero. Nothing was sent. To send it anyway, repeat with --unrecorded",
        )
        .into());
    }
    match speed {
        FanSpeed::Hundredths(value) if value < 10_000 && !force => {
            // i18n: error; {0} is an output's number
            Err(trf(
                "An aquaero output may drive a pump, and Coldplate cannot tell which. Below 100 %, output{0} could slow or stop it. Nothing was sent. If no pump is on output{0}, repeat with --force",
                &[&output],
            )
            .into())
        }
        _ => Ok(()),
    }
}

fn speed(output: u8, value: &str, force: bool, unrecorded: bool) -> CommandResult {
    let index = usize::from(output.saturating_sub(1));
    let speed = parse_speed(value).ok_or_else(|| {
        // i18n: error; {0} is what was typed; auto is typed as written
        trf(
            "{0} is neither a percentage from 0 to 100 nor auto",
            &[&value],
        )
    })?;
    speed_allowed(output, speed, force, unrecorded)?;
    may_write()?;
    // i18n: printed by coldplatectl before it writes; pyaquaero is the name of a program
    print(&tr(
        "Not seen working on real hardware: on an aquaero 6 PRO with firmware 2104, it changed no output. This sends the command pyaquaero sends, which its author used on an aquaero 6 XT. It goes out on report 0x06.\n",
    ))?;

    let Reports {
        mut device,
        found,
        settings: report,
        ..
    } = open(Access::ReadWrite)?;
    before_write_notice(device.path(), DriverPwm::Presets)?;
    if let Ok(settings) = Settings::from_report(&report) {
        if settings.regulates_speed(index) == Ok(true) {
            // i18n: printed by coldplatectl before it sends a speed; {0} is an output's number
            let note = trf(
                "output{0} regulates speed (mode byte 0x01). What the speed command does on such an output is not known.",
                &[&output],
            );
            print(&format!("{note}\n"))?;
        }
        if speed == FanSpeed::Hundredths(0) && settings.mode(index) == Ok(OutputMode::Pwm) {
            // i18n: printed by coldplatectl before it sends 0 %; {0} is an output's number
            let note = trf(
                "output{0} is in PWM mode (mode byte 0x02). At 0 % an aquaero is reported to switch off the output's 12 V supply: a fan powered from the output stops. A pump powered elsewhere keeps its power; what its PWM signal then reads is not known.",
                &[&output],
            );
            print(&format!("{note}\n"))?;
        }
    }
    Access::ReadWrite.check(&found)?;
    #[expect(clippy::disallowed_methods, reason = "the aquaero speed command")]
    device
        .set_speed(index, speed, STATUS_TIMEOUT)
        .map_err(refused)?;
    let text = match speed {
        // i18n: printed by coldplatectl; {0} is an output's number, {1} a percentage; the command in backticks stays as it is
        FanSpeed::Hundredths(value) => trf(
            "Sent the command to hold output{0} at {1} %. `coldplatectl aquaero status` shows whether the aquaero follows it, and `coldplatectl aquaero speed --unrecorded {0} auto` gives the output back. Whether a hold lasts after a restart or power loss is not known.",
            &[&output, &(f64::from(value) / 100.0)],
        ),
        // i18n: printed by coldplatectl; {0} is an output's number; the command in backticks stays as it is
        FanSpeed::Auto => trf(
            "Sent the command to give output{0} back to the aquaero's own settings. `coldplatectl aquaero status` shows whether it follows them.",
            &[&output],
        ),
    };
    print(&format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use coldplate_proto::aquaero::{Model, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    use super::*;

    #[test]
    fn direct_writes_require_running_firmware_on_the_open_aquaero() {
        let mut status = [0; aquaero::STATUS_MIN_LEN];
        status[0] = aquaero::STATUS_REPORT_ID;
        let access = Access::ReadWrite;
        assert!(access.check_firmware(None).is_err());
        for firmware in [0_u16, 1, 999, 2104] {
            status[aquaero::FIRMWARE_OFFSET..][..2].copy_from_slice(&firmware.to_be_bytes());
            assert_eq!(
                access.check_firmware(Some(&status)).is_ok(),
                firmware == 2104
            );
        }
        assert!(access.check_firmware(Some(&status[..100])).is_err());
    }

    #[test]
    fn a_direct_write_needs_one_aquaero_even_if_only_one_has_a_status_node() {
        let interface = |port: &str, number: u8| Found {
            product_id: USB_PRODUCT_ID,
            name: "aquaero".into(),
            serial: String::new(),
            driver: String::new(),
            node: (number == 2).then(|| "/dev/hidraw2".into()),
            hid: format!("{port}-{number}").into(),
            usb_interface: format!("{port}:1.{number}"),
        };
        let mut nodes = vec![interface("1-1", 0), interface("1-1", 2)];
        assert_eq!(Access::ReadWrite.select(&nodes), Ok(&nodes[1]));
        nodes.push(interface("1-2", 0));
        assert!(Access::ReadWrite.select(&nodes).is_err());
        nodes.reverse();
        assert!(Access::ReadWrite.select(&nodes).is_err());
    }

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
                Model::Aquaero6,
            )
            .unwrap();
        let wanted = parse_changes(&["output2=dc".into(), "output3=pwm".into()]).unwrap();

        let after = all_pwm.with_modes(&wanted, Model::Aquaero6).unwrap();
        assert_eq!(switched_to_dc(&all_pwm, &after), [1]);
        assert!(dc_allowed(&switched_to_dc(&all_pwm, &after), false).is_err());
    }

    #[test]
    fn a_speed_needs_unrecorded_and_below_100_percent_force() {
        assert!(speed_allowed(1, parse_speed("99.9").unwrap(), false, true).is_err());
        assert!(speed_allowed(1, parse_speed("100").unwrap(), false, true).is_ok());
        assert!(speed_allowed(1, parse_speed("100").unwrap(), true, false).is_err());
    }
}
