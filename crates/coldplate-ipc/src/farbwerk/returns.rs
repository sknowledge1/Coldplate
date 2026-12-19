use coldplate_proto::farbwerk360::{Controller, Settings};

use super::{
    Edit, Slot, apply_edit, as_number, copyable, gapless, invalid, placed, unknown_layout,
};
use crate::hex;
use crate::i18n::{tr, trf};

pub(super) fn returned(before: &Settings, after: &Settings) -> Option<Controller> {
    let count = gapless(before)?;
    let led = Controller::new(count)?;
    let kept: Vec<_> = after
        .placements()?
        .into_iter()
        .filter(|route| route.controller != led)
        .collect();
    (gapless(after)? == count + 1
        && before.changed_records(after)? == [led]
        && copyable(after, led)
        && kept == before.placements()?)
    .then_some(led)
}

pub fn put_back(before: &Settings, backup: &Settings) -> Result<Settings, String> {
    let count = gapless(before).ok_or_else(unknown_layout)?;
    let led = Controller::new(count).ok_or_else(|| tr("All 20 LED controllers are in use."))?;
    if !placed(backup).any(|other| other == led) {
        return Err(trf(
            "The backup holds no LED controller {0} to put back.",
            &[&led.number()],
        ));
    }
    if !copyable(backup, led) {
        return Err(tr(
            "Coldplate can put back only an LED controller with a known effect that follows no sensor.",
        ));
    }
    let mut after = before.clone();
    after.put_back(led, backup).map_err(|_| invalid())?;
    if returned(before, &after) != Some(led) || super::slot_change(&after, before).is_none() {
        return Err(invalid());
    }
    Ok(after)
}

pub fn put_back_edit(
    before: &Settings,
    backup: &Settings,
    read: u32,
) -> Result<(Settings, Edit), String> {
    let after = put_back(before, backup)?;
    let led = returned(before, &after).ok_or_else(invalid)?;
    let edit = Edit {
        read,
        changes: Vec::new(),
        slot: Some(Slot::Return {
            led: as_number(led),
        }),
        backup: Some(hex::encode(backup.as_report())),
    };
    (apply_edit(before, None, &edit)? == after)
        .then_some((after, edit))
        .ok_or_else(invalid)
}

