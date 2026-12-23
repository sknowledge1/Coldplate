use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use coldplate_i18n::{tr, tr_later, trf, trn};
use serde_json::Value;

use crate::ask::{self, Answers};
use crate::families::{self, Family, NAME, name_slots};
use crate::mask::{Mask, Masked, Place, Serial, What, Why, Words};
use crate::record::{Kind, Missing, Package, Recording};

mod check;
mod disk;
mod pages;
#[cfg(test)]
mod tests;
mod write;

pub(crate) use disk::{keep, save};
#[cfg(any(windows, test))]
pub(crate) use pages::is_reading;
use write::{device_json, readme, setup, status_lines};

const UNEXPLAINED: &str = "unexplained";
const ADDED_LATER: [&str; 2] = ["reactions.jsonl", "pages.jsonl"];
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Default)]
pub(crate) struct Publish {
    pub example: bool,
    pub unexplained: bool,
    pub existing: Vec<String>,
    pub leave_out: BTreeSet<u8>,
    pub same_unit: BTreeMap<u8, String>,
    pub recorded: String,
    pub words: Words,
}

impl Publish {
    pub fn today() -> Self {
        Self {
            recorded: today(),
            words: Words::of_this_computer(),
            ..Self::default()
        }
    }
}

pub(crate) fn today() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 86_400);
    let shifted = days + 719_468;
    let (era, of_era) = (shifted / 146_097, shifted % 146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn feature_id(name: &str) -> Option<u8> {
    u8::from_str_radix(name.strip_prefix("feature-")?.strip_suffix(".bin")?, 16).ok()
}

fn report_name(kind: Kind, id: u8) -> String {
    format!("{} 0x{id:02x}", kind.text())
}

pub(crate) fn unit(model: &str, firmware: u16, taken: &BTreeSet<String>) -> (u16, String) {
    let first = format!("{model}-{firmware}");
    let (mut unit, mut name) = (1, first.clone());
    while taken.contains(&name) {
        unit += 1;
        name = format!("{first}-{unit}");
    }
    (unit, name)
}

fn model(recording: &Recording, family: &Family) -> String {
    if family.known() {
        return family.key.into();
    }
    let mut key = String::new();
    for c in recording.product_name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            key.push(c);
        } else if !key.is_empty() && !key.ends_with('_') {
            key.push('_');
        }
    }
    let key = key.trim_end_matches('_');
    if key.is_empty() {
        format!("device_{:04x}", recording.product)
    } else {
        key.into()
    }
}

fn serials(recording: &Recording) -> Vec<Serial> {
    let family = families::of(recording);
    let own = Serial::parse(&recording.serial);
    let shown = family.serial.and_then(|at| {
        let id = family.status?.1;
        let (_, status) = recording
            .stream
            .iter()
            .find(|(_, r)| r.first() == Some(&id))?;
        let second = if family.serial_size == 4 {
            Some(family.word(status, at + 2)?)
        } else {
            None
        };
        Serial::words(family.word(status, at)?, second)
    });
    let mut found: Vec<Serial> = own.into_iter().collect();
    found.extend(shown.filter(|shown| own != Some(*shown)));
    found
}

struct Report<'a> {
    kind: Kind,
    id: u8,
    raw: &'a [Vec<u8>],
}

fn places(
    family: &Family,
    report: &Report,
    publish_unexplained: bool,
) -> Result<Vec<Place>, String> {
    let &Report { kind, id, raw } = report;
    let status = family.status == Some((kind, id));
    let len = raw.iter().map(Vec::len).max().unwrap_or(0);
    let mut known = vec![true; len];
    for report in raw {
        let explained = family.explained(kind, id, report);
        for (at, known) in known.iter_mut().enumerate() {
            *known &= explained.get(at).copied().unwrap_or(true);
        }
    }
    let mut useful = status
        || known
            .iter()
            .enumerate()
            .any(|(at, k)| *k && (3..len.saturating_sub(2)).contains(&at));
    let mut found = Vec::new();
    if let Some(at) = family.serial.filter(|_| status) {
        found.push(Place::new(Why::Serial, at, family.serial_size));
    }
    if let Some((_, at, size)) = family
        .key_place
        .filter(|&(key, _, _)| kind == Kind::Feature && key == id)
    {
        found.push(Place::new(Why::Key, at, size));
    }
    if family
        .names
        .is_some_and(|names| kind == Kind::Feature && names.report == id)
    {
        match name_slots(len) {
            Some(slots) => {
                useful = true;
                found.extend((0..slots.count).map(|n| Place {
                    slot: n + 1,
                    ..Place::new(Why::Name, slots.first + n * NAME, NAME)
                }));
                found.extend(
                    slots
                        .picture
                        .map(|(at, size)| Place::new(Why::Picture, at, size)),
                );
            }
            None if publish_unexplained => return Err(tr_later("names at an unknown place").into()),
            None => {}
        }
    }
    if publish_unexplained {
        return Ok(found);
    }
    if !useful {
        return Err(UNEXPLAINED.into());
    }
    for place in &found {
        let end = (place.at + place.len).min(len);
        known[place.at.min(end)..end].fill(true);
    }
    let mut at = 0;
    while at < len {
        let size = known[at..].iter().take_while(|k| !**k).count();
        if size > 0 {
            found.push(Place::new(Why::Unexplained, at, size));
        }
        at += size + 1;
    }
    Ok(found)
}

