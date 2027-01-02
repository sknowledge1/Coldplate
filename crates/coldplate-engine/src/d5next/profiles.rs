use std::path::Path;
use std::sync::Weak;

use coldplate_device::hidraw::Found;
use coldplate_ipc::d5next::{Profile, ProfileKeep, Snapshot};
use coldplate_ipc::i18n::tr;
use coldplate_proto::d5next::{PROFILE_COUNT, Settings, Status};

use super::{Connection, Folders, changed, device_name, open, read, recall};
use crate::profiles::ProfileStore;

pub(super) fn stored(store: &ProfileStore) -> Vec<Profile> {
    store.list(|report| Settings::from_report(report).is_ok())
}

pub(super) fn save_profile(
    store: &ProfileStore,
    number: u8,
    settings: &Settings,
) -> Result<(), String> {
    let settings = settings.with_profile(number).ok_or_else(changed)?;
    store.keep(number, settings.as_report())
}

pub(super) fn fill_profiles(store: &ProfileStore, settings: &Settings) -> Result<(), String> {
    if settings.profile().is_none() {
        return Ok(());
    }
    store.fill(|number| Some(settings.with_profile(number)?.as_report().to_vec()))
}

pub(super) fn described(
    status: &Status,
    settings: &Settings,
    dir: &Path,
    store: &ProfileStore,
) -> Snapshot {
    let mut snapshot = Snapshot::new(status, settings);
    recall(dir, settings, &mut snapshot);
    if settings.profile().is_some() {
        snapshot.profiles = stored(store);
    }
    snapshot
}

pub(super) fn keep_profile(
    found: &Found,
    awake: &Weak<()>,
    connection: &Connection,
    folders: Folders,
    review: &Snapshot,
    keep: &ProfileKeep,
) -> Result<Snapshot, String> {
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| tr("The D5 NEXT has no hidraw device file."))?;
    let mut device = open(node, false)?;
    let (status, current, _) = read(&mut device, found, awake, |_| Ok(()))?;
    let name = device_name(found, status.firmware);
    let store = ProfileStore::new(folders.profiles, &name);
    if status.firmware != review.firmware
        || review.current().as_ref() != Some(&current)
        || current.profile().is_none()
        || !(1..=PROFILE_COUNT).contains(&keep.profile)
        || stored(&store) != review.profiles
        || !connection.active()
    {
        return Err(changed());
    }
    match &keep.name {
        Some(name) => store.call(keep.profile, name)?,
        None => save_profile(&store, keep.profile, &current)?,
    }
    Ok(described(
        &status,
        &current,
        &folders.undo.join(&name),
        &store,
    ))
}