pub(super) fn apply(before: &Settings, backup: Option<&str>, led: u8) -> Result<Settings, String> {
    let backup =
        Settings::from_report(&hex::decode(backup.ok_or_else(invalid)?).ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
    let after = put_back(before, &backup)?;
    (returned(before, &after).map(as_number) == Some(led))
        .then_some(after)
        .ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use serde::Deserialize;

    use super::super::backup::{Page, Target};
    use super::super::tests::{gapless_layout, led};
    use super::super::{Snapshot, edit, remove, slot_change, slot_undo};
    use super::*;
    use crate::SettingChange;

    fn target() -> Target {
        Target {
            serial: "00000-00004".into(),
            firmware: 1025,
            demo: false,
        }
    }

    fn removed(bytes: &[u8]) -> Vec<u8> {
        let mut device = remove(&Settings::from_report(bytes).unwrap(), led(3))
            .unwrap()
            .as_report()
            .to_vec();
        device[159 + 30] = 0x55;
        device[159 + 50] = 0x66;
        seal_report(&mut device);
        device
    }

    #[test]
    fn a_backup_puts_back_a_removed_unique_controller_and_undo_restores_every_byte() {
        let saved = gapless_layout();
        let file = target()
            .open(
                &target()
                    .backup(&Settings::from_report(&saved).unwrap())
                    .unwrap(),
            )
            .unwrap();
        let bytes = removed(&saved);
        let before = Settings::from_report(&bytes).unwrap();
        assert!(file.puts_back(&before));
        assert!(file.settings(&before, Page::Rgbpx).is_err());
        let (after, forward) = file.put_back(&before, 9).unwrap();
        let mut expected = bytes.clone();
        expected[159..229].copy_from_slice(&saved[159..229]);
        expected[1419..1428].copy_from_slice(&[3, 0, 15, 1, 0, 0, 2, 2, 30]);
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        assert_eq!(after.as_report(), saved);
        let json = serde_json::to_string(&forward).unwrap();
        assert!(
            json.starts_with(r#"{"read":9,"changes":[],"slot":{"return":{"led":3}},"backup":""#)
        );
        let sent: Edit = serde_json::from_str(&json).unwrap();
        assert_eq!(apply_edit(&before, None, &sent).as_ref(), Ok(&after));
        assert!(!file.puts_back(&after));
        assert_eq!(file.settings(&after, Page::Rgbpx), Ok(None));
        assert_eq!(slot_change(&before, &after), Some(Slot::Return { led: 3 }));
        let undo = Slot::Undo { led: 3 };
        assert_eq!(slot_undo(&after, &before), Some(undo));
        let kept = serde_json::to_string(&Snapshot::new(1025, &after, Some(&before))).unwrap();
        let restarted: Snapshot = serde_json::from_str(&kept).unwrap();
        let previous = restarted.restore(&after).unwrap();
        let back = edit(&after, &before, Some(&previous), 10, Some(undo)).unwrap();
        assert_eq!(
            apply_edit(&after, Some(&previous), &back)
                .unwrap()
                .as_report(),
            bytes
        );
        assert!(apply_edit(&after, None, &back).is_err());
    }

    #[test]
    fn a_preview_shows_only_the_next_removed_controller_and_what_will_stay() {
        let saved = gapless_layout();
        let backup = Settings::from_report(&saved).unwrap();
        let file = target().open(&target().backup(&backup).unwrap()).unwrap();
        let one_missing = Settings::from_report(&removed(&saved)).unwrap();
        let two_missing = remove(&one_missing, led(2)).unwrap();
        let first = file.preview_put_back(&two_missing).unwrap();
        assert_eq!(first.route.controller, led(2));
        assert_eq!((first.route.strip, first.route.first_led), (2, 30));
        assert!(first.keeps_other_values);
        let (after, _) = file.put_back(&two_missing, 1).unwrap();
        assert_eq!(after, one_missing);
        let next = file.preview_put_back(&after).unwrap();
        assert_eq!(next.route.controller, led(3));
        assert_eq!((next.route.strip, next.route.first_led), (0, 15));
        assert!(!next.keeps_other_values);
        assert!(file.preview_put_back(&backup).is_err());
        for offset in [17, 229 + 48] {
            let mut bytes = removed(&saved);
            bytes[offset] ^= 1;
            seal_report(&mut bytes);
            let current = Settings::from_report(&bytes).unwrap();
            assert!(file.preview_put_back(&current).unwrap().keeps_other_values);
        }
    }

    #[test]
    fn a_put_back_refuses_unknown_records_occupied_slots_and_altered_requests() {
        let saved = gapless_layout();
        let bytes = removed(&saved);
        let before = Settings::from_report(&bytes).unwrap();
        let backup = Settings::from_report(&saved).unwrap();
        for (offset, value) in [(159 + 4, 0x40), (159 + 6, 0), (160, 0x06), (159 + 23, 101)] {
            let mut changed = saved.clone();
            changed[offset] = value;
            seal_report(&mut changed);
            let other = Settings::from_report(&changed).unwrap();
            assert!(put_back(&before, &other).is_err(), "backup offset {offset}");
        }
        for (offset, value) in [(159, 0x0f), (160, 0x01), (299, 0x0f), (1598, 1), (0x641, 1)] {
            let mut changed = bytes.clone();
            changed[offset] = value;
            seal_report(&mut changed);
            let device = Settings::from_report(&changed).unwrap();
            assert!(
                put_back(&device, &backup).is_err(),
                "device offset {offset}"
            );
        }
        let mut gap = Settings::from_report(&saved).unwrap();
        gap.remove(led(2)).unwrap();
        assert!(put_back(&gap, &backup).is_err());
        let same = target().open(&target().backup(&gap).unwrap()).unwrap();
        assert!(!same.puts_back(&gap));
        assert_eq!(same.settings(&gap, Page::Rgbpx), Ok(None));
        assert!(put_back(&before, &before).is_err());
        assert!(put_back(&backup, &backup).is_err());
        let mut full = saved;
        full[1419..1479].fill(0);
        let mut table = Vec::new();
        for number in 1..=20u8 {
            full.copy_within(19..89, 19 + 70 * usize::from(number - 1));
            table.extend([21 - number, 0, 0]);
        }
        full[1419..1479].copy_from_slice(&table);
        seal_report(&mut full);
        let full = Settings::from_report(&full).unwrap();
        assert!(put_back(&full, &backup).is_err());

        let (_, good) = put_back_edit(&before, &backup, 4).unwrap();
        let named = vec![SettingChange {
            name: "rgbpx.brightness".into(),
            value: 9,
        }];
        let mut damaged = good.backup.clone().unwrap();
        damaged.replace_range(0..2, "04");
        for altered in [
            Edit {
                backup: None,
                ..good.clone()
            },
            Edit {
                slot: Some(Slot::Return { led: 4 }),
                ..good.clone()
            },
            Edit {
                slot: Some(Slot::Duplicate { from: 1 }),
                ..good.clone()
            },
            Edit {
                slot: None,
                ..good.clone()
            },
            Edit {
                changes: named,
                ..good.clone()
            },
            Edit {
                backup: Some(damaged),
                ..good.clone()
            },
            Edit {
                backup: Some(hex::encode(before.as_report())),
                ..good
            },
        ] {
            assert!(apply_edit(&before, None, &altered).is_err(), "{altered:?}");
        }
        let other = Target {
            serial: "00000-00005".into(),
            ..target()
        };
        let json = target().backup(&backup).unwrap();
        assert!(other.open(&json).is_err());
        let newer = Target {
            firmware: 1026,
            ..target()
        };
        assert!(newer.open(&json).is_err());
    }

    #[test]
    fn an_older_service_cannot_read_a_put_back() {
        #[derive(Deserialize)]
        #[serde(rename_all = "kebab-case")]
        enum Older {
            Duplicate {},
            Remove {},
            Undo {},
        }
        let before = Settings::from_report(&removed(&gapless_layout())).unwrap();
        let backup = Settings::from_report(&gapless_layout()).unwrap();
        let (_, edit) = put_back_edit(&before, &backup, 1).unwrap();
        let slot = serde_json::to_value(edit.slot).unwrap();
        assert!(serde_json::from_value::<Older>(slot).is_err());
        for kept in [
            Slot::Duplicate { from: 1 },
            Slot::Remove { led: 3 },
            Slot::Undo { led: 3 },
        ] {
            assert!(serde_json::from_value::<Older>(serde_json::to_value(kept).unwrap()).is_ok());
        }
    }
}
