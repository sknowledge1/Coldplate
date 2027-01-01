use std::cell::Cell;
use std::collections::VecDeque;

use coldplate_proto::aquaero::STRUCTURE_VERSION;

use super::*;

struct StandIn {
    statuses: VecDeque<Readings>,
    reads: VecDeque<Settings>,
    writes: Vec<Vec<u8>>,
    saves: usize,
    commands: Vec<[u8; COMMAND_REPORT_LEN]>,
    refuse: bool,
    second_turn: Option<io::Result<()>>,
}

impl FanPort for StandIn {
    fn fresh_status(&mut self, _: Status) -> Result<Readings, Error> {
        self.statuses.pop_front().ok_or(Error::NoStatus)
    }

    fn settings_once(&mut self) -> Result<Settings, Error> {
        self.reads
            .pop_front()
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut).into())
    }

    fn send_once(
        &mut self,
        report: &[u8],
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        check()?;
        if let Some(turn) = self.second_turn.take() {
            turn?;
            check()?;
        }
        self.writes.push(report.to_vec());
        if self.refuse {
            return Err(io::Error::from_raw_os_error(libc::EPIPE));
        }
        Ok(())
    }

    fn command_once(
        &mut self,
        command: [u8; COMMAND_REPORT_LEN],
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        check()?;
        self.saves += usize::from(command == aquaero::SAVE_SETTINGS);
        self.commands.push(command);
        if self.refuse {
            return Err(io::Error::from_raw_os_error(libc::EPIPE));
        }
        Ok(())
    }
}

fn readings(hardware: u16) -> Readings {
    let mut report = [0; 903];
    report[0] = STATUS_REPORT_ID;
    report[5..7].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    report[11..13].copy_from_slice(&2104u16.to_be_bytes());
    report[15..17].copy_from_slice(&hardware.to_be_bytes());
    Readings::from_report(&report).unwrap()
}

fn reviewed(hardware: u16, index: usize) -> (Status, Settings, StandIn) {
    let sample = readings(hardware);
    let mut report = [0x5a; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    for offset in [539, 559, 579, 599] {
        report[offset] = 0;
    }
    let before = Settings::from_report(&report).unwrap();
    report[539 + 20 * index] = 2;
    let after = Settings::from_report(&report).unwrap();
    let port = StandIn {
        statuses: [sample; 2].into(),
        reads: [before.clone(), before.clone(), after].into(),
        writes: Vec::new(),
        saves: 0,
        commands: Vec::new(),
        refuse: false,
        second_turn: None,
    };
    (sample.status, before, port)
}

#[test]
fn a_reviewed_change_and_its_reverse_send_one_mode_byte_in_one_settings_report_each() {
    for (hardware, index) in [(5600, 3), (6000, 0), (6000, 1), (6000, 2), (6000, 3)] {
        let (status, before, mut port) = reviewed(hardware, index);
        let after = port.reads[2].clone();
        let stored = change_fan(
            &mut port,
            status,
            &before,
            FanChange::Mode {
                index,
                mode: OutputMode::Pwm,
            },
            |target| {
                assert_eq!(target, &after);
                Ok(())
            },
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(stored, after);
        assert_eq!(port.writes, [after.as_report()]);
        port.statuses = [readings(hardware); 2].into();
        port.reads = [after.clone(), after.clone(), before.clone()].into();
        let restored = change_fan(
            &mut port,
            status,
            &after,
            FanChange::Mode {
                index,
                mode: OutputMode::Dc,
            },
            |_| Ok(()),
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(restored, before);
        assert_eq!(port.writes, [after.as_report(), before.as_report()]);
    }
}

#[test]
fn single_and_shared_pid_targets_require_a_live_input_through_the_write() {
    for hardware in [5600, 6000] {
        let (status, settings, mut port) = reviewed(hardware, 1);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x230..0x232].copy_from_slice(&[0, 0x47]);
        raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x60C..0x610].copy_from_slice(&[0, 3, 0x0D, 0xAC]);
        let before = Settings::from_report(&raw).unwrap();
        raw[0x60E..0x610].copy_from_slice(&3759i16.to_be_bytes());
        let after = Settings::from_report(&raw).unwrap();
        let change = FanChange::Target {
            index: 1,
            pid: 8,
            hundredths: 3759,
        };
        check_input(status, &mut port, &before, &after, change);

        raw[0x258..0x25A].copy_from_slice(&[0, 0x47]);
        raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
        let after = Settings::from_report(&raw).unwrap();
        raw[0x60E..0x610].copy_from_slice(&3500i16.to_be_bytes());
        let before = Settings::from_report(&raw).unwrap();
        let shared = |hundredths| FanChange::SharedTarget {
            outputs: [false, true, false, true],
            aquabus: [false; AQUABUS_FAN_COUNT],
            pid: 8,
            hundredths,
        };
        check_input(status, &mut port, &before, &after, shared(3759));
        check_input(status, &mut port, &after, &before, shared(3500));
        check_report(status, &mut port, &before, &after, shared(3759));
        check_report(status, &mut port, &after, &before, shared(3500));
    }
}

#[test]
fn targets_on_an_expansion_input_software_or_virtual_sensor_need_its_reading_through_the_write() {
    for (hardware, source) in [
        (5600, 0x0A),
        (6000, 0x0B),
        (6000, 0x10),
        (6000, 0x17),
        (5600, 0x18),
        (6000, 0x18),
        (6000, 0x19),
    ] {
        let (status, settings, mut port) = reviewed(hardware, 1);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x230..0x232].copy_from_slice(&[0, 0x47]);
        raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x60C..0x60E].copy_from_slice(&(source as u16).to_be_bytes());
        raw[0x60E..0x610].copy_from_slice(&3500i16.to_be_bytes());
        let before = Settings::from_report(&raw).unwrap();
        raw[0x60E..0x610].copy_from_slice(&3759i16.to_be_bytes());
        let after = Settings::from_report(&raw).unwrap();
        let change = |hundredths| FanChange::Target {
            index: 1,
            pid: 8,
            hundredths,
        };
        check_source(status, &mut port, &before, &after, change(3759), source);
        check_source(status, &mut port, &after, &before, change(3500), source);
        check_report(status, &mut port, &before, &after, change(3759));
    }
}

