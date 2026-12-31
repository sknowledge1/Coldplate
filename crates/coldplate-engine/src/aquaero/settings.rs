use std::hash::{BuildHasher as _, RandomState};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use coldplate_device::aquaero::{Aquaero, FanChange, settings_changed};
use coldplate_device::hidraw;
use coldplate_ipc::aquaero::{Snapshot, check_status};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AquaeroStatus, Event, Request, SettingChange, hex};
use coldplate_proto::aquaero::{
    Readings, SETTINGS_REPORT_LEN, SOURCE_COUNT, Settings, SettingsError, Status, USB_VENDOR_ID,
    check_writable, described_length,
};

use super::saves::Unsaved;
use super::{Latest, Shown, Watch, changed, edits, identifiable, lock, open, selected};
use crate::reviews::Operation;

#[derive(Clone)]
pub(super) struct SettingsRead {
    shown: Snapshot,
    settings: Settings,
    connection: Arc<RandomState>,
    access: Access,
    wrote: bool,
}

enum Write {
    One(FanChange),
    List(Vec<SettingChange>),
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
) -> Result<[Option<i16>; SOURCE_COUNT], String> {
    if !access.matches(found, remembered) {
        return Err(changed());
    }
    lock(latest)
        .as_ref()
        .filter(|r| r.fresh() && Arc::ptr_eq(connection, &r.connection))
        .map(|r| r.readings.sources())
        .ok_or_else(changed)
}

fn read_settings(
    device: &mut Aquaero,
    status: Status,
    check: impl Fn() -> Result<(), String>,
) -> Result<(Settings, bool, [Option<i16>; SOURCE_COUNT]), String> {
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
    Ok((
        settings,
        check_writable(&descriptor).is_ok(),
        live.sources(),
    ))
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
            } => (serial, *query, Some(*read)),
            _ => return Err(changed()),
        };
        let (access, status) = if let Some(status) = shown.status(serial) {
            (Access::Primary, status)
        } else {
            let status = shown.monitor(serial).ok_or_else(changed)?;
            if reviewed.is_some() {
                return Err(self.read_only());
            }
            (Access::ReadOnly, status)
        };
        check_status(status)?;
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
        let Some(mut job) = self.settings.request(
            client,
            found,
            query,
            Operation::settings(reviewed.is_some()),
            || tr("This aquaero is busy. Wait for it to finish and read it again."),
        )?
        else {
            return Ok(());
        };
        let write = if let Some(reviewed) = reviewed {
            if !connected.load(Ordering::Acquire) {
                return Err(changed());
            }
            let (_, old) = job
                .review(reviewed)
                .filter(|(_, old)| {
                    old.shown.status == status.into() && Arc::ptr_eq(&old.connection, &connection)
                })
                .ok_or_else(changed)?;
            let change = match request {
                Request::ApplyAquaeroSettings { changes, .. } => {
                    self.listed_changes.insert((client, query));
                    Write::List(changes.clone())
                }
                request => Write::One(edits::checked(request, &old.shown)?),
            };
            Some((old.settings, change))
        } else {
            None
        };
        let folder = edits::folder(folder, serial, status);
        let stop = Arc::clone(stop);
        let remembered = self.remembered.clone();
        let wrote = write.is_some();
        job.spawn(move |found, writer| {
            let mut unsaved = wrote.then(|| kept.hold());
            let check =
                || check_connection(access, remembered.as_deref(), &found, &latest, &connection);
            check()?;
            let node = found.node.as_ref().ok_or_else(changed)?;
            let mut device = open(node, wrote)?;
            check()?;
            let (settings, writable, sources) =
                if let (Some((before, change)), Some(unsaved)) = (write, &mut unsaved) {
                    let ready = |input: Option<usize>, sent| {
                        let sources = check()?;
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
                    let step = unsaved
                        .as_ref()
                        .map(|unsaved| unsaved.step(&before))
                        .unwrap_or_default();
                    let written = match change {
                        Write::One(change) => {
                            edits::change(&mut device, status, &before, change, &folder, ready)
                                .map(|stored| Some((stored, step.with(&before))))
                        }
                        Write::List(changes) => edits::change_list(
                            &mut device,
                            status,
                            &before,
                            &changes,
                            &folder,
                            step,
                            ready,
                        ),
                    }?;
                    if let Some((stored, step)) = written {
                        **unsaved = Some(Unsaved::new(
                            stored.clone(),
                            status,
                            Arc::clone(&connection),
                            step,
                        ));
                        let sources = check().map_err(|_| edits::uncertain())?;
                        (stored, true, sources)
                    } else {
                        let read = read_settings(&mut device, status, || check().map(|_| ()))?;
                        if read.0 != before {
                            return Err(settings_changed());
                        }
                        read
                    }
                } else {
                    read_settings(&mut device, status, || check().map(|_| ()))?
                };
            let mut snapshot = Snapshot::read(status.into(), &settings)?;
            snapshot.set_sources(sources);
            if access == Access::Primary {
                snapshot.writable = writable;
                snapshot.revision = Some(connection.hash_one(settings.as_report()));
                if writable {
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