#[derive(Default)]
struct Packed {
    files: BTreeMap<String, Vec<u8>>,
    lines: Vec<(u64, u8, Vec<u8>)>,
    changed: Vec<(Kind, u8, usize, usize, Why)>,
    missing: Vec<Missing>,
    blanked: usize,
}

impl Packed {
    fn take(&mut self, kind: Kind, id: u8, raw: &[Vec<u8>], masked: Masked) -> Vec<Vec<u8>> {
        for (at, len, why) in masked.changed {
            if why == Why::Unexplained {
                self.blanked += (at..at + len)
                    .filter(|&at| raw.iter().any(|r| r.get(at).is_some_and(|&b| b != 0)))
                    .count();
            }
            self.changed.push((kind, id, at, len, why));
        }
        masked.reports
    }

    fn leave_out(&mut self, kind: Kind, id: u8, why: impl Into<String>) {
        self.missing.push(Missing {
            what: report_name(kind, id),
            why: why.into(),
        });
    }
}

fn pack(recording: &Recording, mask: &Mask, publish_unexplained: bool) -> Packed {
    let family = families::of(recording);
    let mut packed = Packed {
        missing: recording.missing.clone(),
        ..Packed::default()
    };
    let place = recording.place;
    let little = family.little;
    let withheld = |kind: Kind, id: u8| {
        family
            .withheld
            .iter()
            .find(|w| (w.kind, w.id) == (kind, id))
            .map(|w| w.why)
    };
    let serial_string = recording
        .files
        .get("usb-descriptors.bin")
        .and_then(|raw| raw.get(16).copied())
        .filter(|&index| index != 0)
        .map(|index| format!("string{index}.bin"));
    for (name, raw) in &recording.files {
        let Some(id) = feature_id(name) else {
            let public = if serial_string.as_ref() == Some(name) {
                mask.usb_serial(place, raw)
            } else {
                mask.file(raw)
            };
            packed.files.insert(name.clone(), public);
            continue;
        };
        let raw = std::slice::from_ref(raw);
        let report = Report {
            kind: Kind::Feature,
            id,
            raw,
        };
        let masked = match withheld(Kind::Feature, id) {
            Some(why) => Err(why.to_owned()),
            None => places(family, &report, publish_unexplained)
                .and_then(|places| Ok(mask.reports(place, What::Feature, little, &places, raw)?)),
        };
        match masked {
            Ok(masked) => {
                let public = packed.take(Kind::Feature, id, raw, masked);
                packed
                    .files
                    .extend(public.into_iter().map(|r| (name.clone(), r)));
            }
            Err(why) => packed.leave_out(Kind::Feature, id, why),
        }
    }
    let ids: BTreeSet<u8> = recording
        .stream
        .iter()
        .filter_map(|(_, r)| r.first().copied())
        .collect();
    for id in ids {
        let kind = match family.status {
            Some((kind, status)) if status == id => kind,
            _ => Kind::Input,
        };
        let (times, raw): (Vec<u64>, Vec<Vec<u8>>) = recording
            .stream
            .iter()
            .filter(|(_, r)| r.first() == Some(&id))
            .cloned()
            .unzip();
        let report = Report {
            kind,
            id,
            raw: &raw,
        };
        let masked = match withheld(kind, id) {
            Some(why) => Err(why.to_owned()),
            None => places(family, &report, publish_unexplained)
                .and_then(|places| Ok(mask.reports(place, What::Status, little, &places, &raw)?)),
        };
        match masked {
            Ok(masked) => {
                let public = packed.take(kind, id, &raw, masked);
                packed
                    .lines
                    .extend(times.into_iter().zip(public).map(|(at, r)| (at, id, r)));
            }
            Err(why) => packed.leave_out(kind, id, why),
        }
    }
    packed.lines.sort_by_key(|&(at, _, _)| at);
    packed
}

