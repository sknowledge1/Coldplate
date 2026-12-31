use std::collections::BTreeMap;

use coldplate_proto::aquaero::{NamePlace, StoredName, StoredNames};
use serde::{Deserialize, Serialize};

use super::Names;
use crate::i18n::tr;

/// What an aquaero 6 itself keeps as names, by the keys of `Names`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNames {
    /// Empty if they could not be read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, DeviceName>,
    /// Why they could not be read, or what the last write left open.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The names the last write replaced.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub previous: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceName {
    pub text: String,
    /// Whether someone gave it. Otherwise it is the aquaero's own text for a place without a name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
}

impl DeviceNames {
    pub fn new(stored: &StoredNames) -> Self {
        let names = NamePlace::all().map(|place| {
            let name = stored.name(place);
            let shown = DeviceName {
                text: name.text(),
                own: place.is_own(&name),
            };
            (place.key(), shown)
        });
        Self {
            names: names.collect(),
            ..Self::default()
        }
    }

    pub fn unread(note: String) -> Self {
        Self {
            note,
            ..Self::default()
        }
    }

    /// How these names and the ones of this computer differ.
    pub fn differences(&self, here: &Names) -> NameDifferences {
        let mut found = NameDifferences::default();
        for (key, there) in &self.names {
            let (list, name) = match here.own(key) {
                None if there.own && Names::takes(key) => {
                    found.unused.insert(key.clone(), there.text.clone());
                    continue;
                }
                Some(name) if name != there.text => {
                    let refused = check_name(name).err();
                    let fits = refused.is_none();
                    found.refused.extend(refused.map(|why| (key.clone(), why)));
                    if there.own {
                        (&mut found.other, name)
                    } else if fits {
                        (&mut found.missing, name)
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            list.insert(key.clone(), name.to_owned());
        }
        found
    }
}

/// How the names of this computer and of an aquaero differ, by the choice each leaves.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NameDifferences {
    /// Names of this computer where the aquaero has none.
    pub missing: BTreeMap<String, String>,
    /// Names of this computer where the aquaero has another one, also after someone
    /// renamed it in the Windows software. That is no fault. Some may be in `refused`.
    pub other: BTreeMap<String, String>,
    /// Names only the aquaero has.
    pub unused: BTreeMap<String, String>,
    /// Why the aquaero cannot keep a name of this computer.
    pub refused: BTreeMap<String, String>,
}

impl NameDifferences {
    /// The names of `other` that the aquaero can keep.
    pub fn replacing(&self) -> BTreeMap<String, String> {
        let mut names = self.other.clone();
        names.retain(|key, _| !self.refused.contains_key(key));
        names
    }
}

/// Whether an aquaero can keep this name exactly.
fn check_name(name: &str) -> Result<(), String> {
    StoredName::new(name).map(|_| ()).map_err(|e| e.to_string())
}

/// The places and bytes of a list of names, refused as a whole. `stored` is what they replace.
pub fn placed(
    names: &BTreeMap<String, String>,
    stored: &StoredNames,
) -> Result<Vec<(NamePlace, StoredName)>, String> {
    let placed = names
        .iter()
        .map(|(key, name)| {
            let place = NamePlace::from_key(key).ok_or_else(|| {
                tr("This aquaero sensor or output cannot have its own name on the aquaero.")
            })?;
            let old = stored.name(place);
            // Coldplate must be able to bring the old name back byte for byte.
            if !old.can_be_sent() || StoredName::new(&old.text()) != Ok(old) {
                return Err(tr(
                    "The name now on the aquaero has bytes that Coldplate could not bring back.",
                ));
            }
            let name = StoredName::new(name).map_err(|e| e.to_string())?;
            Ok((place, name, old))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(placed
        .into_iter()
        .filter(|(_, name, old)| name != old)
        .map(|(place, name, _)| (place, name))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[(&str, &str)]) -> BTreeMap<String, String> {
        names
            .iter()
            .map(|&(key, name)| (key.into(), name.into()))
            .collect()
    }

    fn stored(names: &[(&str, &str)]) -> StoredNames {
        let mut stored = StoredNames::sample("Curve");
        for (place, name) in placed(&list(names), &stored).unwrap() {
            stored.take_report(&place.report(&name));
        }
        stored
    }

    #[test]
    fn a_text_of_the_aquaero_itself_is_not_shown_as_a_name_someone_gave() {
        let names = DeviceNames::new(&stored(&[("fan1", "Radiator"), ("soft2", "GPU")]));
        let own: Vec<_> = names
            .names
            .iter()
            .filter(|(key, name)| name.own && !key.starts_with("curve"))
            .map(|(key, name)| (key.as_str(), name.text.as_str()))
            .collect();
        assert_eq!(own, [("fan1", "Radiator"), ("soft2", "GPU")]);
        assert_eq!(names.names["fan2"].text, "Fan 2");
        assert_eq!(names.names.len(), 130);
    }

    #[test]
    fn each_difference_is_offered_to_the_side_it_is_missing_on_or_to_both() {
        let names = DeviceNames::new(&stored(&[
            ("fan1", "Radiator"),
            ("fan2", "Pump"),
            ("fan10", "Case"),
            ("fan11", "Back"),
            ("curve1", "Curve 1"),
        ]));
        let mut here = Names::default();
        for (key, name) in [
            ("fan1", "Radiator"),
            ("fan3", "Top"),
            ("fan10", "Front"),
            ("fan11", "Δ"),
            ("temp1", "ΔT"),
            ("pump1", "Not kept there"),
        ] {
            here.set(key, name).unwrap();
        }
        let mut found = names.differences(&here);
        found.unused.retain(|key, _| !key.starts_with("curve"));
        assert_eq!(found.missing, list(&[("fan3", "Top")]));
        assert_eq!(found.other, list(&[("fan10", "Front"), ("fan11", "Δ")]));
        assert_eq!(found.replacing(), list(&[("fan10", "Front")]));
        assert_eq!(found.unused, list(&[("fan2", "Pump")]));
        assert!(found.refused["temp1"].contains('Δ'));
        assert_eq!(found.refused.len(), 2);
        let unread = DeviceNames::unread("No".into());
        assert_eq!(unread.differences(&here), NameDifferences::default());
    }

    #[test]
    fn one_wrong_name_refuses_the_list_and_an_equal_one_is_not_sent() {
        let stored = stored(&[]);
        let good = list(&[("fan1", "Radiator"), ("fan2", "Fan 2")]);
        assert_eq!(placed(&good, &stored).unwrap().len(), 1);
        for wrong in [("pump1", "A"), ("fan13", "A"), ("fan3", ""), ("fan3", "ΔT")] {
            let mut names = good.clone();
            names.extend(list(&[wrong]));
            assert!(placed(&names, &stored).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_name_that_could_not_come_back_stays() {
        let mut stored = stored(&[]);
        let mut report = [0; 28];
        report[..7].copy_from_slice(&[0x0A, 0, 0x50, 0, b'A', 0x81, b'B']);
        stored.take_report(&report);
        assert!(placed(&list(&[("fan1", "Radiator")]), &stored).is_err());
        assert!(placed(&list(&[("fan2", "Radiator")]), &stored).is_ok());
    }
}
