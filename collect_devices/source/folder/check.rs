use coldplate_i18n::trf;
use coldplate_proto::checksum::report_checksum_is_valid;
use serde_json::{Value, json};

use super::write::read_status;
use super::{Files, Publish, feature_id, reactions, report_name};
use crate::families;
use crate::mask::Mask;
use crate::record::{Kind, Recording, Write};

pub(super) fn private(
    files: &Files,
    own: &Files,
    recording: &Recording,
    mask: &Mask,
    options: &Publish,
) -> Result<(), String> {
    let name = &recording.product_name;
    let refuse = |file: &str, word: &str| {
        // i18n: {0} is a device, {1} a file, {2} a private word such as the person's user name
        trf(
            "{0}: {1} still holds “{2}”, so no copy was made. Leave out this device or the bytes nobody can explain.",
            &[name, &file, &word],
        )
    };
    let left = |report: &Vec<u8>| options.words.stops(report).or_else(|| mask.left_in(report));
    for (file, data) in files {
        let text = String::from_utf8_lossy(data);
        let found = if file == "status.jsonl" {
            let lines = read_status(&text).unwrap_or_default();
            lines.iter().find_map(|(_, _, report)| left(report))
        } else if file == reactions::FILE {
            let lines = reactions::read(&text, own).unwrap_or_default();
            lines.iter().flat_map(|line| line.reports()).find_map(left)
        } else if feature_id(file).is_some() {
            left(data)
        } else if file.ends_with(".bin") {
            options
                .words
                .stops_factory_text(data)
                .or_else(|| mask.left_in(data))
        } else {
            mask.left_in(data)
        };
        if let Some(word) = found {
            return Err(refuse(file, &word));
        }
    }
    options
        .words
        .stops(recording.software.as_bytes())
        .map_or(Ok(()), |word| Err(refuse("device.json", &word)))
}

pub(super) fn rebuild(files: &Files, own: &Files, recording: &Recording) -> Result<(), String> {
    let wrong = |what: &str| {
        // i18n: {0} is a device, {1} a file or report
        trf(
            "{0}: the copy of {1} differs from what was read, so no copy was made.",
            &[&recording.product_name, &what],
        )
    };
    let family = families::of(recording);
    let (status_kind, status) = family.status.unwrap_or((Kind::Input, 1));
    let about: Value = files
        .get("device.json")
        .and_then(|data| serde_json::from_slice(data).ok())
        .ok_or_else(|| wrong("device.json"))?;
    let listed = |key: &str| about[key].as_array().cloned().unwrap_or_default();
    let (changed, missing) = (listed("changed"), listed("missing"));
    let allowed = |kind: Kind, id: u8, at: usize| {
        changed.iter().any(|place| {
            let number = |value: &Value| value.as_u64().unwrap_or(0) as usize;
            let (start, len) = (number(&place["offset"]), number(&place["length"]));
            place["report"] == json!([kind as u8, id]) && (start..start + len).contains(&at)
        })
    };
    let same = |kind: Kind, id: u8, raw: &[u8], public: &[u8]| {
        let sealed = family.sealed(kind, id, raw);
        raw.len() == public.len()
            && (!sealed || report_checksum_is_valid(public))
            && raw.iter().zip(public).enumerate().all(|(at, (a, b))| {
                a == b || (sealed && at + 2 >= raw.len()) || allowed(kind, id, at)
            })
    };
    let named = |kind: Kind, id: u8| {
        let name = report_name(kind, id);
        missing.iter().any(|m| m["what"] == json!(name))
    };
    for (name, raw) in &recording.files {
        let Some(id) = feature_id(name) else {
            if !files.contains_key(name) {
                return Err(wrong(name));
            }
            continue;
        };
        let sound = match files.get(name) {
            Some(public) => same(Kind::Feature, id, raw, public),
            None => named(Kind::Feature, id),
        };
        if !sound {
            return Err(wrong(name));
        }
    }
    let text = files
        .get("status.jsonl")
        .map(|data| String::from_utf8_lossy(data));
    let lines = text
        .and_then(|text| read_status(&text))
        .ok_or_else(|| wrong("status.jsonl"))?;
    let mut lines = lines.iter();
    for (at, raw) in &recording.stream {
        let Some(&id) = raw.first() else { continue };
        let kind = if id == status {
            status_kind
        } else {
            Kind::Input
        };
        if named(kind, id) {
            continue;
        }
        let found = lines.next().ok_or_else(|| wrong("status.jsonl"))?;
        let expected = (id != status).then_some(id);
        if found.0 != *at || found.1 != expected || !same(kind, id, raw, &found.2) {
            return Err(wrong("status.jsonl"));
        }
    }
    if lines.next().is_some() {
        return Err(wrong("status.jsonl"));
    }
    if missing.iter().any(|m| m["what"] == reactions::LEFT_OUT) {
        return Ok(());
    }
    let lines = match files.get(reactions::FILE) {
        Some(data) => reactions::read(&String::from_utf8_lossy(data), own),
        None => Some(Vec::new()),
    };
    let lines = lines.filter(|lines| lines.len() == recording.reactions.len());
    let lines = lines.ok_or_else(|| wrong(reactions::FILE))?;
    let no_status = named(status_kind, status);
    for (line, step) in lines.iter().zip(&recording.reactions) {
        let (kind, sent) = match &step.write {
            Write::Feature(raw) => (Kind::Feature, raw),
            Write::Output(raw) | Write::Bulk(raw) => (Kind::Output, raw),
        };
        let public = |kind: Kind, raw: &Vec<u8>, public: &Vec<u8>| {
            raw.first().is_some_and(|&id| same(kind, id, raw, public))
        };
        let read = match (&step.read, &line.read) {
            (Some(raw), Some(read)) => public(kind, raw, read),
            (raw, read) => raw.is_none() && read.is_none(),
        };
        let followed = if no_status { &[][..] } else { &step.status };
        let followed = line.status.len() == followed.len()
            && followed
                .iter()
                .zip(&line.status)
                .all(|(raw, found)| raw.0 == found.0 && public(status_kind, &raw.1, &found.1));
        if !(line.is(step) && public(kind, sent, &line.write) && read && followed) {
            return Err(wrong(reactions::FILE));
        }
    }
    Ok(())
}