#[test]
fn a_curve_on_a_virtual_sensor_sends_points_and_takes_a_fan_but_changes_no_start() {
    for (hardware, source) in [(5600, 0x18), (5600, 0x19), (6000, 0x18), (6000, 0x19)] {
        let (status, settings, mut port) = reviewed(hardware, 1);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x230..0x232].copy_from_slice(&[0, 0x5B]);
        raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x244..0x246].copy_from_slice(&[0, 0x60]);
        raw[0x238..0x23C].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x564..0x566].copy_from_slice(&4000u16.to_be_bytes());
        raw[0x6E8..0x6EC].copy_from_slice(&[0, source as u8, 0, 0]);
        for i in 0..16 {
            let word = (i as u16 * 600).to_be_bytes();
            raw[0x6EC + 2 * i..0x6EE + 2 * i].copy_from_slice(&word);
            raw[0x70C + 2 * i..0x70E + 2 * i].copy_from_slice(&word);
        }
        let before = Settings::from_report(&raw).unwrap();
        let power = |hundredths| FanChange::Point {
            index: 1,
            curve: 4,
            point: 15,
            hundredths,
        };
        let temperature = |hundredths| FanChange::PointTemperature {
            index: 1,
            curve: 4,
            point: 15,
            hundredths,
        };
        for (offset, value, apply, undo) in [
            (0x728, 8401u16, power(8401), power(8400)),
            (0x708, 8529, temperature(8529), temperature(8400)),
        ] {
            let mut expected = raw.clone();
            expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
            let after = Settings::from_report(&expected).unwrap();
            check_source(status, &mut port, &before, &after, apply, source);
            check_source(status, &mut port, &after, &before, undo, source);
            check_report(status, &mut port, &before, &after, apply);
            check_report(status, &mut port, &after, &before, undo);
        }
        let start = FanChange::Start {
            outputs: [false, true, false, false],
            aquabus: [false; AQUABUS_FAN_COUNT],
            curve: 4,
            hundredths: 1950,
        };
        let moved = |to| FanChange::Controller {
            index: 2,
            from: 0x60,
            to,
        };
        let mut expected = raw.clone();
        expected[0x244..0x246].copy_from_slice(&[0, 0x5B]);
        let after = Settings::from_report(&expected).unwrap();
        check_source(status, &mut port, &before, &after, moved(0x5B), source);
        check_report(status, &mut port, &before, &after, moved(0x5B));
        raw[0x59C..0x5A0].copy_from_slice(&[0, source as u8, 0x0D, 0xAC]);
        let before = Settings::from_report(&raw).unwrap();
        port.writes.clear();
        for (change, reason) in [
            (moved(0x40), SettingsError::VirtualSource),
            (start, SettingsError::StartVirtual),
        ] {
            port.statuses = [readings(hardware); 2].into();
            port.reads = [before.clone(), before.clone()].into();
            let refused = change_fan(
                &mut port,
                status,
                &before,
                change,
                |_| panic!("no backup for a refused change"),
                |_, _| Ok(()),
            );
            assert_eq!(refused, Err(reason.to_string()));
            assert!(port.writes.is_empty());
        }
    }
}

