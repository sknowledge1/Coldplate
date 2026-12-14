use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coldplate_device::octo::{Error as DeviceError, Octo, OctoBulk};
use coldplate_i18n::trf;
use coldplate_proto::octo::{
    FIRST_STRIP_CHANNEL, Fan, Names, OVERRIDE_CHANNELS, Override, Settings, Status,
};
use coldplate_proto::versions::OCTO_OVERRIDE_FROM;

use crate::{
    Access, CommandResult, OctoGuard, Pumps, STATUS_TIMEOUT, engine_files, print,
    warn_octo_if_aquaero_present,
};

type Channels = [Override; OVERRIDE_CHANNELS];

#[derive(clap::Args)]
pub struct Options {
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
    seconds: u32,
    #[arg(long, help = "Send once instead of once a second")]
    once: bool,
    #[arg(
        long,
        help = "Leave the requested values on the device after the command exits"
    )]
    keep: bool,
    #[arg(long, conflicts_with_all = ["values", "seconds", "once", "keep"], help = "Reset all eight fan overrides and both strip brightness scales once. They stay neutral until changed again")]
    clear_all: bool,
    #[arg(
        long,
        help = "Allow changes to pumps and the fans whose settings they use"
    )]
    force: bool,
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

trait Port {
    fn read(&mut self, timeout: Duration) -> Result<Status, DeviceError>;
    fn settings_and_names(&self) -> Result<(Settings, Names), DeviceError>;
    fn send(&mut self, values: &Channels) -> CommandResult;
}

struct Direct {
    guard: OctoGuard,
    device: Octo,
    bulk: OctoBulk,
}

impl Port for Direct {
    fn read(&mut self, timeout: Duration) -> Result<Status, DeviceError> {
        self.guard.read(&mut self.device, timeout)
    }

    fn settings_and_names(&self) -> Result<(Settings, Names), DeviceError> {
        Ok((self.device.read_settings()?, self.device.read_names()?))
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the CLI's one way to send OCTO overrides"
    )]
    fn send(&mut self, values: &Channels) -> CommandResult {
        self.guard.target.recheck()?;
        self.guard.target.pin();
        Ok(self.bulk.send_overrides(values)?)
    }
}

fn fresh(port: &mut impl Port) -> Result<Status, DeviceError> {
    let until = Instant::now() + STATUS_TIMEOUT;
    loop {
        match port.read(Duration::ZERO) {
            Err(DeviceError::NoStatus) => {
                return port.read(until.saturating_duration_since(Instant::now()));
            }
            Err(error) => return Err(error),
            Ok(_) if Instant::now() >= until => return Err(DeviceError::NoStatus),
            Ok(_) => {}
        }
    }
}

fn same_run(last: &Status, now: &Status) -> CommandResult {
    if !crate::same_run(last, now) {
        return Err(
            "the OCTO changed or restarted. No further packet was sent. Its overrides are unknown"
                .into(),
        );
    }
    Ok(())
}

