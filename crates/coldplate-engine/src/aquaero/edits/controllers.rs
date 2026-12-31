use coldplate_ipc::aquaero::{
    PointChange, PointField, PresetChange, SharedPointChange, SharedPresetChange,
    SharedTargetChange, SourceChange, StartChange, TargetChange,
};
use coldplate_proto::aquaero::{Controller, Group, Settings, Status};

use super::{FanUndo, History};

pub(super) const PRESETS: History<PresetUndo> = History {
    pending: "preset.pending",
    confirmed: "preset.bin",
    reverse: reverse_preset,
};

pub(super) const TARGETS: History<TargetUndo> = History {
    pending: "target.pending",
    confirmed: "target.bin",
    reverse: reverse_target,
};

pub(super) const POINTS: History<PointUndo> = History {
    pending: "point.pending",
    confirmed: "point.bin",
    reverse: reverse_point,
};

pub(super) const STARTS: History<StartChange> = History {
    pending: "start.pending",
    confirmed: "start.bin",
    reverse: reverse_start,
};

pub(super) const SOURCES: History<SourceChange> = History {
    pending: "source.pending",
    confirmed: "source.bin",
    reverse: reverse_source,
};

fn reverse_point(before: &Settings, current: &Settings, status: Status) -> Option<PointUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let slot = old
        .curves
        .iter()
        .zip(&now.curves)
        .position(|(a, b)| a != b)?;
    let index = old.curves[slot]
        .points
        .iter()
        .zip(&now.curves[slot].points)
        .position(|(a, b)| a != b)?;
    let curve = (slot + 1) as u16;
    let point = (index + 1) as u16;
    let previous = old.curves[slot].points[index];
    let outputs = now
        .outputs
        .map(|o| matches!(o.controller, Controller::Curve {number, ..} if number == curve));
    let (field, hundredths) = if previous.power != now.curves[slot].points[index].power {
        (PointField::Output, previous.power)
    } else {
        (
            PointField::Temperature,
            u16::try_from(previous.temperature?).ok()?,
        )
    };
    let aquabus = now
        .aquabus
        .map(|c| matches!(c, Controller::Curve { number, .. } if number == curve));
    let mut fans = outputs.iter().enumerate().filter(|(_, used)| **used);
    let first = fans.next();
    let (restored, undo) = if first.is_none() || fans.next().is_some() || aquabus.contains(&true) {
        let restore = match field {
            PointField::Output => Settings::with_group_point,
            PointField::Temperature => Settings::with_group_point_temperature,
        };
        let group = Group { outputs, aquabus };
        (
            restore(current, model, group, curve, point, hundredths).ok()?,
            PointUndo::Shared((
                field,
                SharedPointChange {
                    outputs,
                    aquabus,
                    curve,
                    point,
                    hundredths,
                },
            )),
        )
    } else {
        let (fan, _) = first?;
        let restore = match field {
            PointField::Output => Settings::with_fan_point,
            PointField::Temperature => Settings::with_fan_point_temperature,
        };
        (
            restore(current, model, fan, curve, point, hundredths).ok()?,
            PointUndo::Single((
                field,
                PointChange {
                    output: (fan + 1) as u8,
                    curve,
                    point,
                    hundredths,
                },
            )),
        )
    };
    (restored == *before).then_some(undo)
}

fn reverse_start(before: &Settings, current: &Settings, status: Status) -> Option<StartChange> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .curves
        .iter()
        .zip(&now.curves)
        .position(|(a, b)| a.start != b.start)?;
    let curve = (index + 1) as u16;
    let hundredths = old.curves[index].start?;
    let follows = |c: Controller| matches!(c, Controller::Curve { number, .. } if number == curve);
    let outputs = now.outputs.map(|fan| follows(fan.controller));
    let aquabus = now.aquabus.map(follows);
    let restored = current
        .with_curve_start(model, Group { outputs, aquabus }, curve, hundredths)
        .ok()?;
    (restored == *before).then_some(StartChange {
        outputs,
        aquabus,
        curve,
        hundredths,
    })
}