#[test]
fn single_and_shared_curve_edits_and_undo_require_a_live_input_through_the_write() {
    for hardware in [5600, 6000] {
        let (status, settings, mut port) = reviewed(hardware, 1);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x230..0x232].copy_from_slice(&[0, 0x5B]);
        raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x6E8..0x6EC].copy_from_slice(&[0, 3, 0, 0]);
        for i in 0..16 {
            let word = (i as u16 * 600).to_be_bytes();
            raw[0x6EC + 2 * i..0x6EE + 2 * i].copy_from_slice(&word);
            raw[0x70C + 2 * i..0x70E + 2 * i].copy_from_slice(&word);
        }
        raw[0x72A..0x72C].copy_from_slice(&10_000u16.to_be_bytes());
        let outputs = [false, true, false, true];
        for shared in [false, true] {
            if shared {
                raw[0x258..0x25A].copy_from_slice(&[0, 0x5B]);
                raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
            }
            let before = Settings::from_report(&raw).unwrap();
            let power = |hundredths| {
                if shared {
                    FanChange::SharedPoint {
                        outputs,
                        aquabus: [false; AQUABUS_FAN_COUNT],
                        curve: 4,
                        point: 15,
                        hundredths,
                    }
                } else {
                    FanChange::Point {
                        index: 1,
                        curve: 4,
                        point: 15,
                        hundredths,
                    }
                }
            };
            let temperature = |point, hundredths| {
                if shared {
                    FanChange::SharedPointTemperature {
                        outputs,
                        aquabus: [false; AQUABUS_FAN_COUNT],
                        curve: 4,
                        point,
                        hundredths,
                    }
                } else {
                    FanChange::PointTemperature {
                        index: 1,
                        curve: 4,
                        point,
                        hundredths,
                    }
                }
            };
            let start = |hundredths| FanChange::Start {
                outputs: if shared {
                    outputs
                } else {
                    [false, true, false, false]
                },
                aquabus: [false; AQUABUS_FAN_COUNT],
                curve: 4,
                hundredths,
            };
            for (offset, value, apply, undo) in [
                (0x6EA, 1950, start(1950), start(0)),
                (0x728, 8401u16, power(8401), power(8400)),
                (0x708, 8529, temperature(15, 8529), temperature(15, 8400)),
                (0x70A, 8440, temperature(16, 8440), temperature(16, 9000)),
            ] {
                let mut expected = raw.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                let after = Settings::from_report(&expected).unwrap();
                for (from, to, change) in [(&before, &after, apply), (&after, &before, undo)] {
                    check_input(status, &mut port, from, to, change);
                    check_report(status, &mut port, from, to, change);
                }
            }
        }
    }
}

fn check_input(
    status: Status,
    port: &mut StandIn,
    before: &Settings,
    after: &Settings,
    change: FanChange,
) {
    check_source(status, port, before, after, change, 3);
}

/// A change that ends at a controller without a source asks for no reading.
fn check_no_source(
    status: Status,
    port: &mut StandIn,
    before: &Settings,
    after: &Settings,
    change: FanChange,
) {
    port.writes.clear();
    port.statuses = [readings(status.hardware); 2].into();
    port.reads = [before.clone(), before.clone(), after.clone()].into();
    let ready = |input: Option<usize>, _| {
        assert_eq!(input, None);
        Ok(())
    };
    let result = change_fan(port, status, before, change, |_| Ok(()), ready);
    assert_eq!(result, Ok(after.clone()));
    assert_eq!(port.writes, [after.as_report()]);
}

fn check_source(
    status: Status,
    port: &mut StandIn,
    before: &Settings,
    after: &Settings,
    change: FanChange,
    source: usize,
) {
    let hardware = status.hardware;
    for missing in [Some(0), Some(1), Some(2), Some(3), None] {
        port.writes.clear();
        port.second_turn = Some(Ok(()));
        let checks = std::cell::Cell::new(0);
        port.statuses = [readings(hardware); 2].into();
        if let Some(i @ 0..=1) = missing {
            let mut report = readings(hardware).to_report(status.firmware, hardware);
            let at = 0x65 + 2 * source;
            report[at..at + 2].copy_from_slice(&[0x7F, 0xFF]);
            port.statuses[i] = Readings::from_report(&report).unwrap();
        }
        port.reads = [before.clone(), before.clone(), after.clone()].into();
        let mut backed_up = false;
        let result = change_fan(
            port,
            status,
            before,
            change,
            |target| {
                assert_eq!(target, after);
                backed_up = true;
                Ok(())
            },
            |input, sent| {
                assert_eq!(sent, checks.get() == 2 && input.is_none());
                if let Some(index) = input {
                    assert_eq!(index, source);
                    checks.set(checks.get() + 1);
                    if missing == Some(1 + checks.get()) {
                        return Err(SettingsError::TargetMissing.to_string());
                    }
                }
                Ok(())
            },
        );
        assert_eq!(backed_up, missing != Some(0));
        assert_eq!(
            checks.get(),
            match missing {
                Some(0 | 1) => 0,
                Some(2) => 1,
                _ => 2,
            }
        );
        if missing.is_some() {
            assert_eq!(result, Err(SettingsError::TargetMissing.to_string()));
            assert!(port.writes.is_empty());
        } else {
            assert_eq!(result, Ok(after.clone()));
            assert_eq!(port.writes, [after.as_report()]);
        }
    }
}

