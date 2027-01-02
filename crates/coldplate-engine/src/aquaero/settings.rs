use std::hash::{BuildHasher as _, RandomState};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use coldplate_device::aquaero::{Aquaero, FanChange, check_profile, settings_changed};
use coldplate_device::hidraw;
use coldplate_ipc::aquaero::{Snapshot, check_status, placed};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AquaeroStatus, Event, Request, SettingChange, hex};
use coldplate_proto::aquaero::{
    NamePlace, Readings, SETTINGS_REPORT_LEN, Settings, SettingsError, Status, StoredName,
    StoredNames, USB_VENDOR_ID, check_writable, described_length,
};

use super::saves::{Unsaved, end_step, save_then_load};
use super::{Latest, Shown, Watch, changed, edits, identifiable, lock, names, open, selected};
use crate::reviews::Operation;

#[derive(Clone)]
pub(super) struct SettingsRead {
    shown: Snapshot,
    settings: Settings,
    connection: Arc<RandomState>,
    access: Access,
    wrote: bool,
    names: Option<StoredNames>,
}

/// What one request does, with the settings its window read.
enum Write {
    One(Settings, FanChange),
    List(Settings, Vec<SettingChange>),
    SaveProfile(Settings, u8),
    LoadProfile(Settings, u8),
    Clock,
    Names(Settings, StoredNames, Vec<(NamePlace, StoredName)>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Primary,
    ReadOnly,
}

impl Access {
    fn matches(self, found: &hidraw::Found, remembered: Option<&str>) -> bool {
        hidraw::nodes(USB_VENDOR_ID).is_ok_and(|nodes| match self {
            Self::Primary => selected(&nodes, remembered) == Ok(found),
            Self::ReadOnly => nodes.contains(found) && identifiable(&nodes, found),
        })
    }
}

pub(super) fn check_connection(
    access: Access,
    remembered: Option<&str>,
    found: &hidraw::Found,
    latest: &Latest,
    connection: &Arc<RandomState>,
) -> Result<Readings, String> {
    if !access.matches(found, remembered) {
        return Err(changed());
    }
    lock(latest)
        .as_ref()
        .filter(|r| r.fresh() && Arc::ptr_eq(connection, &r.connection))
        .map(|r| r.readings)
        .ok_or_else(changed)
}

fn read_settings(
    device: &mut Aquaero,
    status: Status,
    check: impl Fn() -> Result<(), String>,
) -> Result<(Settings, bool, Readings), String> {
    let descriptor = device.report_descriptor().map_err(|e| e.to_string())?;
    let length = described_length(&descriptor);
    if length != Some(SETTINGS_REPORT_LEN) {
        return Err(SettingsError::DescribedLength {
            expected: SETTINGS_REPORT_LEN,
            found: length,
        }
        .to_string());
    }
    let report = device
        .read_status_report(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    let live = Readings::from_report(&report).map_err(|e| e.to_string())?;
    if live.status != status {
        return Err(changed());
    }
    check()?;
    let settings = device.read_settings().map_err(|e| e.to_string())?;
    check()?;
    Ok((settings, check_writable(&descriptor).is_ok(), live))
}

/// The step a change of these settings goes on with.
fn step(unsaved: &Option<Unsaved>, before: &Settings) -> edits::Step {
    unsaved
        .as_ref()
        .map(|unsaved| unsaved.step(before))
        .unwrap_or_default()
}

fn keep_unsaved(
    unsaved: &mut Option<Unsaved>,
    stored: &Settings,
    status: Status,
    connection: &Arc<RandomState>,
    step: edits::Step,
) {
    *unsaved = Some(Unsaved::new(
        stored.clone(),
        status,
        Arc::clone(connection),
        step,
    ));
}

fn set_clock(
    device: &mut Aquaero,
    status: Status,
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    let now = || UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
    #[expect(clippy::disallowed_methods, reason = "the clock set by its button")]
    device.set_clock(status, now, check)
}

impl Watch {
    pub(crate) fn settings(
        &mut self,
        client: u64,
        request: &Request,
        shown: &Shown,
        folder: &Path,
        stop: &Arc<AtomicBool>,
        connected: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let (serial, query, reviewed) = match request {
            Request::ReadAquaeroSettings { serial, query } => (serial, *query, None),
            Request::SetAquaeroAssignment {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedAssignment {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroController {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroMode {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedPreset {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroPreset {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedTarget {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroTarget {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedPointTemperature {
                serial,
                query,
                edit,
            }
            | Request::SetAquaeroSharedPoint {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroPointTemperature {
                serial,
                query,
                edit,
            }
            | Request::SetAquaeroPoint {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSoftware {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroStart {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSource {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::ApplyAquaeroSettings {
                serial,
                read,
                query,
                ..
            }
            | Request::SaveAquaeroProfile {
                serial,
                read,
                query,
                ..
            }
            | Request::LoadAquaeroProfile {
                serial,
                read,
                query,
                ..
            }
            | Request::WriteAquaeroNames {
                serial,
                read,
                query,
                ..
            } => (serial, *query, Some(*read)),
            Request::SetAquaeroClock { serial, query }
            | Request::ReadAquaeroNames { serial, query } => (serial, *query, None),
            _ => return Err(changed()),
        };
        let clock = matches!(request, Request::SetAquaeroClock { .. });
        let wrote = clock || reviewed.is_some();
        let read_names = matches!(request, Request::ReadAquaeroNames { .. });
        let sends = wrote || read_names;
        let (access, status) = if let Some(status) = shown.status(serial) {
            (Access::Primary, status)
        } else {
            let status = shown.monitor(serial).ok_or_else(changed)?;
            if sends {
                return Err(self.read_only());
            }
            (Access::ReadOnly, status)
        };
        check_status(status)?;
        if !self.settings.writing(serial)
            && let Some(followed) = self.followed.get_mut(serial)
        {
            followed.notice_profile();
        }
        let followed = self
            .followed
            .get(serial)
            .filter(|_| (self.primary.as_ref() == Some(serial)) == (access == Access::Primary))
            .ok_or_else(changed)?;
        let (status, connection) = lock(&followed.latest)
            .as_ref()
            .filter(|r| r.fresh() && AquaeroStatus::from(r.readings.status) == status)
            .map(|r| (r.readings.status, Arc::clone(&r.connection)))
            .ok_or_else(changed)?;
        let found = followed.found.clone();
        let latest = Arc::clone(&followed.latest);
        let kept = followed.saver.kept.clone();
        let profile = followed.profile.and_then(|profile| profile.checked_add(1));
        let switched = Arc::clone(&followed.switched);
        let renamed = followed.renamed.clone();
        let operation = if read_names {
            Operation::ReadWithNames
        } else {
            Operation::settings(wrote)
        };
        let Some(mut job) = self.settings.request(client, found, query, operation, || {
            tr("This aquaero is busy. Wait for it to finish and read it again.")
        })?
        else {
            return Ok(());
        };
        if sends && !connected.load(Ordering::Acquire) {
            return Err(changed());
        }
        let write = if let Some(reviewed) = reviewed {
            let (_, old) = job
                .review(reviewed)
                .filter(|(_, old)| {
                    old.shown.status == status.into()
                        && old.shown.profile == profile
                        && Arc::ptr_eq(&old.connection, &connection)
                })
                .ok_or_else(changed)?;
            Some(match request {
                Request::ApplyAquaeroSettings { changes, .. } => {
                    self.listed_changes.insert((client, query));
                    Write::List(old.settings, changes.clone())
                }
                Request::SaveAquaeroProfile { profile, .. } => {
                    Write::SaveProfile(old.settings, *profile)
                }
                Request::LoadAquaeroProfile { profile, .. } => {
                    check_profile(status, *profile)?;
                    Write::LoadProfile(old.settings, *profile)
                }
                Request::WriteAquaeroNames { names, .. } => {
                    let stored = old.names.ok_or_else(changed)?;
                    let names = placed(names, &stored)?;
                    Write::Names(old.settings, stored, names)
                }
                request => {
                    let change = edits::checked(request, &old.shown)?;
                    Write::One(old.settings, change)
                }
            })
        } else {
            clock.then_some(Write::Clock)
        };
        if let Some(followed) = self.followed.get_mut(serial) {
            followed.loading =
                read_names || matches!(write, Some(Write::LoadProfile(..) | Write::Names(..)));
        }
        let folder = edits::folder(folder, serial, status);
        let stop = Arc::clone(stop);
        let remembered = self.remembered.clone();
        job.spawn(move |found, writer| {
            let mut unsaved = sends.then(|| kept.hold());
            let check =
                || check_connection(access, remembered.as_deref(), &found, &latest, &connection);
            check()?;
            let node = found.node.as_ref().ok_or_else(changed)?;
            let mut device = open(node, sends)?;
            check()?;
            // The undo belongs to the profile that was active before.
            if access == Access::Primary && switched.load(Ordering::Acquire) {
                match &mut unsaved {
                    Some(unsaved) => end_step(unsaved),
                    None => end_step(&mut kept.hold()),
                }
                if edits::forget_changes(&folder).is_ok() {
                    switched.store(false, Ordering::Release);
                }
            }
            let ready = |input: Option<usize>, sent: bool| {
                let live = check()?;
                if !sent && live.profile.checked_add(1) != profile {
                    return Err(changed());
                }
                let sources = live.sources();
                if input.is_some_and(|i| sources.get(i).copied().flatten().is_none()) {
                    return Err(SettingsError::TargetMissing.to_string());
                }
                if sent {
                    return Ok(());
                }
                if writer.strong_count() == 0 || stop.load(Ordering::Relaxed) {
                    return Err(changed());
                }
                if !connected.load(Ordering::Acquire) {
                    return Err(crate::reviews::closed("aquaero"));
                }
                Ok(())
            };
            let read = |device: &mut Aquaero| read_settings(device, status, || check().map(|_| ()));
            let mut names = None;
            let (settings, writable, live) = match (write, &mut unsaved) {
                (Some(Write::Names(before, stored, changes)), Some(unsaved)) => {
                    ready(None, false)?;
                    let write = |device: &mut Aquaero| {
                        let ready = |sent| ready(None, sent);
                        names::write(device, status, &before, &stored, &changes, &renamed, ready)
                    };
                    let written = if unsaved.is_some() {
                        save_then_load(
                            unsaved,
                            &before,
                            &mut device,
                            |device| {
                                #[expect(
                                    clippy::disallowed_methods,
                                    reason = "the save of the changes before new names"
                                )]
                                device.save(status, &before, || check().map(|_| ()))
                            },
                            write,
                        )?
                    } else {
                        write(&mut device)?
                    };
                    names = Some(written);
                    (before, true, check()?)
                }
                (Some(Write::Clock), _) => {
                    set_clock(&mut device, status, || ready(None, false))?;
                    read(&mut device)?
                }
                (Some(Write::SaveProfile(before, profile)), _) => {
                    #[expect(clippy::disallowed_methods, reason = "a profile saved by its button")]
                    device.save_profile(status, &before, profile, || ready(None, false))?;
                    (before, true, check()?)
                }
                (Some(Write::LoadProfile(before, profile)), held) => {
                    let unsaved = held.as_deref_mut().ok_or_else(changed)?;
                    ready(None, false)?;
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "a profile loaded by its button, after the save before it"
                    )]
                    let active = save_then_load(
                        unsaved,
                        &before,
                        &mut device,
                        |device| device.save(status, &before, || check().map(|_| ())),
                        |device| {
                            let ready = |last_over| ready(None, last_over);
                            device.load_profile(status, &before, profile, ready, || {
                                edits::forget_changes(&folder).map_err(|error| {
                                    trf(
                                        "Could not remove the undo of the settings before the profile, so it was not loaded. {0}",
                                        &[&error],
                                    )
                                })
                            })
                        },
                    )?;
                    // Nothing is left to save, so sleep need not wait for the answer.
                    *held = None;
                    let (settings, live) = device
                        .loaded_profile(status, profile, active, || check().map(|_| ()))?;
                    (settings, true, live)
                }
                (Some(Write::One(before, change)), Some(unsaved)) => {
                    let step = step(unsaved, &before);
                    let stored =
                        edits::change(&mut device, status, &before, change, &folder, ready)?;
                    keep_unsaved(unsaved, &stored, status, &connection, step.with(&before));
                    let live = check().map_err(|_| edits::uncertain())?;
                    (stored, true, live)
                }
                (Some(Write::List(before, changes)), Some(unsaved)) => {
                    let step = step(unsaved, &before);
                    let written = edits::change_list(
                        &mut device,
                        status,
                        &before,
                        &changes,
                        &folder,
                        step,
                        ready,
                    )?;
                    if let Some((stored, step)) = written {
                        keep_unsaved(unsaved, &stored, status, &connection, step);
                        let live = check().map_err(|_| edits::uncertain())?;
                        (stored, true, live)
                    } else {
                        let read = read(&mut device)?;
                        if read.0 != before {
                            return Err(settings_changed());
                        }
                        read
                    }
                }
                _ => read(&mut device)?,
            };
            if read_names {
                names = Some(names::read(&mut device, status, || check().map(|_| ()), &renamed));
            }
            let mut snapshot = Snapshot::read(status.into(), &settings)?;
            snapshot.set_sources(live.sources());
            snapshot.profile = live.profile.checked_add(1);
            let (stored, shown) = names.unzip();
            snapshot.names = shown.map(Box::new);
            if access == Access::Primary {
                snapshot.writable = writable;
                snapshot.revision = Some(connection.hash_one(settings.as_report()));
                if writable && !switched.load(Ordering::Acquire) {
                    edits::previous(&folder, &settings, status, &mut snapshot);
                    snapshot.previous_report = edits::previous_settings(&folder, &settings, status)
                        .map(|before| hex::encode(before.as_report()));
                }
            }
            Ok(SettingsRead {
                shown: snapshot,
                settings,
                connection,
                access,
                wrote,
                names: stored.flatten(),
            })
        })
    }

    pub(crate) fn answers(&mut self, on: bool) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.settings.answers_if(
            &mut answers,
            |serial, query, result| {
                let result = result.and_then(|read| {
                    if let Some(followed) = self.followed.get(&serial)
                        && on
                        && (self.primary.as_ref() == Some(&serial))
                            == (read.access == Access::Primary)
                        && check_connection(
                            read.access,
                            self.remembered.as_deref(),
                            &followed.found,
                            &followed.latest,
                            &read.connection,
                        )
                        .is_ok()
                    {
                        Ok(Box::new(read.shown))
                    } else if read.wrote {
                        Err(edits::uncertain())
                    } else {
                        Err(changed())
                    }
                });
                Event::AquaeroSettings {
                    serial,
                    query,
                    result,
                }
            },
            changed,
            edits::uncertain,
            |read| read.access == Access::Primary,
        );
        for (client, event) in &answers {
            let Event::AquaeroSettings {
                serial,
                query,
                result,
            } = event
            else {
                continue;
            };
            let listed = self.listed_changes.remove(&(*client, *query));
            if result.is_err() {
                self.settings.forget(*client, serial);
            } else if listed && let Some(reader) = self.followed.get_mut(serial) {
                reader.saver.tell(*client, *query);
            }
        }
        answers.append(&mut self.saved);
        answers
    }

    /// What `finish` still has to tell the windows that wait for a save.
    pub(crate) fn last_answers(&mut self) -> Vec<(u64, Event)> {
        std::mem::take(&mut self.saved)
    }

    pub(super) fn read_only(&self) -> String {
        match &self.remembered {
            // i18n: {0} is the USB serial number of the aquaero that edits follow
            Some(serial) if !self.followed.contains_key(serial) => trf(
                "Edits follow the aquaero with serial number {0}, which is not connected. To edit this one, choose it on its System page.",
                &[serial],
            ),
            // i18n: {0} is the USB serial number of the aquaero that edits follow
            Some(serial) => trf(
                "Edits follow the aquaero with serial number {0}. To edit this one, choose it on its System page.",
                &[serial],
            ),
            None => tr("To edit this aquaero, choose it on its System page."),
        }
    }
}
