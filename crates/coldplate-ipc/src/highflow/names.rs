use std::collections::HashSet;

use coldplate_proto::highflow::{NameSlot, Names};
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
    pub current: String,
    pub previous: Option<String>,
}

impl Snapshot {
    pub fn new(current: &Names, previous: Option<&Names>) -> Self {
        Self {
            current: hex::encode(current.as_report()),
            previous: previous.map(|n| hex::encode(n.as_report())),
        }
    }

    pub fn decode(&self) -> Option<Names> {
        Names::from_report(&hex::decode(&self.current)?).ok()
    }

    pub fn restore(&self, current: &Names) -> Option<Names> {
        let previous = Names::from_report(&hex::decode(self.previous.as_deref()?)?).ok()?;
        (self.decode().as_ref() == Some(current)
            && renamed(current, &changes(current, &previous)).as_ref() == Ok(&previous))
        .then_some(previous)
    }
}

pub fn changes(before: &Names, after: &Names) -> Vec<Change> {
    NameSlot::all()
        .into_iter()
        .filter_map(|slot| {
            let name = after.get(slot);
            (name != before.get(slot)).then(|| Change {
                slot: slot.to_string(),
                name,
            })
        })
        .collect()
}

pub fn renamed(before: &Names, changes: &[Change]) -> Result<Names, String> {
    let mut after = before.clone();
    let mut seen = HashSet::new();
    for change in changes {
        let slot = change
            .slot
            .parse::<NameSlot>()
            .map_err(|_| tr("Choose a name the high flow NEXT can change."))?;
        if !seen.insert(slot) {
            return Err(tr("Choose each high flow NEXT name only once."));
        }
        let old = before.get(slot);
        if old == change.name {
            continue;
        }
        let mut check = before.clone();
        if check.set(slot, &old).is_err() || check != *before {
            return Err(tr(
                "Coldplate cannot restore this name exactly. Leave it unchanged.",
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
    use coldplate_proto::highflow::{NAMES_REPORT_ID, NAMES_REPORT_LEN};

    fn report() -> Names {
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        bytes[2] = 1;
        bytes[3..8].copy_from_slice(b"Meter");
        bytes[3 + 23 * 24] = 0xfe;
        bytes[3 + 31 * 24] = b'X';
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
    fn meter_names_write_only_the_chosen_slots_and_restore_the_exact_report() {
        let before = report();
        let after = renamed(
            &before,
            &[
                change("led1", "Case"),
                change("flow", "Loop"),
                change("soft8", ""),
            ],
        )
        .unwrap();
        let mut expected = before.as_report().to_vec();
        expected[0xc3..0xc7].copy_from_slice(b"Case");
        expected[0x1b3..0x1b7].copy_from_slice(b"Loop");
        expected[0x2eb] = 0;
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        let copy = Snapshot::new(&after, Some(&before));
        assert_eq!(copy.restore(&after), Some(before.clone()));
        assert_eq!(copy.restore(&before), None);
        let mut other = before.as_report().to_vec();
        other[3] ^= 1;
        seal_report(&mut other);
        let other = Names::from_report(&other).unwrap();
        assert!(
            Snapshot::new(&after, Some(&other))
                .restore(&after)
                .is_none()
        );
    }

    #[test]
    fn name_writes_refuse_repeated_unknown_invalid_or_irreversible_changes() {
        let before = report();
        for edits in [
            vec![],
            vec![change("led1", "")],
            vec![change("soft1", "A"), change("soft01", "B")],
            vec![change("led9", "X")],
            vec![change("device", "X")],
            vec![change("internal", "°C")],
            vec![change("led2", &"x".repeat(24))],
        ] {
            assert!(renamed(&before, &edits).is_err());
        }
        let mut bytes = before.as_report().to_vec();
        bytes[0xc4] = 0x81;
        seal_report(&mut bytes);
        let unusual = Names::from_report(&bytes).unwrap();
        assert!(renamed(&unusual, &[change("led1", "A")]).is_err());
        assert!(renamed(&unusual, &[change("led2", &"x".repeat(23))]).is_ok());
    }
}