fn reverse_source(before: &Settings, current: &Settings, status: Status) -> Option<SourceChange> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .curves
        .iter()
        .zip(&now.curves)
        .position(|(a, b)| a.source != b.source)?;
    let curve = (index + 1) as u16;
    let (from, to) = (now.curves[index].source, old.curves[index].source);
    let follows = |c: Controller| matches!(c, Controller::Curve { number, .. } if number == curve);
    let outputs = now.outputs.map(|fan| follows(fan.controller));
    let aquabus = now.aquabus.map(follows);
    let restored = current
        .with_curve_source(model, Group { outputs, aquabus }, curve, from, to)
        .ok()?;
    (restored == *before).then_some(SourceChange {
        outputs,
        aquabus,
        curve,
        from,
        to,
    })
}

type PointUndo = FanUndo<(PointField, PointChange), (PointField, SharedPointChange)>;
type TargetUndo = FanUndo<TargetChange, SharedTargetChange>;
type PresetUndo = FanUndo<PresetChange, SharedPresetChange>;

fn reverse_target(before: &Settings, current: &Settings, status: Status) -> Option<TargetUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .targets
        .iter()
        .zip(&now.targets)
        .position(|(a, b)| a.target != b.target)?;
    let pid = (index + 1) as u16;
    let hundredths = old.targets[index].target?;
    let outputs = now
        .outputs
        .map(|fan| matches!(fan.controller, Controller::Pid { number, .. } if number == pid));
    let aquabus = now
        .aquabus
        .map(|c| matches!(c, Controller::Pid { number, .. } if number == pid));
    let mut fans = outputs.iter().enumerate().filter(|(_, used)| **used);
    let first = fans.next();
    let (restored, undo) = if first.is_none() || fans.next().is_some() || aquabus.contains(&true) {
        (
            current
                .with_group_target(model, Group { outputs, aquabus }, pid, hundredths)
                .ok()?,
            TargetUndo::Shared(SharedTargetChange {
                outputs,
                aquabus,
                pid,
                hundredths,
            }),
        )
    } else {
        let (fan, _) = first?;
        (
            current.with_fan_target(model, fan, pid, hundredths).ok()?,
            TargetUndo::Single(TargetChange {
                output: (fan + 1) as u8,
                pid,
                hundredths,
            }),
        )
    };
    (restored == *before).then_some(undo)
}

fn reverse_preset(before: &Settings, current: &Settings, status: Status) -> Option<PresetUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .presets
        .iter()
        .zip(&now.presets)
        .position(|(a, b)| a != b)?;
    let preset = (index + 1) as u16;
    let hundredths = old.presets[index];
    let outputs = now
        .outputs
        .map(|fan| matches!(fan.controller, Controller::Preset { number, .. } if number == preset));
    let aquabus = now
        .aquabus
        .map(|c| matches!(c, Controller::Preset { number, .. } if number == preset));
    let mut fans = outputs.iter().enumerate().filter(|(_, used)| **used);
    let first = fans.next();
    let (restored, undo) = if first.is_none() || fans.next().is_some() || aquabus.contains(&true) {
        (
            current
                .with_group_preset(model, Group { outputs, aquabus }, preset, hundredths)
                .ok()?,
            PresetUndo::Shared(SharedPresetChange {
                outputs,
                aquabus,
                preset,
                hundredths,
            }),
        )
    } else {
        let (fan, _) = first?;
        (
            current
                .with_fan_preset(model, fan, preset, hundredths)
                .ok()?,
            PresetUndo::Single(PresetChange {
                output: (fan + 1) as u8,
                preset,
                hundredths,
            }),
        )
    };
    (restored == *before).then_some(undo)
}

#[cfg(test)]
mod tests {
    use super::super::tests::reports;
    use super::super::{MODES, checked, folder, previous};
    use super::*;
    use coldplate_device::aquaero::FanChange;
    use coldplate_ipc::Request;
    use coldplate_ipc::aquaero::{
        PointChange, PointField, PresetChange, SharedPointChange, SharedPresetChange,
        SharedTargetChange, Snapshot, SourceChange, StartChange, TargetChange,
    };
    use coldplate_proto::aquaero::{
        Group, OUTPUT_COUNT, OutputMode, SETTINGS_REPORT_LEN, Settings, Status,
    };
    use std::fs;