impl Options {
    pub fn run(self) -> CommandResult {
        if self.seconds == 0 {
            return Ok(());
        }
        let pumps = Pumps::read(self.force, &engine_files(self.force)?)?;
        let (device, guard) = OctoGuard::open(Access::ReadOnly)?;
        warn_octo_if_aquaero_present()?;
        let (bulk, _) = guard.bulk(&device)?;
        let stop = Arc::new(AtomicBool::new(false));
        for signal in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
            signal_hook::flag::register(signal, Arc::clone(&stop))?;
        }
        self.apply(
            &mut Direct {
                guard,
                device,
                bulk,
            },
            pumps.as_ref(),
            &stop,
            print,
        )
    }

    fn wanted(&self, mut held: Channels) -> Channels {
        if self.clear_all {
            return [Override::NONE; OVERRIDE_CHANNELS];
        }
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

    fn apply(
        &self,
        port: &mut impl Port,
        pumps: Option<&Pumps>,
        stop: &AtomicBool,
        mut show: impl FnMut(&str) -> CommandResult,
    ) -> CommandResult {
        let start = fresh(port)?;
        if start.firmware < OCTO_OVERRIDE_FROM {
            // i18n: printed by coldplatectl; {0} is the firmware version the OCTO reports, {1} a version number such as 1017
            return Err(trf(
                "the OCTO reports firmware {0}; Coldplate sends override packets only from firmware {1} on, so nothing was sent",
                &[&start.firmware, &OCTO_OVERRIDE_FROM],
            ).into());
        }
        if matches!(start.serial, (0, 0) | (u16::MAX, u16::MAX)) {
            return Err("the OCTO could not be identified, so nothing was sent".into());
        }
        let before = start.overrides();
        let wanted = self.wanted(before);
        if wanted == before || self.seconds == 0 || stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let changed: Vec<_> = Fan::all()
            .filter(|fan| before[fan.index()] != wanted[fan.index()])
            .collect();
        if let Some(pumps) = pumps
            && !changed.is_empty()
        {
            let (settings, names) = port.settings_and_names()?;
            pumps.check(&start.serial_text(), &settings, &names, &changed)?;
        }
        let mut last = fresh(port)?;
        same_run(&start, &last)?;
        if last.overrides() != before {
            return Err(
                "the starting overrides changed while checking them, so nothing was sent".into(),
            );
        }

        let seconds = if self.clear_all { 1 } else { self.seconds };
        let mut result = Ok(());
        for second in 1..=seconds {
            if stop.load(Ordering::Relaxed) {
                if second == 1 {
                    return Ok(());
                }
                break;
            }
            if second == 1 || !self.once {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the requested OCTO overrides, sent after the pump check unless --force"
                )]
                let sent = port.send(&wanted);
                result = sent;
            }
            let now = match fresh(port) {
                Ok(now) => now,
                Err(error @ DeviceError::NoStatus) => {
                    result = Err(error.into());
                    fresh(port).map_err(|why| {
                        format!("{why}. The overrides are unknown. No further packet was sent")
                    })?
                }
                Err(error) => {
                    return Err(format!(
                        "{error}. The overrides are unknown. No further packet was sent"
                    )
                    .into());
                }
            };
            same_run(&last, &now)?;
            last = now;
            if last.overrides() != wanted {
                return Err(format!(
                    "the OCTO did not confirm the override. {}",
                    remaining(&before, &last)
                )
                .into());
            }
            if result.is_err() {
                break;
            }
            result = if self.clear_all {
                show("All eight fan overrides and both strip scales are neutral.\n")
            } else {
                show(&readings(&last, second, &changed))
            };
            if !self.keep && !self.clear_all || second < seconds {
                check_after_printing(port, &mut last, &before)?;
            }
            if result.is_err() {
                break;
            }
        }

        if self.keep || self.clear_all {
            return result.map_err(|why| format!("{why}. {}", remaining(&before, &last)).into());
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the starting OCTO overrides, read before the change, sent back at the end"
        )]
        restore(port, &last, &before)?;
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

pub(super) fn active(status: &Status) -> Option<String> {
    if status.firmware < OCTO_OVERRIDE_FROM {
        return None;
    }
    let held = differences(&[Override::NONE; OVERRIDE_CHANNELS], status);
    (!held.is_empty()).then_some(held)
}

fn remaining(before: &Channels, now: &Status) -> String {
    let changes = differences(before, now);
    if changes.is_empty() {
        "The starting values are in place".into()
    } else {
        format!("The OCTO still holds {changes}")
    }
}

