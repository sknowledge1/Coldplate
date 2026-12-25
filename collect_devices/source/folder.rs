use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::time::{SystemTime, UNIX_EPOCH};

use coldplate_i18n::{tr, tr_later, trf};
use coldplate_proto::aquaero4::{self, USB_PRODUCT_ID as AQUAERO_4};
use serde_json::Value;

use crate::ask::{self, Answers};
use crate::families::{self, Family, NAME, name_slots};
use crate::mask::{Mask, Masked, Place, Serial, What, Why, Words};
use crate::record::{Kind, Missing, Package, Recording, Step, Write};

mod check;
mod disk;
mod pages;
mod reactions;
mod same;
#[cfg(test)]
mod tests;
mod write;

pub(crate) use disk::{keep, save};
#[cfg(any(windows, test))]
pub(crate) use pages::is_reading;
use reactions::{Hidden, LEFT_OUT};
pub(crate) use same::{Known, known, needed, nothing_new, pages_wanted, without_pages};
use write::{device_json, read_status, readme, setup, status_lines};

type Files = BTreeMap<String, Vec<u8>>;

const UNEXPLAINED: &str = "unexplained";
pub(crate) const EVERY: &str = "every report";
pub(crate) const OTHER_STRINGS: &str = "other USB strings";
pub(crate) const UNSTEADY: &str = "a steady ";
const ADDED_LATER: [&str; 2] = [reactions::FILE, "pages.jsonl"];
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Default)]
pub(crate) struct Publish {
    pub example: bool,
    pub unexplained: bool,
    pub existing: Option<Vec<String>>,
    pub leave_out: BTreeSet<u8>,
    pub same_unit: BTreeMap<u8, String>,
    pub published: Files,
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

    #[cfg(test)]
    pub fn checked(existing: &[&str]) -> Self {
        Self {
            existing: Some(existing.iter().map(|&path| path.into()).collect()),
            ..Self::today()
        }
    }

    fn there(&self) -> &[String] {
        self.existing.as_deref().unwrap_or_default()
    }
}

pub(crate) fn by_date(day: &str) -> u32 {
    day.replace('-', "").parse().unwrap_or(2)
}

