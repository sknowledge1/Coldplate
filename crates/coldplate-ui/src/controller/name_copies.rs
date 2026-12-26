use std::fs;
use std::path::Path;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::octo::{Change, Review};
use coldplate_ipc::{DeviceInfo, OCTO_WRITE_PROTECTIONS_SINCE, Request, short_hash};
use coldplate_proto::octo::{NAMES_REPORT_LEN, NameSlot, Names, valid_serial};
use slint::ComponentHandle;

use super::{Awaiting, Controller, Folders};
use crate::{App, Octo};

pub(super) struct Copies {
    review: Review,
    items: Vec<(String, Names)>,
    index: usize,
    changes: Vec<(String, String)>,
}

fn read(path: &Path) -> Option<Names> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() != NAMES_REPORT_LEN as u64 {
        return None;
    }
    Names::from_report(&fs::read(path).ok()?).ok()
}

fn copies(root: &Path, device: &DeviceInfo, demo: bool) -> Vec<(String, Names)> {
    let serial = device.serial.trim();
    if !(valid_serial(serial) || demo && serial == "00000-00000") {
        return Vec::new();
    }
    let folders = Folders::under(root);
    let dir = folders
        .before_write
        .join(format!("octo-{:08x}", short_hash(serial)));
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some((stamp, kind)) = name.to_str().and_then(|n| n.split_once("-feature-08"))
            else {
                continue;
            };
            if !matches!(kind, "-requested.bin" | "-automatic.bin" | ".bin") {
                continue;
            }
            if let Ok(time) = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H-%M-%S%.3fZ")
            {
                files.push((time, entry.path()));
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    let mut items = Vec::new();
    for (time, path) in files {
        if let Some(names) = read(&path) {
            items.push((
                time.and_utc()
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string(),
                names,
            ));
        }
    }
    let original = folders
        .baselines
        .join(serial)
        .join(format!("firmware-{}", device.firmware))
        .join("feature-08.bin");
    if let Some(names) = read(&original) {
        items.push((tr("Original names for this firmware"), names));
    }
    items
}

fn label(slot: NameSlot) -> String {
    match slot {
        NameSlot::Fan(fan) => trf("Fan {0}", &[&fan.number()]),
        NameSlot::LedController(led) => trf("LED controller {0}", &[&led.number()]),
        NameSlot::TemperatureSensor(sensor) => trf("Temperature sensor {0}", &[&sensor.number()]),
        NameSlot::SoftwareSensor(sensor) => trf("Software sensor {0}", &[&sensor.number()]),
        NameSlot::Flow | NameSlot::SecondFlow => tr("Flow"),
    }
}

impl Controller {
    pub(super) fn browse_names(&mut self, step: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        if octo.get_save_held() || octo.get_saving_names() {
            return;
        }
        if self.protocol < OCTO_WRITE_PROTECTIONS_SINCE {
            self.problem(&tr(
                "Update and restart the Coldplate service before restoring names.",
            ));
            return;
        }
        if step == 0 {
            let Some(review) = self.reviewed() else {
                self.problem(&tr(
                    "Wait for the OCTO's settings and names before choosing a copy.",
                ));
                return;
            };
            octo.set_names_restored(false);
            let demo = window.global::<App>().get_demo();
            let root = if demo {
                crate::demo::DATA.get()
            } else {
                self.data_folder.as_ref()
            };
            let items = root
                .map(|r| copies(r, &review.device, demo))
                .unwrap_or_default();
            if items.is_empty() {
                self.problem(&tr("No readable names copies for this OCTO. Check access to Coldplate's data folder on Service."));
                return;
            }
            self.name_copies = Some(Copies {
                review,
                items,
                index: 0,
                changes: Vec::new(),
            });
        }
        let (Some(offer), Some(now)) = (&mut self.name_copies, &self.names_confirmed) else {
            return;
        };
        offer.index = offer
            .index
            .saturating_add_signed(step as isize)
            .min(offer.items.len() - 1);
        let (when, saved) = &offer.items[offer.index];
        octo.set_name_copy(when.into());
        octo.set_has_older_names(offer.index + 1 < offer.items.len());
        octo.set_has_newer_names(offer.index > 0);
        offer.changes.clear();
        let mut lines = Vec::new();
        let mut checked = now.clone();
        for slot in NameSlot::all() {
            let next = saved.get(slot);
            let current = now.get(slot);
            if slot == NameSlot::SecondFlow || next == current {
                continue;
            }
            if let Err(error) = checked.set(slot, &next) {
                offer.changes.clear();
                // i18n: {0} is a channel and {1} explains why its name cannot be written
                lines = vec![trf("Cannot restore {0}. {1}", &[&label(slot), &error])];
                break;
            }
            let [from, to] = [&current, &next].map(|name| trf("“{0}”", &[name]));
            lines.push(format!("{}   {from} → {to}", label(slot)));
            offer.changes.push((slot.to_string(), next));
        }
        if lines.is_empty() {
            lines.push(tr("These names already match the OCTO."));
        }
        octo.set_names_preview(lines.join("\n").into());
        octo.set_names_changed(!offer.changes.is_empty());
    }

    pub(super) fn close_names(&mut self) {
        self.name_copies = None;
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_name_copy("".into());
        }
    }

    pub(super) fn restore_octo_names(&mut self) {
        let Some(offer) = self.name_copies.take() else {
            return;
        };
        self.close_names();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        if offer.changes.is_empty()
            || octo.get_save_held()
            || self.reviewed().as_ref() != Some(&offer.review)
        {
            self.problem(&tr(
                "The OCTO or its settings changed. Review the names again.",
            ));
            return;
        }
        octo.set_saving_names(true);
        self.send(
            Request::ApplyOcto {
                review: Box::new(offer.review),
                change: Change::Rename {
                    changes: offer.changes,
                },
            },
            Awaiting::NameCopy,
        );
    }
}
