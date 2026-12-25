use std::collections::HashSet;

use coldplate_proto::d5next::{NameSlot, Names, Settings, Status};
use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::hex;
use crate::i18n::tr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub slot: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub read: u32,
    pub names: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub power_cycles: u32,
    pub settings: String,
    pub names: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous: Vec<Change>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original: Vec<Change>,
}

impl Snapshot {
    pub fn new(status: &Status, settings: &Settings, names: &Names) -> Self {
        Self {
            firmware: status.firmware,
            power_cycles: status.power_cycles,
            settings: hex::encode(settings.as_report()),
            names: hex::encode(names.as_report()),
            previous: Vec::new(),
            original: Vec::new(),
        }
    }

    pub fn current(&self) -> Option<Names> {
        Names::from_report(&hex::decode(&self.names)?).ok()
    }

    pub fn settings(&self) -> Option<Settings> {
        Settings::from_report(&hex::decode(&self.settings)?).ok()
    }

    pub fn holds(&self, status: &Status, settings: &Settings, names: &Names) -> bool {
        self.firmware == status.firmware
            && self.power_cycles == status.power_cycles
            && self.settings == hex::encode(settings.as_report())
            && self.names == hex::encode(names.as_report())
    }

    pub fn renamed(&self, changes: &[Change]) -> Result<Names, String> {
        if self.firmware < FIRST_RUNNING {
            return Err(tr("Wait for the D5 NEXT to finish starting."));
        }
        let before = self
            .current()
            .ok_or_else(|| tr("Read the D5 NEXT names again."))?;
        renamed(&before, changes)
    }
}

pub fn can_undo(names: &Names, slot: NameSlot) -> bool {
    let mut check = names.clone();
    check.set(slot, &names.get(slot)).is_ok() && check == *names
}

pub fn changes(before: &Names, after: &Names) -> Vec<Change> {
    differing(before, after)
        .filter(|&slot| can_undo(before, slot) && can_undo(after, slot))
        .map(|slot| Change {
            slot: slot.to_string(),
            name: after.get(slot),
        })
        .collect()
}

pub fn kept(before: &Names, after: &Names) -> usize {
    differing(before, after)
        .filter(|&slot| !can_undo(before, slot) || !can_undo(after, slot))
        .count()
}

fn differing<'a>(before: &'a Names, after: &'a Names) -> impl Iterator<Item = NameSlot> + 'a {
    NameSlot::all().filter(|&slot| before.stored(slot) != after.stored(slot))
}

pub fn renamed(before: &Names, changes: &[Change]) -> Result<Names, String> {
    let mut after = before.clone();
    let mut seen = HashSet::new();
    for change in changes {
        let slot = change
            .slot
            .parse::<NameSlot>()
            .map_err(|_| tr("Choose a name the D5 NEXT can change."))?;
        if !seen.insert(slot) {
            return Err(tr("Choose each D5 NEXT name only once."));
        }
        if before.get(slot) == change.name {
            continue;
        }
        if !can_undo(before, slot) {
            return Err(tr(
                "The stored name has characters Coldplate could not put back exactly. It stays unchanged.",
            ));
        }
        after
            .set(slot, &change.name)
            .map_err(|error| error.to_string())?;
    }
    if after == *before {
        return Err(tr("The device already holds these names. Nothing written."));
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{NAMES_REPORT_ID, NAMES_REPORT_LEN};

    fn report(edit: impl FnOnce(&mut [u8])) -> Names {
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        bytes[2] = 3;
        bytes[27..31].copy_from_slice(b"Loop");
        bytes[100] = 0xfe;
        edit(&mut bytes);
        seal_report(&mut bytes);
        Names::from_report(&bytes).unwrap()
    }

    fn change(slot: &str, name: &str) -> Change {
        Change {
            slot: slot.into(),
            name: name.into(),
        }
    }

    #[test]
    fn renaming_every_item_and_undoing_it_returns_the_exact_report() {
        let before = report(|_| ());
        let all: Vec<_> = NameSlot::all()
            .enumerate()
            .map(|(n, slot)| change(&slot.to_string(), &format!("Item {n}")))
            .collect();
        let after = renamed(&before, &all).unwrap();
        assert_eq!(changes(&before, &after), all);
        assert_eq!(renamed(&after, &changes(&after, &before)), Ok(before));
    }

    #[test]
    fn a_name_that_could_not_be_undone_is_refused_and_the_others_still_change() {
        let before = report(|bytes| {
            bytes[387..392].copy_from_slice(b"K\xfchl.");
            bytes[411..415].copy_from_slice(b"A\0B\0");
        });
        for slot in ["coolant", "flow"] {
            assert!(renamed(&before, &[change(slot, "New")]).is_err());
            assert!(renamed(&before, &[change(slot, "")]).is_err());
        }
        let after = renamed(&before, &[change("fan", "Top"), change("pump", "")]).unwrap();
        assert_eq!(
            after.stored(NameSlot::Coolant),
            before.stored(NameSlot::Coolant)
        );
        assert_eq!(changes(&after, &before).len(), 2);
        let plain = report(|_| ());
        assert_eq!(
            (changes(&plain, &before).len(), kept(&plain, &before)),
            (0, 2)
        );
        for refused in [
            vec![],
            vec![change("pump", "Loop")],
            vec![change("fan", "A"), change("fan", "B")],
            vec![change("led2", "A")],
            vec![change("fan", "Lüfter")],
            vec![change("fan", &"x".repeat(24))],
        ] {
            assert!(renamed(&before, &refused).is_err());
        }
    }
}