    #[test]
    fn preset_undo_survives_a_restart_only_for_the_same_report_and_one_fan() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x005eu16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x560..0x562].copy_from_slice(&7850u16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_fan_preset(model, 3, 3, 6123).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            PRESETS.keep(&dir, &before, &after, status).unwrap();
            let undo = PresetChange {
                output: 4,
                preset: 3,
                hundredths: 7850,
            };
            assert_eq!(
                PRESETS.previous(&dir, &after, status),
                Some(PresetUndo::Single(undo))
            );
            assert_eq!(PRESETS.previous(&dir, &before, status), None);
            assert_eq!(MODES.previous(&dir, &after, status), None);
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
            let mode = after.with_modes(&[(3, OutputMode::Pwm)], model).unwrap();
            MODES.keep(&dir, &after, &mode, status).unwrap();
            MODES.confirm(&dir).unwrap();
            assert_eq!(PRESETS.previous(&dir, &mode, status), None);
            assert_eq!(
                PRESETS.previous(&dir, &after, status),
                Some(PresetUndo::Single(undo))
            );
            let mut pair = [before.as_report(), after.as_report()].concat();
            assert_eq!(MODES.undo(&pair, &after, status), None);
            pair[3] ^= 1;
            assert_eq!(PRESETS.undo(&pair, &after, status), None);
            PRESETS.keep(&dir, &after, &before, status).unwrap();
            PRESETS.confirm(&dir).unwrap();
            assert_eq!(
                PRESETS.previous(&dir, &before, status),
                Some(PresetUndo::Single(PresetChange {
                    hundredths: 6123,
                    ..undo
                }))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn shared_preset_history_requires_the_same_report_and_all_followers() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            let outputs = [true, false, true, true];
            for (i, active) in outputs.iter().enumerate() {
                if *active {
                    let start = 0x21C + i * 20;
                    bytes[start..start + 2].copy_from_slice(&0x005eu16.to_be_bytes());
                    bytes[start - 10..start - 8].copy_from_slice(&10000u16.to_be_bytes());
                }
            }
            bytes[0x560..0x562].copy_from_slice(&7850u16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_shared_preset(model, outputs, 3, 6123).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "shared", status);
            PRESETS.keep(&dir, &before, &after, status).unwrap();
            let undo = SharedPresetChange {
                outputs,
                preset: 3,
                hundredths: 7850,
                aquabus: Default::default(),
            };
            let mut shown = Snapshot::read(status.into(), &after).unwrap();
            previous(&dir, &after, status, &mut shown);
            assert_eq!(shown.previous_shared_preset, Some(undo));
            assert_eq!(shown.previous_preset, None);
            assert_eq!(PRESETS.previous(&dir, &before, status), None);
            let mut pair = [before.as_report(), after.as_report()].concat();
            for changed in [3, 0x21C, 0x25a, 0x55C, SETTINGS_REPORT_LEN - 1] {
                pair[changed] ^= 1;
                assert_eq!(PRESETS.undo(&pair, &after, status), None);
                pair[changed] ^= 1;
            }
            PRESETS.confirm(&dir).unwrap();
            assert_eq!(
                PRESETS.previous(&dir, &after, status),
                Some(PresetUndo::Shared(undo))
            );
            let restored = after
                .with_shared_preset(model, outputs, undo.preset, undo.hundredths)
                .unwrap();
            assert_eq!(restored, before);
            PRESETS.keep(&dir, &after, &restored, status).unwrap();
            assert_eq!(
                PRESETS.previous(&dir, &restored, status),
                Some(PresetUndo::Shared(SharedPresetChange {
                    hundredths: 6123,
                    ..undo
                }))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    fn identical_curves() -> (Status, Vec<u8>) {
        let (status, blank, _) = reports(6000, 3);
        let mut bytes = blank.as_report().to_vec();
        for index in 0..12 {
            let start = 0x21C + index * 20;
            bytes[start..start + 2].fill(0xff);
        }
        bytes[0x21c..0x21e].copy_from_slice(&0x0058u16.to_be_bytes());
        bytes[0x258..0x25a].copy_from_slice(&0x005bu16.to_be_bytes());
        bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
        for start in [0x61c, 0x6e8] {
            bytes[start + 2..start + 4].copy_from_slice(&2000i16.to_be_bytes());
            for i in 0..16 {
                let pos = start + 4 + 2 * i;
                bytes[pos..pos + 2].copy_from_slice(&(1500 + 200 * i as u16).to_be_bytes());
                bytes[pos + 32..pos + 34].copy_from_slice(&(1000 + 600 * i as u16).to_be_bytes());
            }
        }
        (status, bytes)
    }

    #[test]
    fn after_restart_the_last_temperature_and_an_interior_edit_share_one_undo() {
        let (status, mut bytes) = identical_curves();
        bytes[0x212..0x214].copy_from_slice(&10000u16.to_be_bytes());
        bytes[0x230..0x232].copy_from_slice(&0x005bu16.to_be_bytes());
        bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
        let outputs = [false, true, false, true];
        let model = status.model().unwrap();
        let before = Settings::from_report(&bytes).unwrap();
        let first = before
            .with_fan_point_temperature(model, 0, 1, 16, 4340)
            .unwrap();
        let second = first
            .with_shared_point_temperature(model, outputs, 4, 16, 10000)
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "fans", status);
        POINTS.keep(&dir, &before, &first, status).unwrap();
        POINTS.keep(&dir, &first, &second, status).unwrap();
        let mut shown = Snapshot::read(status.into(), &first).unwrap();
        previous(&dir, &first, status, &mut shown);
        assert_eq!(
            shown.previous_point_temperature,
            Some(PointChange {
                output: 1,
                curve: 1,
                point: 16,
                hundredths: 4500,
            })
        );
        assert_eq!(shown.previous_shared_point_temperature, None);
        let shared = SharedPointChange {
            outputs,
            curve: 4,
            point: 16,
            hundredths: 4500,
            aquabus: Default::default(),
        };
        previous(&dir, &second, status, &mut shown);
        assert_eq!(shown.previous_shared_point_temperature, Some(shared));
        assert_eq!(shown.previous_point_temperature, None);
        assert_eq!(reverse_point(&before, &second, status), None);
        POINTS.confirm(&dir).unwrap();
        let interior = second.with_fan_point(model, 0, 1, 15, 9401).unwrap();
        POINTS.keep(&dir, &second, &interior, status).unwrap();
        previous(&dir, &second, status, &mut shown);
        assert_eq!(shown.previous_shared_point_temperature, Some(shared));
        previous(&dir, &interior, status, &mut shown);
        assert_eq!(shown.previous_shared_point_temperature, None);
        assert_eq!(shown.previous_point.unwrap().point, 15);
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn shared_point_undo_matches_the_exact_report_across_fields_and_pending_writes() {
        let (status, mut bytes) = identical_curves();
        bytes[0x230..0x232].copy_from_slice(&0x005bu16.to_be_bytes());
        bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
        bytes[0x212..0x214].copy_from_slice(&10000u16.to_be_bytes());
        let outputs = [false, true, false, true];
        let before = Settings::from_report(&bytes).unwrap();
        let model = status.model().unwrap();
        let after = before
            .with_shared_point(model, outputs, 4, 15, 9401)
            .unwrap();
        let moved = after
            .with_shared_point_temperature(model, outputs, 4, 15, 4321)
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "shared", status);
        POINTS.keep(&dir, &before, &after, status).unwrap();
        POINTS.confirm(&dir).unwrap();
        POINTS.keep(&dir, &after, &moved, status).unwrap();
        let undo = SharedPointChange {
            outputs,
            curve: 4,
            point: 15,
            hundredths: 9400,
            aquabus: Default::default(),
        };
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_shared_point, Some(undo));
        assert_eq!(shown.previous_point, None);
        previous(&dir, &moved, status, &mut shown);
        assert_eq!(
            shown.previous_shared_point_temperature,
            Some(SharedPointChange {
                hundredths: 4300,
                ..undo
            })
        );
        assert_eq!(shown.previous_shared_point, None);
        assert_eq!(shown.previous_point_temperature, None);
        assert_eq!(reverse_point(&before, &moved, status), None);
        let mut pair = fs::read(dir.join("point.pending")).unwrap();
        for offset in [6, 0x231, 0x643, 0x727, SETTINGS_REPORT_LEN - 1] {
            pair[offset] ^= 1;
            assert_eq!(POINTS.undo(&pair, &moved, status), None);
            pair[offset] ^= 1;
        }
        POINTS.confirm(&dir).unwrap();
        let single = moved.with_fan_point(model, 0, 1, 15, 9401).unwrap();
        POINTS.keep(&dir, &moved, &single, status).unwrap();
        previous(&dir, &single, status, &mut shown);
        assert_eq!(shown.previous_point.unwrap().output, 1);
        assert_eq!(shown.previous_shared_point_temperature, None);
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn point_undo_after_restart_matches_the_curve_and_point_even_with_identical_curves() {
        let (status, mut bytes) = identical_curves();
        bytes[0x6ea..0x6ec].copy_from_slice(&1700i16.to_be_bytes());
        let before = Settings::from_report(&bytes).unwrap();
        let first = before
            .with_fan_point(status.model().unwrap(), 3, 4, 1, 1)
            .unwrap();
        assert_eq!(
            reverse_point(&before, &first, status),
            Some(PointUndo::Single((
                PointField::Output,
                PointChange {
                    output: 4,
                    curve: 4,
                    point: 1,
                    hundredths: 1000
                }
            )))
        );
        let after = before
            .with_fan_point(status.model().unwrap(), 3, 4, 15, 9401)
            .unwrap();
        assert_eq!(reverse_target(&before, &after, status), None);
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "demo", status);
        POINTS.keep(&dir, &before, &after, status).unwrap();
        let undo = (
            PointField::Output,
            PointChange {
                output: 4,
                curve: 4,
                point: 15,
                hundredths: 9400,
            },
        );
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(undo))
        );
        assert_eq!(POINTS.previous(&dir, &before, status), None);
        POINTS.confirm(&dir).unwrap();
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(undo))
        );
        let pair = fs::read(dir.join("point.bin")).unwrap();
        assert_eq!(TARGETS.undo(&pair, &after, status), None);
        assert_eq!(PRESETS.undo(&pair, &after, status), None);
        assert_eq!(MODES.undo(&pair, &after, status), None);
        for offset in [6, 0x643, 0x709, 0x727, SETTINGS_REPORT_LEN - 1] {
            let mut changed = pair.clone();
            changed[offset] ^= 1;
            assert_eq!(POINTS.undo(&changed, &after, status), None);
        }
        let other = after
            .with_fan_point_temperature(status.model().unwrap(), 3, 4, 15, 4321)
            .unwrap();
        assert_eq!(reverse_point(&before, &other, status), None);
        assert_eq!(reverse_point(&other, &before, status), None);
        let restore = (
            PointField::Temperature,
            PointChange {
                output: 4,
                curve: 4,
                point: 15,
                hundredths: 4321,
            },
        );
        POINTS.keep(&dir, &other, &after, status).unwrap();
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(restore))
        );
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        shown.previous_point = Some(undo.1);
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_point, None);
        assert_eq!(shown.previous_point_temperature, Some(restore.1));
        POINTS.keep(&dir, &after, &before, status).unwrap();
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(restore))
        );
        previous(&dir, &before, status, &mut shown);
        assert_eq!(shown.previous_point_temperature, None);
        assert_eq!(shown.previous_point.unwrap().hundredths, 9401);
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn after_restart_a_target_can_only_be_undone_to_the_exact_old_report() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x0047u16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x60e..0x610].copy_from_slice(&3500i16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let after = before
                .with_fan_target(status.model().unwrap(), 3, 8, 3250)
                .unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            TARGETS.keep(&dir, &before, &after, status).unwrap();
            let undo = TargetChange {
                output: 4,
                pid: 8,
                hundredths: 3500,
            };
            assert_eq!(
                TARGETS.previous(&dir, &after, status),
                Some(TargetUndo::Single(undo))
            );
            assert_eq!(TARGETS.previous(&dir, &before, status), None);
            TARGETS.confirm(&dir).unwrap();
            assert_eq!(
                TARGETS.previous(&dir, &after, status),
                Some(TargetUndo::Single(undo))
            );
            let mut pair = fs::read(dir.join("target.bin")).unwrap();
            assert_eq!(PRESETS.undo(&pair, &after, status), None);
            assert_eq!(MODES.undo(&pair, &after, status), None);
            pair[0x610] ^= 1;
            assert_eq!(TARGETS.undo(&pair, &after, status), None);
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn undo_after_restart_on_a_virtual_sensor_restores_every_byte() {
        for source in [0x18u8, 0x19] {
            let (status, mut bytes) = identical_curves();
            let model = status.model().unwrap();
            bytes[0x6e8..0x6ea].copy_from_slice(&[0, source]);
            bytes[0x230..0x232].copy_from_slice(&0x0047u16.to_be_bytes());
            bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x60c..0x610].copy_from_slice(&[0, source, 0x03, 0x20]);
            let before = Settings::from_report(&bytes).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "virtual", status);
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                previous(&dir, settings, status, &mut shown);
                shown
            };

            let after = before.with_fan_target(model, 1, 8, 900).unwrap();
            TARGETS.keep(&dir, &before, &after, status).unwrap();
            TARGETS.confirm(&dir).unwrap();
            let undo = shown(&after).previous_target.unwrap();
            assert_eq!((undo.output, undo.pid, undo.hundredths), (2, 8, 800));
            let restored = after.with_fan_target(model, 1, 8, undo.hundredths).unwrap();
            assert_eq!(restored.as_report(), bytes);

            let after = before.with_fan_point(model, 3, 4, 15, 9401).unwrap();
            POINTS.keep(&dir, &before, &after, status).unwrap();
            POINTS.confirm(&dir).unwrap();
            let undo = shown(&after).previous_point.unwrap();
            let restored = after
                .with_fan_point(model, 3, undo.curve, undo.point, undo.hundredths)
                .unwrap();
            assert_eq!(restored.as_report(), bytes);

            let mut other = after.as_report().to_vec();
            other[0x6e9] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(shown(&other).previous_point, None);
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn shared_target_history_matches_the_pid_number_and_requires_an_exact_inverse() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            let outputs = [false, true, true, true];
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
                if outputs.get(index) == Some(&true) {
                    bytes[start..start + 2].copy_from_slice(&0x0047u16.to_be_bytes());
                    bytes[start - 10..start - 8].copy_from_slice(&10000u16.to_be_bytes());
                }
            }
            for start in [0x59e, 0x60e] {
                bytes[start..start + 2].copy_from_slice(&3500i16.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            let after = before
                .with_shared_target(status.model().unwrap(), outputs, 8, 3250)
                .unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "shared", status);
            TARGETS.keep(&dir, &before, &after, status).unwrap();
            let undo = SharedTargetChange {
                outputs,
                pid: 8,
                hundredths: 3500,
                aquabus: Default::default(),
            };
            let mut shown = Snapshot::read(status.into(), &after).unwrap();
            previous(&dir, &after, status, &mut shown);
            assert_eq!(shown.previous_shared_target, Some(undo));
            assert_eq!(shown.previous_target, None);
            TARGETS.confirm(&dir).unwrap();
            let mut pair = fs::read(dir.join("target.bin")).unwrap();
            for offset in [3, 0x231, 0x59e, 0x60d, 0x610, SETTINGS_REPORT_LEN - 1] {
                pair[offset] ^= 1;
                assert_eq!(TARGETS.undo(&pair, &after, status), None);
                pair[offset] ^= 1;
            }
            TARGETS.keep(&dir, &after, &before, status).unwrap();
            assert_eq!(
                TARGETS.previous(&dir, &after, status),
                Some(TargetUndo::Shared(undo))
            );
            assert_eq!(
                TARGETS.previous(&dir, &before, status),
                Some(TargetUndo::Shared(SharedTargetChange {
                    hundredths: 3250,
                    ..undo
                }))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn undo_after_restart_keeps_the_aquabus_followers_and_restores_every_byte() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let model = status.model().unwrap();
            let mut bytes = blank.as_report().to_vec();
            for (fan, id) in [(1, 0x005eu16), (7, 0x0041), (8, 0x005e)] {
                let block = 0x20C + 20 * fan;
                bytes[block + 6..block + 8].copy_from_slice(&10000u16.to_be_bytes());
                bytes[block + 0x10..block + 0x12].copy_from_slice(&id.to_be_bytes());
            }
            for index in [0, 2, 3, 4, 5, 6, 9, 10, 11] {
                let block = 0x20C + 20 * index;
                bytes[block + 0x10..block + 0x12].fill(0xff);
            }
            bytes[0x560..0x562].copy_from_slice(&3500u16.to_be_bytes());
            bytes[0x5ae..0x5b0].copy_from_slice(&1300i16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let fan_two = [false, true, false, false];
            let slot = |n: usize| std::array::from_fn(|i| i + 5 == n);
            let preset = Group {
                outputs: fan_two,
                aquabus: slot(9),
            };
            let pid = Group {
                outputs: [false; OUTPUT_COUNT],
                aquabus: slot(8),
            };
            let lowered = before.with_group_preset(model, preset, 3, 2500).unwrap();
            let raised = before.with_group_target(model, pid, 2, 1500).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "bus", status);
            PRESETS.keep(&dir, &before, &lowered, status).unwrap();
            TARGETS.keep(&dir, &before, &raised, status).unwrap();
            PRESETS.confirm(&dir).unwrap();
            TARGETS.confirm(&dir).unwrap();
            let undo = SharedPresetChange {
                outputs: fan_two,
                aquabus: slot(9),
                preset: 3,
                hundredths: 3500,
            };
            assert_eq!(
                PRESETS.previous(&dir, &lowered, status),
                Some(PresetUndo::Shared(undo))
            );
            let target = SharedTargetChange {
                outputs: [false; OUTPUT_COUNT],
                aquabus: slot(8),
                pid: 2,
                hundredths: 1300,
            };
            assert_eq!(
                TARGETS.previous(&dir, &raised, status),
                Some(TargetUndo::Shared(target))
            );
            let back = lowered.with_group_preset(model, preset, 3, 3500).unwrap();
            assert_eq!(back.as_report(), bytes);
            let back = raised.with_group_target(model, pid, 2, 1300).unwrap();
            assert_eq!(back.as_report(), bytes);
            let mut shown = Snapshot::read(status.into(), &raised).unwrap();
            previous(&dir, &raised, status, &mut shown);
            assert_eq!(shown.previous_shared_target, Some(target));
            let mut pair = fs::read(dir.join("preset.bin")).unwrap();
            for offset in [
                0x2bb,
                0x2bd,
                SETTINGS_REPORT_LEN - 1,
                SETTINGS_REPORT_LEN + 0x560,
            ] {
                pair[offset] ^= 1;
                assert_eq!(PRESETS.undo(&pair, &lowered, status), None);
                pair[offset] ^= 1;
            }
        }
    }

    #[test]
    fn a_curve_start_undo_survives_a_restart_beside_the_point_history() {
        for shared in [false, true] {
            let (status, mut bytes) = identical_curves();
            bytes[0x212..0x214].copy_from_slice(&10000u16.to_be_bytes());
            if shared {
                bytes[0x230..0x232].copy_from_slice(&0x005bu16.to_be_bytes());
                bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
            }
            let model = status.model().unwrap();
            let outputs = [false, shared, false, true];
            let original = Settings::from_report(&bytes).unwrap();
            let before = original.with_fan_point(model, 0, 1, 15, 9401).unwrap();
            let group = Group::local(outputs);
            let after = before.with_curve_start(model, group, 4, 1500).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "start", status);
            POINTS.keep(&dir, &original, &before, status).unwrap();
            POINTS.confirm(&dir).unwrap();
            STARTS.keep(&dir, &before, &after, status).unwrap();
            let undo = StartChange {
                outputs,
                aquabus: Default::default(),
                curve: 4,
                hundredths: 2000,
            };
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                previous(&dir, settings, status, &mut shown);
                shown
            };
            for confirmed in [false, true] {
                if confirmed {
                    STARTS.confirm(&dir).unwrap();
                }
                assert_eq!(shown(&after).previous_start, Some(undo));
                assert_eq!(shown(&after).previous_point, None);
                assert_eq!(shown(&before).previous_start, None);
                assert!(shown(&before).previous_point.is_some());
            }
            let mut other = after.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(shown(&other).previous_start, None);
            assert_eq!(reverse_start(&original, &after, status), None);
            let restored = after.with_curve_start(model, group, 4, 2000).unwrap();
            assert_eq!(restored, before);
            STARTS.keep(&dir, &after, &restored, status).unwrap();
            STARTS.confirm(&dir).unwrap();
            assert!(shown(&restored).previous_point.is_some());
            assert_eq!(
                shown(&restored).previous_start,
                Some(StartChange {
                    hundredths: 1500,
                    ..undo
                })
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn a_curve_returns_to_its_source_after_a_restart_but_not_once_a_fan_would_lose_it() {
        for (old, fan) in [(0x15u16, true), (0x15, false), (0xffff, false)] {
            let (status, blank, _) = reports(6000, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x660..0x662].copy_from_slice(&old.to_be_bytes());
            bytes[0x662..0x664].copy_from_slice(&3000u16.to_be_bytes());
            for i in 0..16u16 {
                let at = 0x664 + 2 * usize::from(i);
                bytes[at..at + 2].copy_from_slice(&(2000 + 400 * i).to_be_bytes());
                bytes[at + 32..at + 34].copy_from_slice(&(600 * i).to_be_bytes());
            }
            bytes[0x262..0x264].copy_from_slice(&10_000u16.to_be_bytes());
            if fan {
                bytes[0x26c..0x26e].copy_from_slice(&[0, 0x59]);
            }
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let aquabus = std::array::from_fn(|slot| fan && slot == 0);
            let group = Group {
                aquabus,
                ..Group::default()
            };
            let after = before
                .with_curve_source(model, group, 2, old, 0x18)
                .unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "source", status);
            SOURCES.keep(&dir, &before, &after, status).unwrap();
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                shown.writable = true;
                shown.set_sources([Some(3000); coldplate_proto::aquaero::SOURCE_COUNT]);
                previous(&dir, settings, status, &mut shown);
                shown
            };
            let undo = SourceChange {
                outputs: [false; OUTPUT_COUNT],
                aquabus,
                curve: 2,
                from: 0x18,
                to: old,
            };
            for confirmed in [false, true] {
                if confirmed {
                    SOURCES.confirm(&dir).unwrap();
                }
                assert_eq!(shown(&after).previous_source, Some(undo));
                assert_eq!(shown(&before).previous_source, None);
            }
            let request = Request::SetAquaeroSource {
                serial: String::new(),
                query: 2,
                edit: coldplate_ipc::aquaero::SourceEdit {
                    review: 1,
                    change: undo,
                    fans_only: true,
                    slots_checked: true,
                },
            };
            let Ok(FanChange::Source {
                curve, from, to, ..
            }) = checked(&request, &shown(&after))
            else {
                panic!("the way back is allowed");
            };
            let restored = after.with_curve_source(model, group, curve, from, to);
            assert_eq!(restored.as_ref(), Ok(&before));
            let mut used = after.as_report().to_vec();
            used[0x280..0x282].copy_from_slice(&[0, 0x59]);
            used[0x276..0x278].copy_from_slice(&10_000u16.to_be_bytes());
            let used = Settings::from_report(&used).unwrap();
            assert_eq!(shown(&used).previous_source, None);
            assert!(checked(&request, &shown(&used)).is_err());
        }
    }
}
