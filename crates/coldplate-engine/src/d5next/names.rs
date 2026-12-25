use std::fs;
use std::path::Path;
use std::sync::Weak;
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::d5next::D5Next;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::d5next::names::{Change, changes, renamed};
pub(super) use coldplate_ipc::d5next::names::{Edit, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Names, Settings, Status};

use super::undo::{
    confirm_pair, newest_pair, pair_matches, revisions, stage_pair, staged_transfer,
};
use super::{Connection, Failure, changed, check_queue, device_name, open, read};

const ORIGINAL: &str = "names-original.bin";
const STEM: &str = "names";

pub(super) fn uncertain() -> String {
    tr(
        "The D5 NEXT names are unconfirmed. They may persist after a restart, and so may an earlier unconfirmed pump change. Check cooling and read the pump again before making another change.",
    )
}

fn previous(pair: &[u8], current: &Names) -> Option<Names> {
    let (before, after) = pair.split_at_checked(current.as_report().len())?;
    let before = Names::from_report(before).ok()?;
    (after == current.as_report()
        && renamed(current, &changes(current, &before)).as_ref() == Ok(&before))
    .then_some(before)
}

pub(super) fn described(
    status: &Status,
    settings: &Settings,
    names: &Names,
    dir: &Path,
) -> Snapshot {
    let undo = |old: Option<Names>| -> Vec<Change> {
        old.map_or_else(Vec::new, |old| changes(names, &old))
    };
    let length = names.as_report().len();
    let mut snapshot = Snapshot::new(status, settings, names);
    snapshot.previous = undo(newest_pair(dir, STEM, length, |pair| previous(pair, names)));
    snapshot.original = undo(
        fs::read(dir.join(ORIGINAL))
            .ok()
            .and_then(|bytes| Names::from_report(&bytes).ok()),
    );
    snapshot
}

pub(super) fn keep(
    folder: &Path,
    name: &str,
    before: &Names,
    after: &Names,
) -> std::io::Result<Vec<u8>> {
    crate::profiles::keep_names(folder, name, before.as_report())?;
    let dir = folder.join(name);
    let original = dir.join(ORIGINAL);
    if !original.try_exists()? {
        crate::profiles::write_whole(&original, before.as_report())?;
    }
    Names::from_report(&fs::read(&original)?).map_err(std::io::Error::other)?;
    stage_pair(
        &original,
        &dir.join(format!("{STEM}.pending")),
        [before.as_report(), after.as_report()],
        |pair| previous(pair, before).is_some(),
    )
}

fn safe(status: &Status, settings: &Settings) -> Result<(), String> {
    super::Snapshot::new(status, settings)
        .check_coolant(settings)
        .map(|_| ())
}

fn read_all(
    device: &mut D5Next,
    found: &Found,
    awake: &Weak<()>,
    check: impl Fn(&Status) -> Result<(), String>,
) -> Result<(Status, Settings, Names, Instant), String> {
    let names = device.read_names().map_err(|error| error.to_string())?;
    let (status, settings, received) = read(device, found, awake, check)?;
    Ok((status, settings, names, received))
}

pub(super) fn run(
    found: &Found,
    awake: &Weak<()>,
    connection: &Connection,
    folder: &Path,
    write: Option<(Snapshot, Names)>,
) -> Result<Snapshot, Failure> {
    let node = found
        .node
        .as_ref()
        .ok_or_else(|| tr("The D5 NEXT has no hidraw device file."))?;
    let mut device = open(node, write.is_some())?;
    let Some((review, after)) = write else {
        let (status, settings, names, _) = read_all(&mut device, found, awake, |_| Ok(()))?;
        let dir = folder.join(device_name(found, status.firmware));
        return Ok(described(&status, &settings, &names, &dir));
    };
    let before = review.current().ok_or_else(changed)?;
    let active = || awake.strong_count() > 0 && connection.active();
    let same_run = |live: &Status| {
        if live.firmware != review.firmware || live.power_cycles != review.power_cycles {
            return Err(changed());
        }
        Ok(())
    };
    let look = |device: &mut D5Next, expected: &Names| {
        let (status, settings, names, received) = read_all(device, found, awake, same_run)?;
        if names != *expected || !review.holds(&status, &settings, &before) {
            return Err(changed());
        }
        safe(&status, &settings)?;
        Ok::<_, String>((status, settings, received))
    };
    let (status, settings, _) = look(&mut device, &before)?;
    let name = device_name(found, status.firmware);
    let dir = folder.join(&name);
    let pending = dir.join(format!("{STEM}.pending"));
    let pair = keep(folder, &name, &before, &after).map_err(|error| {
        trf(
            "Could not back up the D5 NEXT names. Nothing was written. {0}",
            &[&error],
        )
    })?;
    let (status, settings) = staged_transfer(&pending, &pair, || {
        let staged = revisions(&dir, ORIGINAL, STEM)?;
        let gate = || {
            if !pair_matches(&pending, &pair)
                || revisions(&dir, ORIGINAL, STEM).as_ref() != Ok(&staged)
                || D5Next::selected(Some(&found.serial)).as_ref() != Ok(found)
                || !active()
            {
                return Err(std::io::Error::other(hidraw::Unsent(changed())));
            }
            Ok(())
        };
        let validate = |device: &D5Next, received: Instant| {
            let refused = |reason| std::io::Error::other(hidraw::Unsent(reason));
            gate()?;
            check_queue(device, found, |live| {
                same_run(live)?;
                safe(live, &settings)
            })
            .map_err(refused)?;
            if received.elapsed() >= Duration::from_secs(1) || !active() {
                return Err(refused(changed()));
            }
            Ok(())
        };
        let unsure = |error: &dyn std::fmt::Display| {
            Failure::Unconfirmed(format!("{} {error}", uncertain()))
        };
        let (.., received) = look(&mut device, &before)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to write a D5 NEXT's names"
        )]
        device
            .write_names(&after, &|| validate(&device, received))
            .map_err(|error| match error {
                coldplate_device::d5next::Error::Unsent(error) => {
                    Failure::Refused(error.to_string())
                }
                error => unsure(&error),
            })?;
        gate().map_err(|error| unsure(&error))?;
        thread::sleep(coldplate_device::octo::SAVE_DELAY);
        let (.., received) = look(&mut device, &after).map_err(|error| unsure(&error))?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the save that follows a D5 NEXT names write"
        )]
        device
            .save(&|| validate(&device, received))
            .map_err(|error| unsure(&error))?;
        let (status, settings, received) =
            look(&mut device, &after).map_err(|error| unsure(&error))?;
        validate(&device, received).map_err(|error| unsure(&error))?;
        confirm_pair(&pending, &pair).map_err(|error| unsure(&error))?;
        Ok((status, settings))
    })?;
    Ok(described(&status, &settings, &after, &dir))
}