#[test]
fn a_fan_assignment_and_its_inverse_send_one_reviewed_report_each() {
    for hardware in [5600, 6000] {
        let (status, settings, mut port) = reviewed(hardware, 3);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x257..0x25A].copy_from_slice(&[2, 0, 0x68]);
        raw[0x574..0x576].copy_from_slice(&4000u16.to_be_bytes());
        raw[0x562..0x564].copy_from_slice(&4000u16.to_be_bytes());
        let before = Settings::from_report(&raw).unwrap();
        raw[0x258..0x25A].copy_from_slice(&[0, 0x5F]);
        let after = Settings::from_report(&raw).unwrap();
        let change = |from, to| FanChange::Assignment { index: 3, from, to };
        check_report(status, &mut port, &before, &after, change(13, 4));
        check_report(status, &mut port, &after, &before, change(4, 13));

        raw[0x210..0x214].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x21C..0x21E].copy_from_slice(&[0, 0x68]);
        let after = Settings::from_report(&raw).unwrap();
        raw[0x258..0x25A].copy_from_slice(&[0, 0x68]);
        let before = Settings::from_report(&raw).unwrap();
        let split = FanChange::SharedAssignment {
            index: 3,
            from: 13,
            to: 4,
            from_outputs: [true, false, false, true],
            to_outputs: [false; 4],
        };
        let join = FanChange::SharedAssignment {
            index: 3,
            from: 4,
            to: 13,
            from_outputs: [false, false, false, true],
            to_outputs: [true, false, false, false],
        };
        check_report(status, &mut port, &before, &after, split);
        check_report(status, &mut port, &after, &before, join);
    }
}

#[test]
fn a_fan_moves_to_a_curve_or_pid_and_back_in_one_reviewed_report_each() {
    for hardware in [5600, 6000] {
        let (status, settings, mut port) = reviewed(hardware, 2);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x238..0x23C].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x244..0x246].copy_from_slice(&[0, 0x60]);
        raw[0x564..0x566].copy_from_slice(&4000u16.to_be_bytes());
        raw[0x5AC..0x5B0].copy_from_slice(&[0, 0x11, 0x0D, 0xAC]);
        let curve = 0x61C + 2 * 68;
        raw[curve..curve + 4].copy_from_slice(&[0, 0x0A, 0x0B, 0xB8]);
        for i in 0..16 {
            let at = curve + 4 + 2 * i;
            raw[at..at + 2].copy_from_slice(&(2000 + 400 * i as u16).to_be_bytes());
            let power = if i == 15 { 10_000 } else { 600 * i as u16 };
            raw[at + 32..at + 34].copy_from_slice(&power.to_be_bytes());
        }
        let on_preset = Settings::from_report(&raw).unwrap();
        raw[0x244..0x246].copy_from_slice(&[0, 0x5A]);
        let on_curve = Settings::from_report(&raw).unwrap();
        raw[0x244..0x246].copy_from_slice(&[0, 0x41]);
        let on_pid = Settings::from_report(&raw).unwrap();
        let change = |from, to| FanChange::Controller { index: 2, from, to };
        check_source(
            status,
            &mut port,
            &on_preset,
            &on_curve,
            change(0x60, 0x5A),
            0x0A,
        );
        check_source(
            status,
            &mut port,
            &on_curve,
            &on_pid,
            change(0x5A, 0x41),
            0x11,
        );
        check_report(status, &mut port, &on_pid, &on_preset, change(0x41, 0x60));
        check_report(status, &mut port, &on_curve, &on_preset, change(0x5A, 0x60));
        raw[0x260..0x264].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x26B] = 2;
        raw[0x26C..0x26E].copy_from_slice(&[0, 0x41]);
        let slot_on_pid = Settings::from_report(&raw).unwrap();
        raw[0x26C..0x26E].copy_from_slice(&[0, 0x5A]);
        let slot_on_curve = Settings::from_report(&raw).unwrap();
        let change = |from, to| FanChange::Controller { index: 4, from, to };
        let (there, back) = (change(0x41, 0x5A), change(0x5A, 0x41));
        check_source(status, &mut port, &slot_on_pid, &slot_on_curve, there, 0x0A);
        check_report(status, &mut port, &slot_on_pid, &slot_on_curve, there);
        check_source(status, &mut port, &slot_on_curve, &slot_on_pid, back, 0x11);
        raw[curve..curve + 2].fill(0xFF);
        raw[0x26C..0x26E].copy_from_slice(&[0, 0x41]);
        let unused = Settings::from_report(&raw).unwrap();
        raw[curve + 2..curve + 4].copy_from_slice(&2900u16.to_be_bytes());
        let started = Settings::from_report(&raw).unwrap();
        let start = |hundredths| FanChange::Start {
            outputs: [false; OUTPUT_COUNT],
            aquabus: [false; AQUABUS_FAN_COUNT],
            curve: 3,
            hundredths,
        };
        check_report(status, &mut port, &unused, &started, start(2900));
        check_report(status, &mut port, &started, &unused, start(3000));
        raw[curve + 2..curve + 4].copy_from_slice(&3000u16.to_be_bytes());
        for used in [false, true] {
            raw[curve..curve + 2].copy_from_slice(&[0, 0x12]);
            raw[0x26C..0x26E].copy_from_slice(&[0, if used { 0x5A } else { 0x41 }]);
            let on_software = Settings::from_report(&raw).unwrap();
            raw[curve..curve + 2].copy_from_slice(&[0, 0x18]);
            let on_virtual = Settings::from_report(&raw).unwrap();
            let source = |from, to| FanChange::Source {
                outputs: [false; OUTPUT_COUNT],
                aquabus: std::array::from_fn(|slot| used && slot == 0),
                curve: 3,
                from,
                to,
            };
            let (there, back) = (source(0x12, 0x18), source(0x18, 0x12));
            check_report(status, &mut port, &on_software, &on_virtual, there);
            check_report(status, &mut port, &on_virtual, &on_software, back);
            if used {
                check_source(status, &mut port, &on_software, &on_virtual, there, 0x18);
                check_source(status, &mut port, &on_virtual, &on_software, back, 0x12);
                let mut without = on_software.as_report().to_vec();
                without[curve..curve + 2].fill(0xFF);
                let without = Settings::from_report(&without).unwrap();
                let (gone, again) = (source(0x12, 0xFFFF), source(0xFFFF, 0x12));
                check_no_source(status, &mut port, &on_software, &without, gone);
                check_source(status, &mut port, &without, &on_software, again, 0x12);
            }
        }
        let removed = FanChange::Source {
            outputs: [false; OUTPUT_COUNT],
            aquabus: [false; AQUABUS_FAN_COUNT],
            curve: 3,
            from: 0x12,
            to: 0xFFFF,
        };
        raw[curve..curve + 2].copy_from_slice(&[0, 0x12]);
        raw[0x26C..0x26E].copy_from_slice(&[0, 0x41]);
        let with_source = Settings::from_report(&raw).unwrap();
        check_report(status, &mut port, &with_source, &unused, removed);
    }
}