struct About {
    folder: String,
    unit: u16,
    model: String,
    firmware: u16,
}

fn reason(why: &str) -> String {
    match why {
        UNEXPLAINED => tr("nobody can explain it yet"),
        "picture" => tr("it holds a picture of the display"),
        "name" => tr("it holds names"),
        crate::mask::HALF => tr("it may hold half of a serial number"),
        why => tr(why),
    }
}

fn changes(folder: &str, packed: &Packed, options: &Publish) -> Vec<String> {
    let has = |why: Why| packed.changed.iter().filter(|c| c.4 == why).count();
    let mut found = Vec::new();
    if has(Why::Serial) > 0 || packed.files.keys().any(|name| name.starts_with("string")) {
        // i18n: {0} is the name of a folder
        found.push(trf(
            "{0}: a made-up number stands in for the serial number.",
            &[&folder],
        ));
    }
    if has(Why::Key) > 0 {
        found.push(trf("{0}: the device key is zero.", &[&folder]));
    }
    if has(Why::Name) > 0 {
        // i18n: {0} is the name of a folder, {n} how many names there were; keep Name1
        found.push(trn(
            "{0}: {n} name is replaced by a neutral one such as Name1.",
            "{0}: {n} names are replaced by neutral ones such as Name1.",
            has(Why::Name),
            &[&folder],
        ));
    }
    if has(Why::Picture) > 0 {
        found.push(trf(
            "{0}: small pictures behind the names are zero.",
            &[&folder],
        ));
    }
    if packed.blanked > 0 {
        found.push(trn(
            "{0}: {n} byte nobody can explain yet is zero.",
            "{0}: {n} bytes nobody can explain yet are zero.",
            packed.blanked,
            &[&folder],
        ));
    }
    if options.unexplained {
        found.push(trf(
            "{0}: bytes nobody can explain yet are included as read.",
            &[&folder],
        ));
    }
    for missing in &packed.missing {
        // i18n: {0} is the name of a folder, {1} a report such as "feature 0x05", {2} the reason
        found.push(trf(
            "{0}: left out {1}, {2}.",
            &[&folder, &tr(&missing.what), &reason(&missing.why)],
        ));
    }
    found
}

