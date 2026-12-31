use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::Profile;
use coldplate_proto::quadro::{PROFILE_COUNT, Settings};

use crate::profiles::ProfileStore;

pub(super) fn list(store: &ProfileStore) -> Vec<Profile> {
    store.list(|report| Settings::from_report(report).is_ok())
}

fn no_such() -> String {
    tr("Choose a profile from 1 to 4.")
}

pub(super) fn load(store: &ProfileStore, number: u8) -> Result<Settings, String> {
    if !(1..=PROFILE_COUNT).contains(&number) {
        return Err(no_such());
    }
    store
        .load(number)
        .ok()
        .flatten()
        .and_then(|report| Settings::from_report(&report).ok()?.with_profile(number))
        .ok_or_else(|| {
            // i18n: {0} is the number of a profile
            trf(
                "Profile {0} has no settings this QUADRO can take. Save the current settings in it first.",
                &[&number],
            )
        })
}

pub(super) fn keep(
    store: &ProfileStore,
    number: u8,
    settings: &Settings,
) -> Result<Vec<Profile>, String> {
    let settings = settings.with_profile(number).ok_or_else(no_such)?;
    store.keep(number, settings.as_report())?;
    Ok(list(store))
}

pub(super) fn call(store: &ProfileStore, number: u8, name: &str) -> Result<Vec<Profile>, String> {
    if !(1..=PROFILE_COUNT).contains(&number) {
        return Err(no_such());
    }
    store.call(number, name)?;
    Ok(list(store))
}

/// The first settings the service reads fill the profiles nobody has saved.
pub(super) fn fill(store: &ProfileStore, settings: &Settings) -> Result<(), String> {
    store.fill(|number| Some(settings.with_profile(number)?.as_report().to_vec()))
}