#[test]
fn a_preset_sends_only_the_reviewed_word_once_and_checks_the_whole_reply() {
    let (status, bytes, mut port) = reviewed(5600, 1);
    let mut raw = bytes.as_report().to_vec();
    for i in 0..12 {
        raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
    }
    raw[0x230..0x232].copy_from_slice(&0x005Eu16.to_be_bytes());
    raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
    raw[0x560..0x562].copy_from_slice(&4000u16.to_be_bytes());
    let before = Settings::from_report(&raw).unwrap();
    raw[0x560..0x562].copy_from_slice(&6150u16.to_be_bytes());
    let after = Settings::from_report(&raw).unwrap();
    let change = FanChange::Preset {
        index: 1,
        preset: 3,
        hundredths: 6150,
    };
    check_report(status, &mut port, &before, &after, change);

    raw[0x258..0x25A].copy_from_slice(&0x005Eu16.to_be_bytes());
    raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
    let after = Settings::from_report(&raw).unwrap();
    raw[0x560..0x562].copy_from_slice(&4000u16.to_be_bytes());
    let before = Settings::from_report(&raw).unwrap();
    let shared = |hundredths| FanChange::SharedPreset {
        outputs: [false, true, false, true],
        aquabus: [false; AQUABUS_FAN_COUNT],
        preset: 3,
        hundredths,
    };
    for hardware in [5600, 6000] {
        let status = readings(hardware).status;
        check_report(status, &mut port, &before, &after, shared(6150));
        check_report(status, &mut port, &after, &before, shared(4000));
    }
}

#[test]
fn aquabus_groups_send_one_reviewed_word_and_need_their_source_through_the_write() {
    for hardware in [5600, 6000] {
        let (status, settings, mut port) = reviewed(hardware, 1);
        let mut raw = settings.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        for (slot, id) in [(5, 0x59u16), (6, 0x59), (7, 0x59), (8, 0x41)] {
            let block = 0x20C + 20 * (slot - 1);
            raw[block + 4..block + 8].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[block + 0x0F] = 2;
            raw[block + 0x10..block + 0x12].copy_from_slice(&u16::to_be_bytes(id));
        }
        raw[0x5AC..0x5B0].copy_from_slice(&[0, 0x11, 0x05, 0x14]);
        let curve = 0x61C + 68;
        raw[curve..curve + 4].copy_from_slice(&[0, 0x15, 0, 0]);
        for i in 0..16 {
            let level = if i == 15 {
                10_000
            } else {
                2000 + 500 * i as u16
            };
            raw[curve + 4 + 2 * i..curve + 6 + 2 * i].copy_from_slice(&level.to_be_bytes());
            raw[curve + 36 + 2 * i..curve + 38 + 2 * i].copy_from_slice(&level.to_be_bytes());
        }
        let before = Settings::from_report(&raw).unwrap();
        let slots = |list: &[usize]| std::array::from_fn(|i| list.contains(&(i + 5)));
        let point = |aquabus, hundredths| FanChange::SharedPoint {
            outputs: [false; OUTPUT_COUNT],
            aquabus,
            curve: 2,
            point: 5,
            hundredths,
        };
        raw[curve + 44..curve + 46].copy_from_slice(&4200u16.to_be_bytes());
        let after = Settings::from_report(&raw).unwrap();
        check_source(
            status,
            &mut port,
            &before,
            &after,
            point(slots(&[5, 6, 7]), 4200),
            0x15,
        );
        check_report(
            status,
            &mut port,
            &after,
            &before,
            point(slots(&[5, 6, 7]), 4000),
        );

        let with_start = |hundredths: i16| {
            let mut report = after.as_report().to_vec();
            report[curve + 2..curve + 4].copy_from_slice(&hundredths.to_be_bytes());
            Settings::from_report(&report).unwrap()
        };
        let (early, delayed) = (with_start(2000), with_start(2050));
        let start = |hundredths| FanChange::Start {
            outputs: [false; OUTPUT_COUNT],
            aquabus: slots(&[5, 6, 7]),
            curve: 2,
            hundredths,
        };
        check_source(status, &mut port, &early, &delayed, start(2050), 0x15);
        check_report(status, &mut port, &delayed, &early, start(2000));

        let target = |hundredths| FanChange::SharedTarget {
            outputs: [false; OUTPUT_COUNT],
            aquabus: slots(&[8]),
            pid: 2,
            hundredths,
        };
        raw[0x5AE..0x5B0].copy_from_slice(&1500i16.to_be_bytes());
        let raised = Settings::from_report(&raw).unwrap();
        check_source(status, &mut port, &after, &raised, target(1500), 0x11);
        check_report(status, &mut port, &raised, &after, target(1300));

        raw[0x20C + 20 * 6 + 0x0F] = 1;
        let speed = Settings::from_report(&raw).unwrap();
        for (from, change, problem) in [
            (
                &before,
                point(slots(&[5, 6]), 4200),
                SettingsError::AquabusAssignment,
            ),
            (
                &before,
                point(slots(&[5, 6, 7, 8]), 4200),
                SettingsError::AquabusAssignment,
            ),
            (
                &speed,
                point(slots(&[5, 6, 7]), 4300),
                SettingsError::AquabusSlot,
            ),
        ] {
            port.writes.clear();
            port.statuses = [readings(hardware); 2].into();
            port.reads = [from.clone(), from.clone()].into();
            let result = change_fan(
                &mut port,
                status,
                from,
                change,
                |_| Err("no backup".to_owned()),
                |_, _| Ok(()),
            );
            assert_eq!(result, Err(problem.to_string()));
            assert!(port.writes.is_empty());
        }
    }
}

