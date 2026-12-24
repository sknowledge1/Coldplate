use coldplate_i18n::{tr, trf};

use super::{Publish, feature_id, firmware, model, reactions};
use crate::copy::playable;
use crate::record::Recording;
use crate::{ask, families};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    pub place: u8,
    pub device: String,
    pub folders: Vec<String>,
}

impl Known {
    pub fn text() -> String {
        tr(
            "The project already has recordings of this model and firmware. Is one of them from this device?",
        )
    }

    pub fn help() -> String {
        tr(
            "If you sent one before, choose its folder. The collector then reads that folder from GitHub and adds only what is missing there.",
        )
    }

    pub fn choices(&self) -> Vec<String> {
        let mut all = vec![tr("Not sure"), tr("No")];
        all.extend(self.folders.iter().cloned());
        all
    }

    pub fn folder(&self, chosen: usize) -> Option<&String> {
        self.folders.get(chosen.checked_sub(2)?)
    }
}

pub(crate) fn nothing_new() -> String {
    tr("There is nothing new to send.")
}

pub(crate) fn known(recordings: &[Recording], options: &Publish) -> Vec<Known> {
    let recorded = |path: &String| {
        let folder = path
            .strip_prefix("fixtures/")?
            .strip_suffix("/device.json")?;
        Some(folder.to_owned())
    };
    let recorded: Vec<String> = options.there().iter().filter_map(recorded).collect();
    recordings
        .iter()
        .filter(|recording| !options.leave_out.contains(&recording.place))
        .filter_map(|recording| {
            let model = model(recording, families::of(recording));
            let first = format!("{model}-{}", firmware(recording));
            let same = |folder: &String| {
                let unit = folder.strip_prefix(&first);
                let unit = unit.and_then(|rest| rest.strip_prefix('-'));
                *folder == first || unit.is_some_and(|unit| unit.parse::<u32>().is_ok())
            };
            let taken = |folder: &String| {
                let mut others = options.same_unit.iter();
                others.any(|(place, other)| *place != recording.place && other == folder)
            };
            let folders = recorded.iter().filter(|folder| same(folder));
            let mut folders: Vec<_> = folders.cloned().collect();
            let asked = !folders.is_empty();
            folders.retain(|folder| !taken(folder));
            asked.then(|| Known {
                place: recording.place,
                device: ask::label(recordings, recording),
                folders,
            })
        })
        .collect()
}

pub(crate) fn needed(recording: &Recording, folder: &str, options: &Publish) -> Vec<String> {
    let existing = options.there();
    let own = format!("fixtures/{folder}/");
    if recording.reactions.is_empty() || existing.contains(&format!("{own}{}", reactions::FILE)) {
        return Vec::new();
    }
    let wanted = |name: &str| name == "status.jsonl" || feature_id(name).is_some();
    let paths = existing.iter();
    paths
        .filter(|path| path.strip_prefix(&own).is_some_and(wanted))
        .cloned()
        .collect()
}

pub(crate) fn without_pages(recordings: &[Recording], options: &Publish) -> Vec<String> {
    if options.existing.is_none() {
        return Vec::new();
    }
    let has_pages = |recording: &Recording| {
        let start = format!("fixtures/{}-", model(recording, families::of(recording)));
        let mut paths = options.there().iter();
        paths.any(|path| path.starts_with(&start) && path.ends_with("/pages.jsonl"))
    };
    recordings
        .iter()
        .filter(|recording| !options.leave_out.contains(&recording.place))
        .filter(|recording| recording.pages.is_none() && playable(recording))
        .filter(|recording| !has_pages(recording))
        .map(|recording| ask::label(recordings, recording))
        .collect()
}

pub(crate) fn pages_wanted(devices: &[String]) -> Option<String> {
    if devices.is_empty() {
        return None;
    }
    let names = devices.join(", ");
    Some(if cfg!(windows) {
        // i18n: {0} lists devices
        trf(
            "The project has no pages yet of: {0}. Read them only if the Windows software already opens them for you.",
            &[&names],
        )
    } else {
        // i18n: {0} lists devices
        trf(
            "The project has no pages of the Windows software yet of: {0}. If you also use Windows and the software already opens them there, start the collector in Windows and choose Read the Pages.",
            &[&names],
        )
    })
}
