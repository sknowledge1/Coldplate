use std::error::Error;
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

#[cfg(clippy)]
mod refused_writes;
#[cfg(feature = "bench")]
mod timed;

type Channels = [Override; OVERRIDE_CHANNELS];

pub(crate) const OPEN: Access = Access::ReadWrite;

#[derive(clap::Args)]
pub struct Options {
    #[cfg(feature = "bench")]
    #[command(flatten)]
    timed: timed::Timed,
    #[cfg_attr(
        feature = "bench",
        arg(long, conflicts_with_all = ["values", "seconds", "once", "keep"], help = "Reset all eight fan overrides and both strip brightness scales once. They stay neutral until changed again")
    )]
    #[cfg_attr(
        not(feature = "bench"),
        arg(
            long,
            required = true,
            help = "Reset all eight fan overrides and both strip brightness scales once. They stay neutral until changed again"
        )
    )]
    clear_all: bool,
    #[arg(
        long,
        help = "Allow changes to pumps and the fans whose settings they use"
    )]
    force: bool,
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

struct Checked {
    last: Status,
    before: Channels,
    wanted: Channels,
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
        if self.idle() {
            return Ok(());
        }
        let ((device, guard), pumps) =
            Pumps::read_holding(|| OctoGuard::open(OPEN), self.force, engine_files)?;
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

    fn idle(&self) -> bool {
        #[cfg(feature = "bench")]
        if !self.clear_all {
            return self.timed.seconds == 0;
        }
        false
    }

    fn wanted(&self, held: Channels) -> Channels {
        #[cfg(feature = "bench")]
        if !self.clear_all {
            return self.timed.wanted(held);
        }
        let _ = held;
        [Override::NONE; OVERRIDE_CHANNELS]
    }

    fn apply(
        &self,
        port: &mut impl Port,
        pumps: Option<&Pumps>,
        stop: &AtomicBool,
        show: impl FnMut(&str) -> CommandResult,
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
        if wanted == before || self.idle() || stop.load(Ordering::Relaxed) {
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
        let last = fresh(port)?;
        same_run(&start, &last)?;
        if last.overrides() != before {
            return Err(
                "the starting overrides changed while checking them, so nothing was sent".into(),
            );
        }
        let checked = Checked {
            last,
            before,
            wanted,
        };
        #[cfg(feature = "bench")]
        if !self.clear_all {
            return self.timed.hold(port, checked, &changed, stop, show);
        }
        clear(port, checked, stop, show)
    }
}

fn clear(
    port: &mut impl Port,
    mut checked: Checked,
    stop: &AtomicBool,
    mut show: impl FnMut(&str) -> CommandResult,
) -> CommandResult {
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "all OCTO overrides reset, sent after the pump check unless --force"
    )]
    let sent = send_and_confirm(port, &mut checked, true)?;
    let result =
        sent.and_then(|()| show("All eight fan overrides and both strip scales are neutral.\n"));
    result.map_err(|why| format!("{why}. {}", remaining(&checked.before, &checked.last)).into())
}

fn send_and_confirm(
    port: &mut impl Port,
    checked: &mut Checked,
    send: bool,
) -> Result<CommandResult, Box<dyn Error>> {
    let mut result = Ok(());
    if send {
        #[expect(
            clippy::disallowed_methods,
            reason = "the requested OCTO overrides, sent after the pump check unless --force"
        )]
        let sent = port.send(&checked.wanted);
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
            return Err(
                format!("{error}. The overrides are unknown. No further packet was sent").into(),
            );
        }
    };
    same_run(&checked.last, &now)?;
    checked.last = now;
    if checked.last.overrides() != checked.wanted {
        return Err(format!(
            "the OCTO did not confirm the override. {}",
            remaining(&checked.before, &checked.last)
        )
        .into());
    }
    Ok(result)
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

#[cfg(test)]
mod tests {
    #[cfg(feature = "bench")]
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{FanMode, NameSlot, override_packet};

    use super::*;
    use crate::pumps::tests::{blank_names, blank_settings, pumps_from};
    use crate::{Cli, Command, Parser};

    #[test]
    fn clearing_overrides_and_a_direct_restore_exclude_each_other() {
        let path = std::env::temp_dir().join(format!("coldplate-clear-{}", std::process::id()));
        std::fs::File::create(&path).unwrap();
        let open = |access| crate::octo::open_octo_at(&path, access);
        let clearing = open(OPEN).unwrap();
        let refused = open(Access::ReadWrite).err().unwrap().to_string();
        assert!(refused.contains("coldplatectl"), "{refused}");
        drop(clearing);
        let restoring = open(Access::ReadWrite).unwrap();
        assert!(open(OPEN).is_err());
        drop(restoring);
        std::fs::remove_file(&path).unwrap();
    }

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

    #[cfg(feature = "bench")]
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

    #[cfg(feature = "bench")]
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

    #[cfg(feature = "bench")]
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
    fn clearing_all_leaves_a_pump_and_its_leaders_alone_without_force() {
        let mut port = StandIn::new();
        let reason = port.run("--clear-all").unwrap_err().to_string();
        assert!(reason.contains("pump"), "{reason}");
        assert!(port.sent.is_empty());
        port.run("--clear-all --force").unwrap();
        assert_eq!(
            port.sent,
            [override_packet(&[Override::NONE; OVERRIDE_CHANNELS])]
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

    #[cfg(feature = "bench")]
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
        let mut lines = vec!["--clear-all --force"];
        if cfg!(feature = "bench") {
            lines.push("fan8.input=2 --force");
        }
        for line in lines {
            let refused = |read, change| {
                let mut port = StandIn::new();
                port.change_at = read;
                port.change = change;
                assert!(port.run(line).is_err(), "{line}");
                assert_eq!(port.reads, read, "{line}");
                assert!(port.sent.is_empty(), "{line}");
            };
            refused(1, |p| p.missing = 1);
            refused(1, |p| p.status.firmware = 1016);
            refused(1, |p| p.status.serial = (0, 0));
            refused(2, |p| p.status.starts += 1);
            refused(2, |p| p.status.fans[0].input_offset += 1);
        }
    }

    #[cfg(feature = "bench")]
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

    #[cfg(feature = "bench")]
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

    #[cfg(feature = "bench")]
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
}