fn check_report(
    status: Status,
    port: &mut StandIn,
    before: &Settings,
    after: &Settings,
    change: FanChange,
) {
    for fault in [None, Some(0), Some(1), Some(2)] {
        port.statuses = [readings(status.hardware); 2].into();
        port.reads = [before.clone(), before.clone(), after.clone()].into();
        port.writes.clear();
        if let Some(n) = fault {
            alter(&mut port.reads[n], 3);
        }
        let result = change_fan(
            port,
            status,
            before,
            change,
            |target| {
                assert_eq!(target, after);
                Ok(())
            },
            |_, _| Ok(()),
        );
        if matches!(fault, Some(0 | 1)) {
            assert!(result.is_err() && port.writes.is_empty());
        } else {
            assert_eq!(port.writes, [after.as_report()]);
            if fault.is_none() {
                assert_eq!(result, Ok(after.clone()));
            } else {
                assert!(result.unwrap_err().starts_with(&change_unconfirmed()));
            }
        }
    }
}

fn alter(settings: &mut Settings, offset: usize) {
    let mut bytes = settings.as_report().to_vec();
    bytes[offset] ^= 1;
    *settings = Settings::from_report(&bytes).unwrap();
}

fn failed_change(
    prepare: impl FnOnce(&mut StandIn),
    backup: Result<(), String>,
) -> (String, usize) {
    let (status, before, mut port) = reviewed(6000, 1);
    prepare(&mut port);
    let error = change_fan(
        &mut port,
        status,
        &before,
        FanChange::Mode {
            index: 1,
            mode: OutputMode::Pwm,
        },
        |_| backup,
        |_, _| Ok(()),
    )
    .unwrap_err();
    (error, port.writes.len())
}

#[test]
fn a_failed_backup_or_a_change_during_backup_prevents_a_mode_write() {
    let (_, sent) = failed_change(|_| {}, Err("backup failed".into()));
    assert_eq!(sent, 0);
    let blocked = |prepare: fn(&mut StandIn)| assert_eq!(failed_change(prepare, Ok(())).1, 0);
    blocked(|port| port.statuses[1].status.hardware = 5600);
    blocked(|port| port.statuses[1].status.firmware += 1);
    blocked(|port| alter(&mut port.reads[1], 3));
}

#[test]
fn an_interrupted_write_or_missing_or_different_read_back_stays_unconfirmed() {
    let uncertain = |prepare: fn(&mut StandIn)| {
        let (error, sent) = failed_change(prepare, Ok(()));
        assert!(error.starts_with(&change_unconfirmed()));
        assert_eq!(sent, 1);
    };
    uncertain(|port| port.refuse = true);
    uncertain(|port| port.reads.truncate(2));
    uncertain(|port| alter(&mut port.reads[2], SETTINGS_REPORT_LEN - 1));
}

#[test]
fn losing_a_second_turn_is_a_refusal_before_transfer() {
    let (error, sent) = failed_change(
        |port| {
            port.second_turn = Some(Err(io::Error::other(hidraw::Unsent("busy".into()))));
        },
        Ok(()),
    );
    assert_eq!(sent, 0);
    assert_eq!(error, "busy");
}

