use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread;

use coldplate_device::aquaero::Aquaero;
use coldplate_ipc::aquaero::DeviceNames;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{NamePlace, Settings, Status, StoredName, StoredNames};

use super::lock;
use super::saves::{AFTER, EARLIEST};

/// The names the last write replaced, kept until the service ends.
pub(super) type Renamed = Arc<Mutex<BTreeMap<String, String>>>;

type Read = (Option<StoredNames>, DeviceNames);

fn shown(stored: Result<StoredNames, String>, note: String, renamed: &Renamed) -> Read {
    match stored {
        Ok(stored) => {
            let mut names = DeviceNames::new(&stored);
            names.note = note;
            names.previous = lock(renamed)
                .iter()
                .filter(|(key, old)| names.names.get(*key).is_some_and(|now| now.text != **old))
                .map(|(key, old)| (key.clone(), old.clone()))
                .collect();
            (Some(stored), names)
        }
        Err(reason) => (
            None,
            DeviceNames::unread(format!("{note} {reason}").trim().into()),
        ),
    }
}

pub(super) fn read(
    device: &mut Aquaero,
    status: Status,
    check: impl Fn() -> Result<(), String>,
    renamed: &Renamed,
) -> Read {
    shown(device.read_names(status, check), String::new(), renamed)
}

/// Sends names, saves them like the Windows software and reads them again. `ready` hears whether
/// names were sent, after which only a lost connection stops it.
pub(super) fn write(
    device: &mut Aquaero,
    status: Status,
    settings: &Settings,
    before: &StoredNames,
    changes: &[(NamePlace, StoredName)],
    renamed: &Renamed,
    ready: impl Fn(bool) -> Result<(), String>,
) -> Result<Read, String> {
    let connected = || ready(true);
    if device.read_names(status, || ready(false))? != *before {
        return Err(tr(
            "The names on the aquaero changed. Read them again. Nothing was sent.",
        ));
    }
    if changes.is_empty() {
        return Ok(shown(Ok(before.clone()), String::new(), renamed));
    }
    *lock(renamed) = changes
        .iter()
        .map(|(place, _)| (place.key(), before.name(*place).text()))
        .collect();
    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to name something on an aquaero"
    )]
    device.write_names(status, before, changes, || ready(false))?;
    thread::sleep(AFTER);
    #[expect(clippy::disallowed_methods, reason = "the save that follows new names")]
    device.save(status, settings, connected).map_err(|reason| {
        // i18n: {0} is the reason
        trf(
            "The new names were sent but not saved on the aquaero, so they may be lost when it loses power. {0}",
            &[&reason],
        )
    })?;
    thread::sleep(EARLIEST);
    let after = device.read_names(status, connected);
    let note = after
        .as_ref()
        .map_or_else(|_| saved_unread(), |after| outcome(before, after, changes));
    Ok(shown(after, note, renamed))
}

fn saved_unread() -> String {
    tr("The new names were sent and saved, but Coldplate could not check them.")
}

/// What to tell about names that were sent and saved.
fn outcome(
    before: &StoredNames,
    after: &StoredNames,
    changes: &[(NamePlace, StoredName)],
) -> String {
    if !after.follows(before, changes) {
        return tr(
            "The new names were sent and saved, but another name on the aquaero changed as well. Check all names.",
        );
    }
    let missing: Vec<String> = changes
        .iter()
        .filter(|(place, name)| after.name(*place) != *name)
        .map(|(_, name)| format!("“{}”", name.text()))
        .collect();
    if missing.is_empty() {
        return String::new();
    }
    // i18n: {0} is one or more names in quotation marks
    trf(
        "Sent and saved, but the aquaero still reports the old name instead of {0}. Read the names again later or after it was without power.",
        &[&missing.join(", ")],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(key: &str, name: &str) -> (NamePlace, StoredName) {
        (
            NamePlace::from_key(key).unwrap(),
            StoredName::new(name).unwrap(),
        )
    }

    #[test]
    fn the_result_names_what_does_not_show_and_what_else_changed() {
        let before = StoredNames::sample("Curve");
        let changes = [change("fan1", "Radiator"), change("soft1", "GPU")];
        let mut after = before.clone();
        after.take_report(&changes[0].0.report(&changes[0].1));
        let note = outcome(&before, &after, &changes);
        assert!(
            note.contains("“GPU”") && !note.contains("Radiator"),
            "{note}"
        );
        after.take_report(&changes[1].0.report(&changes[1].1));
        assert_eq!(outcome(&before, &after, &changes), "");
        let (place, name) = change("fan2", "Case");
        after.take_report(&place.report(&name));
        assert!(outcome(&before, &after, &changes).contains("another name"));
    }

    #[test]
    fn the_replaced_names_are_offered_until_they_are_back() {
        let before = StoredNames::sample("Curve");
        let renamed = Renamed::default();
        lock(&renamed).insert("fan1".into(), "Fan 1".into());
        let (_, names) = shown(Ok(before.clone()), String::new(), &renamed);
        assert!(names.previous.is_empty());
        let mut after = before;
        let (place, name) = change("fan1", "Radiator");
        after.take_report(&place.report(&name));
        let (stored, names) = shown(Ok(after), String::new(), &renamed);
        assert!(stored.is_some());
        assert_eq!(names.previous["fan1"], "Fan 1");
        let (stored, names) = shown(Err("No answer.".into()), saved_unread(), &renamed);
        assert!(stored.is_none() && names.names.is_empty());
        assert!(names.note.ends_with("No answer."));
    }
}