fn differences(before: &Channels, now: &Status) -> String {
    let mut changes = Vec::new();
    for (index, (old, held)) in before.iter().zip(now.overrides()).enumerate() {
        if *old == held {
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
    changes.join(", ")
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{FanMode, NameSlot, override_packet};

    use super::*;
    use crate::pumps::tests::{blank_names, blank_settings, pumps_from};
    use crate::{Cli, Command, Parser};

    struct StandIn {
        status: Status,
        queued: Option<Status>,
        sent: Vec<[u8; 63]>,
        reads: usize,
        change_at: usize,
        change: fn(&mut StandIn),
        missing: usize,
        lost_reply: Option<usize>,
        refused: Option<usize>,
    }

    impl StandIn {
        fn new() -> Self {
            let mut status = Status {
                serial: (12345, 42),
                firmware: 1017,
                starts: 5,
                uptime_deciseconds: 1234,
                ..Status::default()
            };
            for (i, fan) in status.fans.iter_mut().enumerate() {
                fan.input_offset = i as i16 + 1;
                fan.output_offset = -12345;
                fan.output_scale = 1500;
            }
            status.strips[0].output_scale = 1235;
            status.strips[1].output_scale = 0xf123;
            Self {
                status,
                queued: Some(Status::default()),
                sent: Vec::new(),
                reads: 0,
                change_at: 0,
                change: |_| {},
                missing: 0,
                lost_reply: None,
                refused: None,
            }
        }

        fn run(&mut self, args: &str) -> CommandResult {
            self.watch(args, &AtomicBool::new(false), |_| Ok(()))
        }

        fn watch(
            &mut self,
            args: &str,
            stop: &AtomicBool,
            show: impl FnMut(&str) -> CommandResult,
        ) -> CommandResult {
            let cli = Cli::try_parse_from(
                ["coldplatectl", "override"]
                    .into_iter()
                    .chain(args.split_whitespace()),
            )?;
            let Command::Override(options) = cli.command else {
                unreachable!()
            };
            let pumps = pumps_from(&["[pump_outputs.\"12345-00042\"]\nfan4 = true\n"]);
            options.apply(self, (!options.force).then_some(&pumps), stop, show)
        }
    }

    impl Port for StandIn {
        fn read(&mut self, timeout: Duration) -> Result<Status, DeviceError> {
            if timeout.is_zero() {
                return self.queued.take().ok_or(DeviceError::NoStatus);
            }
            self.reads += 1;
            if self.reads == self.change_at {
                (self.change)(self);
            }
            if self.missing > 0 {
                self.missing -= 1;
                return Err(DeviceError::NoStatus);
            }
            Status::parse(&self.status.to_report()).map_err(DeviceError::Status)
        }

        fn settings_and_names(&self) -> Result<(Settings, Names), DeviceError> {
            let fan = |n| Fan::from_number(n).unwrap();
            let mut settings = blank_settings();
            settings.set_mode(fan(3), FanMode::Follows(fan(2))).unwrap();
            settings.set_mode(fan(2), FanMode::Follows(fan(1))).unwrap();
            let mut names = blank_names();
            names.set(NameSlot::Fan(fan(3)), "Pump").unwrap();
            Ok((settings, names))
        }

        fn send(&mut self, values: &Channels) -> CommandResult {
            self.sent.push(override_packet(values));
            if self.refused == Some(self.sent.len()) {
                return Err("packet refused".into());
            }
            for (fan, held) in self.status.fans.iter_mut().zip(values) {
                fan.input_offset = held.input_offset;
                fan.output_offset = held.output_offset;
                fan.output_scale = held.output_scale as u16;
            }
            for (strip, held) in self
                .status
                .strips
                .iter_mut()
                .zip(&values[FIRST_STRIP_CHANNEL..])
            {
                strip.output_scale = held.output_scale as u16;
            }
            if self.lost_reply == Some(self.sent.len()) {
                return Err("no reply".into());
            }
            Ok(())
        }
    }

    fn starting_packet() -> [u8; 63] {
        let mut packet = [0; 63];
        packet[0] = 0x0c;
        for n in 0..8 {
            packet[2 + 2 * n] = n as u8 + 1;
            packet[21 + 2 * n..23 + 2 * n].copy_from_slice(&(-12345i16).to_be_bytes());
            packet[41 + 2 * n..43 + 2 * n].copy_from_slice(&1500u16.to_be_bytes());
        }
        packet[57..61].copy_from_slice(&[0x04, 0xd3, 0xf1, 0x23]);
        seal_report(&mut packet);
        packet
    }

    #[test]
    fn one_field_keeps_every_other_word_and_restores_the_starting_packet() {
        let before = starting_packet();
        let mut wanted = before;
        wanted[15..17].copy_from_slice(&200i16.to_be_bytes());
        seal_report(&mut wanted);
        for (args, expected) in [
            ("--seconds 2", vec![wanted, wanted, before]),
            ("--seconds 2 --once", vec![wanted, before]),
            ("--seconds 2 --keep", vec![wanted, wanted]),
            ("--seconds 2 --once --keep", vec![wanted]),
            ("--seconds 0", vec![]),
        ] {
            let mut port = StandIn::new();
            port.run(&format!("fan8.input=2 {args}")).unwrap();
            assert_eq!(port.sent, expected, "{args}");
        }
    }

    #[test]
    fn resetting_a_pump_or_its_leaders_blocks_the_whole_packet() {
        for change in [
            "fan3.scale=1",
            "fan4.input=0",
            "fan2.output=0",
            "fan1.scale=1",
            "--clear-all",
        ] {
            let mut port = StandIn::new();
            let reason = port.run(change).unwrap_err().to_string();
            assert!(reason.contains("pump"), "{reason}");
            assert!(port.sent.is_empty());
        }
        let mut port = StandIn::new();
        port.run("fan3.scale=1.5 --keep").unwrap();
        assert!(port.sent.is_empty());
        assert!(port.run("fan8.scale=1 fan3.scale=1").is_err());
        assert!(port.sent.is_empty());
        port.run("fan3.scale=1 --force --seconds 1 --keep").unwrap();
        let mut changed = starting_packet();
        changed[45..47].copy_from_slice(&1000u16.to_be_bytes());
        seal_report(&mut changed);
        port.run("--clear-all --force").unwrap();
        assert_eq!(
            port.sent,
            [
                changed,
                override_packet(&[Override::NONE; OVERRIDE_CHANNELS])
            ]
        );
    }

    #[test]
    fn clearing_only_the_strips_leaves_a_neutral_pump_alone() {
        let mut port = StandIn::new();
        for fan in &mut port.status.fans {
            fan.input_offset = 0;
            fan.output_offset = 0;
            fan.output_scale = 1000;
        }
        port.run("--clear-all").unwrap();
        port.run("--clear-all").unwrap();
        assert_eq!(
            port.sent,
            [override_packet(&[Override::NONE; OVERRIDE_CHANNELS])]
        );
    }

    #[test]
    fn force_cannot_send_an_invalid_or_ambiguous_override() {
        for args in [
            "",
            "fan1.scale=-0.0001",
            "fan1.scale=10.0001",
            "fan2.input=-100.001",
            "fan8.output=100.001",
            "fan3.input=NaN",
            "fan2.scale=inf",
            "fan7.output=-inf",
            "--clear-all fan3.input=1",
            "--clear-all --seconds 1",
            "--clear-all --keep",
            "--clear-all --once",
        ] {
            let mut port = StandIn::new();
            assert!(port.run(&format!("--force {args}")).is_err(), "{args}");
            assert!(port.sent.is_empty());
        }
        let mut port = StandIn::new();
        port.run("fan8.input=-100 fan8.output=100 fan8.scale=10 fan7.scale=0 --keep --seconds 1")
            .unwrap();
        let mut expected = starting_packet();
        expected[15..17].copy_from_slice(&(-10000i16).to_be_bytes());
        expected[35..37].copy_from_slice(&10000i16.to_be_bytes());
        expected[53..57].copy_from_slice(&[0, 0, 0x27, 0x10]);
        seal_report(&mut expected);
        assert_eq!(port.sent, [expected]);
    }

    #[test]
    fn no_packet_until_the_firmware_identity_and_held_values_are_known() {
        let refused = |read, change| {
            let mut port = StandIn::new();
            port.change_at = read;
            port.change = change;
            assert!(port.run("fan8.input=2 --force").is_err());
            assert_eq!(port.reads, read);
            assert!(port.sent.is_empty());
        };
        refused(1, |p| p.missing = 1);
        refused(1, |p| p.status.firmware = 1016);
        refused(1, |p| p.status.serial = (0, 0));
        refused(2, |p| p.status.starts += 1);
        refused(2, |p| p.status.fans[0].input_offset += 1);
    }

    #[test]
    fn interruption_or_failed_watch_restores_only_after_a_send() {
        let mut port = StandIn::new();
        port.watch("fan8.input=2", &AtomicBool::new(true), |_| Ok(()))
            .unwrap();
        assert!(port.sent.is_empty());

        let stop = AtomicBool::new(false);
        port.watch("fan8.input=2", &stop, |_| {
            stop.store(true, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();
        assert_eq!(port.sent.len(), 2);
        assert_eq!(port.sent[1], starting_packet());

        let mut port = StandIn::new();
        assert!(
            port.watch("fan8.input=2", &AtomicBool::new(false), |_| Err(
                "output closed".into()
            ))
            .is_err()
        );
        assert_eq!(port.sent.len(), 2);
        assert_eq!(port.sent[1], starting_packet());
    }

    #[test]
    fn an_uncertain_transfer_is_read_back_before_restoring() {
        let mut port = StandIn::new();
        port.lost_reply = Some(1);
        assert!(port.run("fan8.input=2").is_err());
        assert_eq!(port.sent.len(), 2);
        assert_eq!(port.sent[1], starting_packet());

        let mut port = StandIn::new();
        port.refused = Some(1);
        assert!(port.run("fan8.input=2").is_err());
        assert_eq!(port.sent.len(), 1);

        let mut port = StandIn::new();
        port.refused = Some(2);
        let reason = port
            .run("fan8.input=2 --seconds 1")
            .unwrap_err()
            .to_string();
        assert!(reason.contains("fan8 input=2.00"), "{reason}");
        assert_eq!(port.sent.len(), 2);

        let mut port = StandIn::new();
        port.change_at = 3;
        port.change = |p| p.missing = 1;
        assert!(port.run("fan8.input=2").is_err());
        assert_eq!(port.sent.len(), 2);
        assert_eq!(port.sent[1], starting_packet());
    }

    #[test]
    fn a_restart_replacement_or_lost_status_prevents_repeat_and_restore() {
        let stopped = |change| {
            let mut port = StandIn::new();
            port.change_at = 3;
            port.change = change;
            assert!(port.run("fan8.input=2").is_err());
            assert_eq!(port.sent.len(), 1);
        };
        stopped(|p| p.status.starts += 1);
        stopped(|p| p.status.serial.1 += 1);
        stopped(|p| p.status.firmware += 1);
        stopped(|p| p.status.hardware += 1);
        stopped(|p| p.status.uptime_deciseconds = 0);
        stopped(|p| p.missing = 2);
        stopped(|p| p.status.strips[0].output_scale = 1000);
        stopped(|p| {
            let mut queued = p.status.clone();
            queued.starts += 1;
            p.queued = Some(queued);
        });
    }

    macro_rules! refused {
        (fn $($write:path $(as $shape:ty)?),+) => {
            [$({
                #[expect(
                    clippy::disallowed_methods,
                    reason = "names a listed write, so an entry that names nothing fails"
                )]
                let _ = $write $(as $shape)?;
                stringify!($write)
            }),+]
        };
        ($($owner:ty => $($write:ident),+;)+) => {
            [$($({
                #[expect(
                    clippy::disallowed_methods,
                    reason = "names a listed write, so an entry that names nothing fails"
                )]
                let _ = <$owner>::$write;
                concat!(stringify!($owner), "::", stringify!($write))
            }),+),+]
        };
    }

    #[test]
    fn clippy_refuses_each_listed_write_of_the_cli() {
        let named: BTreeSet<String> = refused! {
            crate::octo::OctoGuard => save;
            dyn crate::overrides::Port => send;
        }
        .into_iter()
        .chain(refused!(fn
            crate::octo::finish_write,
            crate::overrides::restore as fn(&mut crate::overrides::Direct, &_, &_) -> _,
            crate::quadro::finish_write,
            crate::quadro::write_checked
        ))
        .map(|path| {
            path.replace("dyn ", "")
                .replace("crate::", "coldplatectl::")
        })
        .collect();
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let shadowing = crate_dir
            .ancestors()
            .take(2)
            .flat_map(|dir| [dir.join("clippy.toml"), dir.join(".clippy.toml")])
            .chain(
                crate_dir
                    .ancestors()
                    .nth(2)
                    .map(|root| root.join(".clippy.toml")),
            )
            .find(|file| file.exists());
        assert_eq!(shadowing, None);
        let config: toml::Table = include_str!("../../../clippy.toml").parse().unwrap();
        let listed: BTreeSet<String> = config["disallowed-methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["path"].as_str().unwrap().to_owned())
            .filter(|path| path.starts_with("coldplatectl::"))
            .collect();
        assert_eq!(
            named.symmetric_difference(&listed).collect::<Vec<_>>(),
            Vec::<&String>::new()
        );
    }
}