pub(crate) fn public(
    recordings: &[Recording],
    answers: &Answers,
    options: &Publish,
) -> Result<Package, String> {
    let mask = Mask::new(
        recordings
            .iter()
            .flat_map(|r| serials(r).into_iter().map(|serial| (r.place, serial))),
    );
    let part = |path: &str, folder: &str| {
        let mut parts = path.split('/');
        (parts.next() == Some(folder)).then(|| parts.next().map(str::to_owned))?
    };
    let mut taken: BTreeSet<String> = options
        .existing
        .iter()
        .filter_map(|path| part(path, "fixtures"))
        .collect();
    let mut package = Package::default();
    let mut included = Vec::new();
    for recording in recordings {
        if options.leave_out.contains(&recording.place) {
            continue;
        }
        let family = families::of(recording);
        let packed = pack(recording, &mask, options.unexplained);
        let model = model(recording, family);
        let first = family.status.and_then(|(_, id)| {
            let (_, report) = recording
                .stream
                .iter()
                .find(|(_, r)| r.first() == Some(&id))?;
            family.word(report, family.firmware?)
        });
        let firmware = first.unwrap_or(0);
        let known = options.same_unit.get(&recording.place);
        let (unit, folder) = known.map_or_else(
            || unit(&model, firmware, &taken),
            |folder| (1, folder.clone()),
        );
        taken.insert(folder.clone());
        let about = About {
            folder,
            unit,
            model,
            firmware,
        };
        let status = family.status.map_or(1, |(_, id)| id);
        let mut files = packed.files.clone();
        files.insert(
            "status.jsonl".into(),
            status_lines(&packed.lines, status).into(),
        );
        if let Some(read) = &recording.pages {
            let private = |text: &str| options.words.stops(text.as_bytes()).is_some();
            let names = pages::names(recordings, recording);
            let mut text = String::new();
            for line in pages::public(read, &names, private) {
                text.push_str(&format!("{line}\n"));
            }
            files.insert("pages.jsonl".into(), mask.words(&text).into());
        }
        files.insert(
            "device.json".into(),
            device_json(recording, &about, &packed, options).into(),
        );
        files.insert(
            "README.md".into(),
            readme(recording, &about, &packed, options).into(),
        );
        check::private(&files, recording, &mask, options)?;
        check::rebuild(&files, recording)?;
        if known.is_some() {
            files.retain(|name, _| {
                let path = format!("fixtures/{}/{name}", about.folder);
                ADDED_LATER.contains(&name.as_str()) && !options.existing.contains(&path)
            });
        } else {
            package
                .changes
                .extend(changes(&about.folder, &packed, options));
        }
        package.files.extend(
            files
                .into_iter()
                .map(|(name, data)| (format!("fixtures/{}/{name}", about.folder), data)),
        );
        included.push((recording, about));
    }
    if included.is_empty() {
        return Err(tr("No device is left to copy."));
    }
    let mut typed = included
        .iter()
        .filter_map(|(recording, _)| answers.devices.get(&recording.place))
        .flat_map(ask::Device::typed);
    if let Some(word) = typed.find_map(|text| options.words.stops(text.as_bytes())) {
        // i18n: {0} is a name or mail address the person typed
        return Err(trf(
            "One of your answers holds “{0}”. Take it out, then try again.",
            &[&word],
        ));
    }
    let setup = setup(&included, answers, &mask, options);
    let text = serde_json::to_string_pretty(&setup).map_err(|error| error.to_string())? + "\n";
    let folders: Vec<&str> = included
        .iter()
        .map(|(_, about)| about.folder.as_str())
        .collect();
    let together = folders.join("+");
    let mut name = together.clone();
    let mut number = 1;
    while options.existing.contains(&format!("setups/{name}.json")) {
        number += 1;
        name = format!("{together}-{number}");
    }
    package
        .files
        .push((format!("setups/{name}.json"), text.into_bytes()));
    package.files.sort();
    let devices: Vec<String> = included
        .iter()
        .map(|(recording, about)| format!("{} {}", recording.product_name, about.firmware))
        .collect();
    package.title = format!("Devices: recordings of {}", devices.join(", "));
    package.branch = format!("devices/{}", folders.join("-"));
    package.body = format!(
        "{}Read on {} with Coldplate's device collector {VERSION}. The collector only read.\n\n{}\n\n\
         Serial numbers and names are replaced. {}\n\n`setups/{name}.json` starts all devices together.\n",
        if options.example {
            "These devices are made up. Do not publish this.\n\n"
        } else {
            ""
        },
        options.recorded,
        folders
            .iter()
            .map(|f| format!("- `fixtures/{f}`"))
            .collect::<Vec<_>>()
            .join("\n"),
        if options.unexplained {
            "The owner agreed to publish bytes nobody can explain yet."
        } else {
            "Bytes nobody can explain yet are zero."
        },
    );
    Ok(package)
}

pub(crate) fn blanks(package: &Package) -> bool {
    package
        .files
        .iter()
        .filter(|(path, _)| path.ends_with("/device.json"))
        .any(|(_, data)| {
            let about: Value = serde_json::from_slice(data).unwrap_or_default();
            ["changed", "missing"].iter().any(|key| {
                about[key]
                    .as_array()
                    .is_some_and(|all| all.iter().any(|entry| entry["why"] == UNEXPLAINED))
            })
        })
}

pub(crate) fn holds(package: &Package) -> Vec<String> {
    package
        .files
        .iter()
        .filter_map(|(path, data)| {
            let folder = path
                .strip_prefix("fixtures/")?
                .strip_suffix("/device.json")?;
            let about: Value = serde_json::from_slice(data).ok()?;
            let settings = !about["settings"].is_null();
            let names = !about["names"].is_null();
            let reports = package
                .files
                .iter()
                .filter(|(path, _)| {
                    path.strip_prefix("fixtures/")
                        .and_then(|path| path.strip_prefix(folder))
                        .is_some_and(|name| name.starts_with("/feature-"))
                })
                .count();
            let mut parts = vec![tr("USB description")];
            if settings {
                parts.push(tr("settings"));
            }
            if names {
                parts.push(tr("neutral names"));
            }
            if package
                .files
                .iter()
                .any(|(path, _)| *path == format!("fixtures/{folder}/pages.jsonl"))
            {
                parts.push(tr("pages of the Windows software"));
            }
            let other = reports - usize::from(settings) - usize::from(names);
            if other > 0 {
                parts.push(trn("{n} other report", "{n} other reports", other, &[]));
            }
            let statuses = about["statuses"].as_u64().unwrap_or(0) as usize;
            parts.push(trn(
                "{n} status report",
                "{n} status reports",
                statuses,
                &[],
            ));
            Some(format!("{folder}: {}", parts.join(", ")))
        })
        .collect()
}