#[test]
fn a_software_sensor_sends_its_two_words_once_without_a_live_input() {
    for (hardware, index) in [(5600, 0), (6000, 7)] {
        let (status, settings, mut port) = reviewed(hardware, 1);
        let mut raw = settings.as_report().to_vec();
        let at = 0x177 + 5 * index;
        raw[at..at + 5].copy_from_slice(&[1, 0x13, 0x8B, 0x01, 0x2C]);
        let before = Settings::from_report(&raw).unwrap();
        let change = |fallback, timeout| FanChange::Software {
            index,
            fallback,
            timeout,
        };
        for (fallback, timeout) in [(5003, 90), (4210, 300), (4210, 90)] {
            let mut expected = raw.clone();
            expected[at + 1..at + 3].copy_from_slice(&i16::to_be_bytes(fallback));
            expected[at + 3..at + 5].copy_from_slice(&u16::to_be_bytes(timeout));
            let after = Settings::from_report(&expected).unwrap();
            check_report(
                status,
                &mut port,
                &before,
                &after,
                change(fallback, timeout),
            );
            check_report(status, &mut port, &after, &before, change(5003, 300));
        }
    }
}

#[test]
fn only_settings_that_still_read_back_as_written_are_saved_and_only_once() {
    assert_eq!(aquaero::SAVE_SETTINGS, [6, 0, 2, 0, 0, 0, 0]);
    for hardware in [5600, 6000] {
        let (status, written, mut port) = reviewed(hardware, 0);
        port.reads = [written.clone(), written.clone()].into();
        assert_eq!(save(&mut port, status, &written, || Ok(())), Ok(()));
        assert_eq!((port.saves, port.writes.len()), (1, 0));
        port.refuse = true;
        assert!(save(&mut port, status, &written, || Ok(())).is_err());
        assert_eq!((port.saves, port.writes.len()), (2, 0));
        for offset in 1..SETTINGS_REPORT_LEN {
            let (status, written, mut port) = reviewed(hardware, 0);
            alter(&mut port.reads[0], offset);
            let refused = save(&mut port, status, &written, || Ok(()));
            assert_eq!((refused, port.saves), (Err(settings_changed()), 0));
        }
    }
    let faults: [fn(&mut StandIn); 3] = [
        |port| port.statuses.clear(),
        |port| port.statuses[0].status.firmware += 1,
        |port| port.reads.clear(),
    ];
    for fault in faults {
        let (status, written, mut port) = reviewed(6000, 0);
        fault(&mut port);
        assert!(save(&mut port, status, &written, || Ok(())).is_err());
        assert_eq!(port.saves, 0);
    }
    for firmware in [2009, 2104, 2105] {
        let (mut status, written, mut port) = reviewed(6000, 0);
        status.firmware = firmware;
        port.statuses[0].status.firmware = firmware;
        port.reads = [written.clone()].into();
        assert_eq!(save(&mut port, status, &written, || Ok(())), Ok(()));
        assert_eq!(port.saves, 1);
    }
    for refused in 1..=2 {
        let (status, written, mut port) = reviewed(6000, 0);
        let checks = std::cell::Cell::new(0);
        let result = save(&mut port, status, &written, || {
            checks.set(checks.get() + 1);
            if checks.get() == refused {
                Err("changed".into())
            } else {
                Ok(())
            }
        });
        assert_eq!((result, port.saves), (Err("changed".into()), 0));
    }
}

#[test]
fn a_list_goes_out_as_one_report_while_every_chosen_source_has_a_reading() {
    for hardware in [5600, 6000] {
        for missing in [None, Some(3), Some(4)] {
            let (status, before, mut port) = reviewed(hardware, 0);
            let after = port.reads[2].clone();
            let result = write(
                &mut port,
                status,
                &before,
                &after,
                &[3, 4],
                |target| {
                    assert_eq!(target, &after);
                    Ok(())
                },
                |input, _| {
                    if input.is_some() && input == missing {
                        return Err(SettingsError::TargetMissing.to_string());
                    }
                    Ok(())
                },
            );
            if missing.is_some() {
                assert_eq!(result, Err(SettingsError::TargetMissing.to_string()));
                assert!(port.writes.is_empty());
            } else {
                assert_eq!(result, Ok(after.clone()));
                assert_eq!(port.writes, [after.as_report()]);
            }
        }
        let (status, before, mut port) = reviewed(hardware, 0);
        let mut report = readings(hardware).to_report(status.firmware, hardware);
        report[0x65 + 8..0x65 + 10].copy_from_slice(&[0x7F, 0xFF]);
        port.statuses[0] = Readings::from_report(&report).unwrap();
        let after = port.reads[2].clone();
        let refused = write(
            &mut port,
            status,
            &before,
            &after,
            &[3, 4],
            |_| panic!("no backup without a reading"),
            |_, _| Ok(()),
        );
        assert_eq!(refused, Err(SettingsError::TargetMissing.to_string()));
        assert!(port.writes.is_empty());
    }
}