pub(crate) fn has_date(folder: &str) -> bool {
    folder
        .rsplit('-')
        .next()
        .is_some_and(|unit| unit.len() == 8)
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

fn feature_name(id: u8) -> String {
    format!("feature-{id:02x}.bin")
}

fn report_name(kind: Kind, id: u8) -> String {
    format!("{} 0x{id:02x}", kind.text())
}

fn unit(model: &str, firmware: u16, taken: &BTreeSet<String>, mut unit: u32) -> (u32, String) {
    let first = format!("{model}-{firmware}");
    loop {
        let name = match unit {
            1 => first.clone(),
            _ => format!("{first}-{unit}"),
        };
        if !taken.contains(&name) {
            return (unit, name);
        }
        unit += 1;
    }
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

fn firmware(recording: &Recording) -> u16 {
    let family = families::of(recording);
    let first = family.status.and_then(|(_, id)| {
        let (_, report) = recording
            .stream
            .iter()
            .find(|(_, r)| r.first() == Some(&id))?;
        family.word(report, family.firmware?)
    });
    first.unwrap_or(0)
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

struct Places {
    hidden: Vec<Place>,
    unknown: Vec<Range<usize>>,
}

fn places(family: &Family, report: &Report, publish_unexplained: bool) -> Result<Places, String> {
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
    if !useful && !publish_unexplained {
        return Err(UNEXPLAINED.into());
    }
    for place in &found {
        let end = (place.at + place.len).min(len);
        known[place.at.min(end)..end].fill(true);
    }
    let mut unknown = Vec::new();
    let mut at = 0;
    while at < len {
        let size = known[at..].iter().take_while(|k| !**k).count();
        if size > 0 {
            unknown.push(at..at + size);
        }
        at += size + 1;
    }
    if !publish_unexplained {
        let blank = |range: Range<usize>| Place::new(Why::Unexplained, range.start, range.len());
        found.extend(unknown.drain(..).map(blank));
    }
    Ok(Places {
        hidden: found,
        unknown,
    })
}

#[derive(Default)]
struct Packed {
    files: Files,
    lines: Vec<(u64, u8, Vec<u8>)>,
    reactions: Vec<Step>,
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

fn tested(recording: &Recording, id: u8) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    for step in &recording.reactions {
        if let Write::Feature(data) = &step.write
            && data.first() == Some(&id)
        {
            found.push(data.clone());
            found.extend(step.read.clone());
        }
    }
    found
}

fn pack(
    recording: &Recording,
    mask: &Mask,
    publish_unexplained: bool,
    published: Option<&Files>,
) -> Packed {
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
    let mut hidden = BTreeMap::new();
    let mut followed = Vec::new();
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
            raw: &[raw, &tested(recording, id)].concat(),
        };
        let masked = match withheld(Kind::Feature, id) {
            Some(why) => Err(why.to_owned()),
            None => places(family, &report, publish_unexplained).and_then(|found| {
                let Places { hidden, unknown } = found;
                let masked = mask.reports(place, What::Feature, little, &hidden, &unknown, raw)?;
                Ok((hidden, masked))
            }),
        };
        match masked {
            Ok((places, masked)) => {
                let changed = masked.changed.clone();
                hidden.insert(id, Hidden { places, changed });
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
        let (times, mut raw): (Vec<u64>, Vec<Vec<u8>>) = recording
            .stream
            .iter()
            .filter(|(_, r)| r.first() == Some(&id))
            .cloned()
            .unzip();
        if family.status == Some((kind, id)) {
            let after = recording.reactions.iter().flat_map(|step| &step.status);
            raw.extend(after.map(|(_, report)| report.clone()));
        }
        let report = Report {
            kind,
            id,
            raw: &raw,
        };
        let masked = match withheld(kind, id) {
            Some(why) => Err(why.to_owned()),
            None => places(family, &report, publish_unexplained).and_then(|found| {
                let Places { hidden, unknown } = found;
                Ok(mask.reports(place, What::Status, little, &hidden, &unknown, &raw)?)
            }),
        };
        match masked {
            Ok(masked) => {
                let mut public = packed.take(kind, id, &raw, masked);
                followed.extend(public.split_off(times.len()));
                packed
                    .lines
                    .extend(times.into_iter().zip(public).map(|(at, r)| (at, id, r)));
            }
            Err(why) => packed.leave_out(kind, id, why),
        }
    }
    packed.lines.sort_by_key(|&(at, _, _)| at);
    if let Some((at, own)) = published.and_then(|files| shown_serial(family, files)) {
        for report in &mut followed {
            if let Some(place) = report.get_mut(at..at + own.len()) {
                place.copy_from_slice(&own);
            }
        }
    }
    let own = published.unwrap_or(&packed.files);
    match reactions::public(recording, mask, &hidden, own, followed) {
        Some((steps, changed)) => {
            packed.reactions = steps;
            for change in changed {
                if !packed.changed.contains(&change) {
                    packed.changed.push(change);
                }
            }
        }
        None => packed.missing.push(Missing {
            what: LEFT_OUT.into(),
            why: tr_later("they need a report that is not in the folder").into(),
        }),
    }
    packed
}

fn shown_serial(family: &Family, files: &Files) -> Option<(usize, Vec<u8>)> {
    let text = String::from_utf8_lossy(files.get("status.jsonl")?);
    let lines = read_status(&text)?;
    let (_, _, status) = lines.iter().find(|(_, id, _)| id.is_none())?;
    let at = family.serial?;
    Some((at, status.get(at..at + family.serial_size)?.to_vec()))
}

struct About {
    name: String,
    folder: String,
    new: bool,
    unit: u32,
    model: String,
    firmware: u16,
    tests: usize,
    adds: bool,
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

fn plain(family: &Family, what: &str) -> String {
    let (what, steady) = match what.strip_prefix(UNSTEADY) {
        Some(what) => (what, false),
        None => (what, true),
    };
    let report = what.split_once(" 0x");
    let report = report.and_then(|(kind, id)| Some((kind, u8::from_str_radix(id, 16).ok()?)));
    let text = match report {
        Some(("feature", id)) if family.settings == Some(id) => tr("settings"),
        Some(("feature", id)) if family.names.is_some_and(|names| names.report == id) => {
            tr("names")
        }
        // i18n: {0} is a number such as 0x05
        Some((_, id)) => trf("report {0}", &[&format!("{id:#04x}")]),
        None if what == "pages.jsonl" => tr("pages of the Windows software"),
        None if what.starts_with("pages.jsonl") => tr("some pages of the Windows software"),
        None if what.starts_with("status") => tr("readings"),
        None if what == EVERY => tr("readings and settings"),
        None if what.ends_with(".bin") || what == OTHER_STRINGS => {
            tr("part of the USB description")
        }
        None => tr(what),
    };
    if steady {
        text
    } else {
        // i18n: {0} is what was read, such as settings
        trf("a steady reading of {0}", &[&text])
    }
}

fn left_out(name: &str, family: &Family, missing: &Missing) -> String {
    // i18n: {0} is a device, {1} what was left out, such as settings, {2} the reason
    trf(
        "{0}: left out {1}, {2}.",
        &[&name, &plain(family, &missing.what), &reason(&missing.why)],
    )
}

fn without_stored_names(recording: &Recording) -> Recording {
    let mut own = recording.clone();
    if own.product == AQUAERO_4 {
        for (_, report) in &mut own.stream {
            aquaero4::blank_private(report);
        }
    }
    own
}

fn changes(recording: &Recording, name: &str, packed: &Packed, unexplained: bool) -> Vec<String> {
    let has = |why: Why| packed.changed.iter().filter(|c| c.4 == why).count();
    let mut found = Vec::new();
    if recording.product == AQUAERO_4 {
        // i18n: {0} is a device
        found.push(trf(
            "{0}: the serial number and the names stored on it are zero.",
            &[&name],
        ));
    }
    if has(Why::Serial) > 0 || packed.files.keys().any(|name| name.starts_with("string")) {
        // i18n: {0} is a device
        found.push(trf(
            "{0}: a made-up number stands in for the serial number.",
            &[&name],
        ));
    }
    if has(Why::Key) > 0 {
        found.push(trf("{0}: the device key is zero.", &[&name]));
    }
    if has(Why::Name) > 0 {
        let replaced = packed.changed.iter().filter(|c| c.4 == Why::Name);
        let names = replaced.filter_map(|&(_, id, at, len, _)| {
            let report = recording.files.get(&feature_name(id))?;
            Some(families::name(report.get(at..at + len)?))
        });
        let names = names.collect::<Vec<_>>().join(", ");
        // i18n: {0} is a device, {1} the names that were replaced; keep Name1
        found.push(trf(
            "{0}: neutral names such as Name1 stand in for: {1}",
            &[&name, &names],
        ));
    }
    if has(Why::Picture) > 0 {
        found.push(trf(
            "{0}: small pictures behind the names are zero.",
            &[&name],
        ));
    }
    if packed.blanked > 0 {
        found.push(trf("{0}: bytes nobody can explain yet are zero.", &[&name]));
    }
    if unexplained {
        found.push(trf(
            "{0}: bytes nobody can explain yet are included as read.",
            &[&name],
        ));
    }
    let family = families::of(recording);
    found.extend(packed.missing.iter().map(|m| left_out(name, family, m)));
    found.dedup();
    found
}

pub(crate) fn public(
    recordings: &[Recording],
    answers: &Answers,
    options: &Publish,
) -> Result<Package, String> {
    let blanked: Vec<Recording>;
    let recordings = if recordings.iter().any(|r| r.product == AQUAERO_4) {
        blanked = recordings.iter().map(without_stored_names).collect();
        &blanked
    } else {
        recordings
    };
    let mask = Mask::new(
        recordings
            .iter()
            .flat_map(|r| serials(r).into_iter().map(|serial| (r.place, serial))),
    );
    let part = |path: &str, folder: &str| {
        let mut parts = path.split('/');
        (parts.next() == Some(folder)).then(|| parts.next().map(str::to_owned))?
    };
    let there = options.there();
    let mut taken: BTreeSet<String> = there
        .iter()
        .filter_map(|path| part(path, "fixtures"))
        .collect();
    let first = match options.existing {
        Some(_) => 1,
        None => by_date(&options.recorded),
    };
    let mut package = Package::default();
    let mut included = Vec::new();
    for recording in recordings {
        if options.leave_out.contains(&recording.place) {
            continue;
        }
        let family = families::of(recording);
        let known = options.same_unit.get(&recording.place);
        let published = known.map(|folder| -> Files {
            let own = |path: &str| Some(path.strip_prefix(&format!("fixtures/{folder}/"))?.into());
            let all = options.published.iter();
            all.filter_map(|(path, data)| Some((own(path)?, data.clone())))
                .collect()
        });
        let mut packed = pack(recording, &mask, options.unexplained, published.as_ref());
        let model = model(recording, family);
        let firmware = firmware(recording);
        let (unit, folder) = known.map_or_else(
            || unit(&model, firmware, &taken, first),
            |folder| (1, folder.clone()),
        );
        taken.insert(folder.clone());
        let mut about = About {
            name: ask::label(recordings, recording),
            folder,
            new: known.is_none(),
            unit,
            model,
            firmware,
            tests: reactions::tests(packed.reactions.iter().map(|step| step.test)),
            adds: true,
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
        let own = published.as_ref().unwrap_or(&packed.files);
        if !packed.reactions.is_empty() {
            let text = reactions::lines(&packed.reactions, own, &options.recorded);
            files.insert(reactions::FILE.into(), text.into());
        }
        files.insert(
            "device.json".into(),
            device_json(recording, &about, &packed, options).into(),
        );
        files.insert(
            "README.md".into(),
            readme(recording, &about, &packed, options).into(),
        );
        check::private(&files, own, recording, &mask, options)?;
        check::rebuild(&files, own, recording)?;
        let mut blanks = packed.missing.iter().any(|m| m.why == UNEXPLAINED)
            || packed.changed.iter().any(|c| c.4 == Why::Unexplained);
        let mut unexplained = options.unexplained;
        if known.is_some() {
            let has = |name: &str| there.contains(&format!("fixtures/{}/{name}", about.folder));
            files.retain(|name, _| ADDED_LATER.contains(&name.as_str()) && !has(name));
            let left = |m: &Missing| m.what == LEFT_OUT && !has(reactions::FILE);
            packed.missing.retain(left);
            if !files.contains_key(reactions::FILE) {
                about.tests = 0;
                packed.blanked = 0;
                unexplained = false;
            }
            about.adds = !files.is_empty();
            blanks &= about.tests > 0 || !packed.missing.is_empty();
        }
        package.changes.extend(match packed.missing.first() {
            _ if about.adds => changes(recording, &about.name, &packed, unexplained),
            Some(missing) => vec![left_out(&about.name, family, missing)],
            None => vec![if recording.reactions.is_empty() {
                // i18n: {0} is a device
                trf(
                    "{0}: nothing to add. The folder already has a recording of this device.",
                    &[&about.name],
                )
            } else {
                // i18n: {0} is a device
                trf(
                    "{0}: nothing to add. The folder already has test results.",
                    &[&about.name],
                )
            }],
        });
        package.blanks |= blanks;
        package
            .names
            .insert(about.folder.clone(), about.name.clone());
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
    if !included.iter().any(|(_, about)| about.adds) {
        return Ok(package);
    }
    let typed = included
        .iter()
        .filter_map(|(recording, _)| answers.devices.get(&recording.place))
        .flat_map(ask::Device::typed);
    if let Some(problem) = private(typed, &options.words) {
        return Err(problem);
    }
    let setup = setup(&included, answers, &mask, options);
    let text = serde_json::to_string_pretty(&setup).map_err(|error| error.to_string())? + "\n";
    let folders = |included: &[(&Recording, About)]| -> Vec<String> {
        let folders = included.iter().map(|(_, about)| about.folder.clone());
        folders.collect()
    };
    let together = folders(&included).join("+");
    let mut name = together.clone();
    let mut number = 1;
    while there.contains(&format!("setups/{name}.json")) {
        number += 1;
        name = format!("{together}-{number}");
    }
    package
        .files
        .push((format!("setups/{name}.json"), text.into_bytes()));
    package.files.sort();
    included.retain(|(_, about)| about.adds);
    let devices = |new: bool| {
        let same = included.iter().filter(|(_, about)| about.new == new);
        let names = same.map(|(r, about)| format!("{} {}", r.product_name, about.firmware));
        names.collect::<Vec<_>>().join(", ")
    };
    package.title = match (devices(true), devices(false)) {
        (new, old) if old.is_empty() => format!("Devices: recordings of {new}"),
        (new, old) if new.is_empty() => format!("Devices: additions to the recording of {old}"),
        (new, old) => format!("Devices: recordings of {new}, additions to {old}"),
    };
    package.branch = format!("devices/{}", folders(&included).join("-"));
    package.body = format!(
        "{}Read on {} with Coldplate's device collector {VERSION}. {}\n\n{}\n\n\
         Serial numbers and names read from the devices are replaced. {}\n\n`setups/{name}.json` starts all devices together.\n",
        if options.example {
            "These devices are made up. Do not publish this.\n\n"
        } else {
            ""
        },
        options.recorded,
        if included.iter().any(|(_, about)| about.tests > 0) {
            "The owner agreed to tests that write. `reactions.jsonl` holds them."
        } else {
            "The collector only read."
        },
        included
            .iter()
            .map(|(_, about)| match about.tests {
                0 => format!("- `fixtures/{}`", about.folder),
                n => format!("- `fixtures/{}`, tests: {n}", about.folder),
            })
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

pub(crate) fn private<'a>(
    mut typed: impl Iterator<Item = &'a str>,
    words: &Words,
) -> Option<String> {
    let word = typed.find_map(|text| words.stops(text.as_bytes()))?;
    // i18n: {0} is a name or mail address the person typed
    Some(trf(
        "One of your answers holds “{0}”. Take it out, then try again.",
        &[&word],
    ))
}

pub(crate) fn holds_tests(package: &Package) -> bool {
    let mut paths = package.files.iter().map(|(path, _)| path);
    paths.any(|path| path.ends_with(reactions::FILE))
}

pub(crate) fn holds(package: &Package) -> Vec<String> {
    let mut folders: BTreeMap<&str, BTreeMap<&str, &[u8]>> = BTreeMap::new();
    for (path, data) in &package.files {
        let path = path.strip_prefix("fixtures/");
        if let Some((folder, name)) = path.and_then(|path| path.split_once('/')) {
            folders.entry(folder).or_default().insert(name, data);
        }
    }
    let mut found: Vec<String> = folders
        .into_iter()
        .map(|(folder, files)| {
            let about = files.get("device.json");
            let about: Option<Value> = about.and_then(|data| serde_json::from_slice(data).ok());
            let mut parts = Vec::new();
            if let Some(about) = &about {
                let settings = !about["settings"].is_null();
                let names = !about["names"].is_null();
                parts.push(tr("USB description"));
                if settings {
                    parts.push(tr("settings"));
                }
                if names {
                    parts.push(tr("neutral names"));
                }
                let reports = files.keys().filter(|name| feature_id(name).is_some());
                if reports.count() > usize::from(settings) + usize::from(names) {
                    parts.push(tr("other reports"));
                }
                if about["statuses"].as_u64() > Some(0) {
                    parts.push(tr("readings"));
                }
            }
            if files.contains_key("pages.jsonl") {
                parts.push(tr("pages of the Windows software"));
            }
            if files.contains_key(reactions::FILE) {
                parts.push(tr("test results"));
            }
            format!("{}: {}", called(package, folder), parts.join(", "))
        })
        .collect();
    if setup_in(package).is_some() {
        found.push(tr("Your answers to the questions"));
    }
    found
}

pub(crate) fn paths(package: &Package) -> Vec<String> {
    package.files.iter().map(|(path, _)| path.clone()).collect()
}

fn called<'a>(package: &'a Package, folder: &'a str) -> &'a str {
    package.names.get(folder).map_or(folder, String::as_str)
}

fn setup_in(package: &Package) -> Option<Value> {
    let mut files = package.files.iter();
    let (_, text) = files.find(|(path, _)| path.starts_with("setups/"))?;
    serde_json::from_slice(text).ok()
}

pub(crate) fn as_typed() -> String {
    tr("Your answers become public as you typed them:")
}

pub(crate) fn typed(package: &Package) -> Vec<String> {
    let setup = setup_in(package).unwrap_or_default();
    let devices = setup["devices"].as_array().into_iter().flatten();
    devices
        .flat_map(|device| {
            let name = called(package, device["folder"].as_str().unwrap_or_default());
            let texts = ask::TYPED.iter();
            let texts = texts.filter_map(|key| device["said"][*key].as_str());
            texts.map(move |text| format!("{name}: {text}"))
        })
        .collect()
}