#[test]
fn a_profile_is_kept_only_from_the_settings_that_were_shown() {
    let (status, shown, _) = reviewed(6000, 0);
    for profile in 1..=4 {
        let (_, _, mut port) = reviewed(6000, 0);
        assert_eq!(
            save_profile(&mut port, status, &shown, profile, || Ok(())),
            Ok(())
        );
        assert_eq!(port.commands, [[6, 0, 3, 0, 0, 0, profile - 1]]);
        assert!(port.writes.is_empty());
    }
    for profile in [0, 5, 255] {
        let (_, _, mut port) = reviewed(6000, 0);
        assert!(save_profile(&mut port, status, &shown, profile, || Ok(())).is_err());
        assert!(load(&mut port, status, &shown, profile).is_err());
        assert!(port.commands.is_empty());
    }
    let (_, _, mut port) = reviewed(6000, 0);
    port.reads = [port.reads[2].clone()].into();
    let changed = save_profile(&mut port, status, &shown, 1, || Ok(()));
    assert_eq!(changed, Err(settings_changed()));
    assert!(port.commands.is_empty());
}

fn load(
    port: &mut StandIn,
    status: Status,
    shown: &Settings,
    profile: u8,
) -> Result<(Settings, Readings), String> {
    let active = load_profile(port, status, shown, profile, |_| Ok(()), || Ok(()))?;
    loaded_profile(port, status, profile, active, || Ok(()))
}

#[test]
fn a_refused_load_keeps_the_undo_and_an_accepted_one_drops_it_right_before_the_command() {
    let (status, shown, _) = reviewed(6000, 0);
    for leaves in 0..3 {
        let (_, _, mut port) = reviewed(6000, 0);
        let (asked, dropped) = (Cell::new(0), Cell::new(false));
        let ready = |last_over: bool| {
            assert_eq!(last_over, dropped.get());
            if !last_over && asked.replace(asked.get() + 1) == leaves {
                return Err("the window was closed".to_owned());
            }
            Ok(())
        };
        let last = || {
            dropped.set(true);
            Ok(())
        };
        let result = load_profile(&mut port, status, &shown, 2, ready, last);
        assert_eq!(result.is_ok(), leaves == 2);
        assert_eq!(dropped.get(), leaves == 2);
        assert_eq!(port.commands.len(), usize::from(leaves == 2));
    }
    let (_, _, mut port) = reviewed(6000, 0);
    port.reads = [port.reads[2].clone()].into();
    let last = || panic!("the settings changed, so the undo stays");
    let changed = load_profile(&mut port, status, &shown, 2, |_| Ok(()), last);
    assert_eq!(changed, Err(settings_changed()));
    let (_, _, mut port) = reviewed(6000, 0);
    let last = || Err("the undo is still there".to_owned());
    assert!(load_profile(&mut port, status, &shown, 2, |_| Ok(()), last).is_err());
    assert!(port.commands.is_empty());
}

#[test]
fn a_loaded_profile_counts_once_the_aquaero_shows_its_number() {
    let on = |profile| {
        let mut shown = readings(6000);
        shown.profile = profile;
        shown
    };
    for (before, after, reads) in [(0, vec![0, 0, 1], 3), (1, vec![1, 1], 2)] {
        let (status, shown, mut port) = reviewed(6000, 0);
        let loaded = port.reads[2].clone();
        port.reads = [shown.clone(), loaded.clone()].into();
        port.statuses = [on(before)]
            .into_iter()
            .chain(after.into_iter().map(on))
            .collect();
        assert_eq!(port.statuses.len(), reads + 1);
        let result = load(&mut port, status, &shown, 2);
        assert_eq!(result, Ok((loaded, on(1))));
        assert_eq!(port.commands, [[6, 0, 4, 0, 0, 0, 1]]);
        assert!(port.statuses.is_empty() && port.writes.is_empty());
    }
}

#[test]
fn a_profile_that_never_shows_is_told_and_its_command_not_repeated() {
    let (status, shown, _) = reviewed(6000, 0);
    let mut other = readings(6000);
    other.status.firmware += 1;
    for statuses in [
        vec![readings(6000); 20],
        vec![readings(6000); 3],
        vec![readings(6000), other],
    ] {
        let (_, _, mut port) = reviewed(6000, 0);
        port.statuses = statuses.into();
        assert!(load(&mut port, status, &shown, 2).is_err());
        assert_eq!(port.commands.len(), 1);
        assert_eq!(port.reads.len(), 2);
    }
    let (_, _, mut port) = reviewed(6000, 0);
    port.refuse = true;
    assert!(load(&mut port, status, &shown, 2).is_err());
    assert_eq!(port.commands.len(), 1);
}

#[test]
fn the_clock_is_set_in_utc_and_an_aquaero_5_gets_none_of_these_commands() {
    let (status, shown, mut port) = reviewed(6000, 0);
    let now = || 1_230_768_000 + 0x0102_0304;
    assert_eq!(set_clock(&mut port, status, now, || Ok(())), Ok(()));
    assert_eq!(port.commands, [[6, 0x90, 0x88, 1, 2, 3, 4]]);
    let (_, _, mut port) = reviewed(6000, 0);
    assert!(set_clock(&mut port, status, || 1_230_767_999, || Ok(())).is_err());
    assert!(port.commands.is_empty());

    let (five, _, mut port) = reviewed(5600, 0);
    assert!(set_clock(&mut port, five, now, || Ok(())).is_err());
    assert!(save_profile(&mut port, five, &shown, 1, || Ok(())).is_err());
    assert!(load(&mut port, five, &shown, 1).is_err());
    assert!(port.commands.is_empty());
}
