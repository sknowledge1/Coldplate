use std::collections::{BTreeMap, BTreeSet};

use coldplate_i18n::tr_later;
use coldplate_proto::checksum::{report_checksum_is_valid, seal_report};
use serde_json::{Value, json};

use super::write::{bytes, hex, runs, spans, status_report};
use super::{Files, VERSION, feature_name};
use crate::families;
use crate::mask::{Mask, Place, What, Why};
use crate::record::{Answer, Kind, Recording, Step, TEST_NAMES, Write};

pub(super) const FILE: &str = "reactions.jsonl";
pub(super) const LEFT_OUT: &str = tr_later("the tests");

pub(super) struct Hidden {
    pub places: Vec<Place>,
    pub changed: Vec<(usize, usize, Why)>,
}

type Changed = Vec<(Kind, u8, usize, usize, Why)>;

pub(super) fn put(report: &mut [u8], at: usize, new: &[u8]) {
    let sealed = report_checksum_is_valid(report);
    if let Some(place) = report.get_mut(at..at + new.len()) {
        place.copy_from_slice(new);
    }
    if sealed {
        seal_report(report);
    }
}

pub(super) fn public(
    recording: &Recording,
    mask: &Mask,
    hidden: &BTreeMap<u8, Hidden>,
    own: &Files,
    status: Vec<Vec<u8>>,
) -> Option<(Vec<Step>, Changed)> {
    let family = families::of(recording);
    let mut changed = Changed::new();
    let mut status = status.into_iter();
    let mut hide = |raw: &Vec<u8>| {
        let id = *raw.first()?;
        let name = feature_name(id);
        let hidden = hidden.get(&id)?;
        let (base, own) = (recording.files.get(&name)?, own.get(&name)?);
        if raw.len() != base.len() || raw.len() != own.len() {
            return None;
        }
        let (what, one) = (What::Test, std::slice::from_ref(raw));
        let masked = mask
            .reports(
                recording.place,
                what,
                family.little,
                &hidden.places,
                &[],
                one,
            )
            .ok()?;
        let mut report = masked.reports.into_iter().next()?;
        for place in hidden.places.iter().filter(|p| p.why == Why::Name) {
            let slot = place.at..place.at + place.len;
            let new = &raw[slot.clone()];
            if report[slot.clone()] == *new {
                continue;
            }
            if *new == base[slot.clone()] {
                put(&mut report, slot.start, &own[slot]);
            } else if TEST_NAMES.iter().any(|name| is_name(new, name)) {
                put(&mut report, slot.start, new);
            }
        }
        for &(at, len, _) in hidden.changed.iter().filter(|c| c.2 != Why::Name) {
            put(&mut report, at, &own[at..at + len]);
        }
        let more = masked.changed.into_iter();
        changed.extend(
            more.filter(|&(at, len, _)| report[at..at + len] != raw[at..at + len])
                .map(|(at, len, why)| (Kind::Feature, id, at, len, why)),
        );
        Some(report)
    };
    let mut steps = Vec::new();
    for step in &recording.reactions {
        let write = match &step.write {
            Write::Feature(raw) if family.save.is_none_or(|(_, save)| save != raw) => {
                Write::Feature(hide(raw)?)
            }
            whole => whole.clone(),
        };
        let read = match &step.read {
            Some(raw) => Some(hide(raw)?),
            None => None,
        };
        let times = step.status.iter().map(|(ms, _)| *ms);
        steps.push(Step {
            write,
            read,
            status: times.zip(status.by_ref()).collect(),
            ..*step
        });
    }
    Some((steps, changed))
}

fn is_name(slot: &[u8], text: &[u8]) -> bool {
    slot.starts_with(text) && slot[text.len()..].iter().all(|&b| b == 0)
}

fn answer(answer: Answer) -> &'static str {
    match answer {
        Answer::Ok => "ok",
        Answer::Refused => "refused",
        Answer::None => "none",
    }
}

fn kind(write: &Write) -> (&'static str, &[u8]) {
    match write {
        Write::Feature(data) => ("feature", data),
        Write::Output(data) => ("output", data),
        Write::Bulk(data) => ("bulk", data),
    }
}

fn differences(old: &[u8], new: &[u8]) -> Value {
    let end = old.len() - if report_checksum_is_valid(old) { 2 } else { 0 };
    spans(old, new)
        .into_iter()
        .map(|span| span.start..span.end.min(end))
        .filter(|span| !span.is_empty())
        .map(|span| json!([span.start, hex(&old[span.clone()]), hex(&new[span])]))
        .collect()
}

pub(super) fn lines(steps: &[Step], own: &Files, recorded: &str) -> String {
    let mut text =
        format!("{{\"reactions\":1,\"collector\":\"{VERSION}\",\"recorded\":\"{recorded}\"}}\n");
    let mut numbers: BTreeMap<&str, u64> = BTreeMap::new();
    let mut last: Option<&Vec<u8>> = None;
    for step in steps {
        let number = numbers.entry(step.test).or_default();
        *number += 1;
        let (kind, data) = kind(&step.write);
        let id = data.first().copied().unwrap_or(0);
        let base = own.get(&feature_name(id)).filter(|_| kind == "feature");
        let write = match base {
            Some(base) => json!({"kind": kind, "id": id, "runs": differences(base, data)}),
            None => json!({"kind": kind, "id": id, "data": hex(data)}),
        };
        let read = match &step.read {
            None => json!("none"),
            Some(read) if read == data => json!("same"),
            Some(read) => differences(data, read),
        };
        let mut status = Vec::new();
        for (ms, report) in &step.status {
            let what = match last.replace(report) {
                Some(old) if old.len() == report.len() => runs(old, report),
                _ => json!(hex(report)),
            };
            status.push(json!([ms, what]));
        }
        text.push_str(&format!(
            "{{\"test\":\"{}\",\"step\":{number},\"at\":{},\"write\":{write},\"answer\":\"{}\",\
             \"took\":{},\"read\":{read},\"status\":{}}}\n",
            step.test,
            step.at,
            answer(step.answer),
            step.took,
            Value::Array(status),
        ));
    }
    text
}

fn patched(old: &[u8], runs: &Value) -> Option<Vec<u8>> {
    let mut report = old.to_vec();
    for run in runs.as_array()? {
        let at = usize::try_from(run[0].as_u64()?).ok()?;
        let (was, new) = (bytes(run[1].as_str()?)?, bytes(run[2].as_str()?)?);
        let place = report.get_mut(at..at + new.len())?;
        if *place != was[..] {
            return None;
        }
        place.copy_from_slice(&new);
    }
    if report_checksum_is_valid(old) {
        seal_report(&mut report);
    }
    Some(report)
}

pub(super) struct Line {
    about: Value,
    pub write: Vec<u8>,
    pub read: Option<Vec<u8>>,
    pub status: Vec<(u64, Vec<u8>)>,
}

impl Line {
    pub fn reports(&self) -> impl Iterator<Item = &Vec<u8>> {
        let status = self.status.iter().map(|(_, report)| report);
        [&self.write].into_iter().chain(&self.read).chain(status)
    }

    pub fn is(&self, step: &Step) -> bool {
        let said = &self.about;
        said["test"] == step.test
            && said["at"] == step.at
            && said["write"]["kind"] == kind(&step.write).0
            && said["answer"] == answer(step.answer)
            && said["took"] == step.took
    }
}

pub(super) fn read(text: &str, own: &Files) -> Option<Vec<Line>> {
    let mut last = None;
    let mut line = |line: &str| {
        let about: Value = serde_json::from_str(line).ok()?;
        let sent = &about["write"];
        let write = match sent["data"].as_str() {
            Some(data) => bytes(data)?,
            None => {
                let id = u8::try_from(sent["id"].as_u64()?).ok()?;
                patched(own.get(&feature_name(id))?, &sent["runs"])?
            }
        };
        let read = match about["read"].as_str() {
            Some("same") => Some(write.clone()),
            Some(_) => None,
            None => Some(patched(&write, &about["read"])?),
        };
        let mut status = Vec::new();
        for pair in about["status"].as_array()? {
            let report = status_report(last.as_ref(), &pair[1])?;
            last = Some(report.clone());
            status.push((pair[0].as_u64()?, report));
        }
        Some(Line {
            about,
            write,
            read,
            status,
        })
    };
    text.lines().skip(1).map(&mut line).collect()
}

pub(super) fn tests<'a>(names: impl Iterator<Item = &'a str>) -> usize {
    names
        .filter(|name| *name != "restore")
        .collect::<BTreeSet<_>>()
        .len()
}

pub(super) fn tests_in(text: &str) -> usize {
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    tests(lines.iter().filter_map(|line| line["test"].as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(row: &Value) -> Step {
        let data = |value: &Value| value.as_str().and_then(bytes);
        let number = |key: &str| row[key].as_u64().unwrap();
        let sent = data(&row["data"]).unwrap();
        Step {
            test: String::leak(row["test"].as_str().unwrap().to_owned()),
            at: number("at"),
            write: match row["kind"].as_str().unwrap() {
                "feature" => Write::Feature(sent),
                "output" => Write::Output(sent),
                _ => Write::Bulk(sent),
            },
            answer: match row["answer"].as_str().unwrap() {
                "ok" => Answer::Ok,
                "refused" => Answer::Refused,
                _ => Answer::None,
            },
            took: number("took"),
            read: data(&row["read"]),
            status: row["status"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| (pair[0].as_u64().unwrap(), data(&pair[1]).unwrap()))
                .collect(),
        }
    }

    fn parsed(text: &str) -> Vec<Value> {
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn the_file_is_the_one_the_player_reads() {
        let rows: Value =
            serde_json::from_str(include_str!("../testdata/reactions/steps.json")).unwrap();
        let steps: Vec<Step> = rows.as_array().unwrap().iter().map(step).collect();
        let settings = include_bytes!("../testdata/reactions/feature-03.bin");
        let names = include_bytes!("../testdata/reactions/feature-08.bin");
        let own = Files::from([
            (feature_name(3), settings.to_vec()),
            (feature_name(8), names.to_vec()),
        ]);
        let text = lines(&steps, &own, "2026-12-23");
        let mut wanted = parsed(include_str!("../testdata/reactions/reactions.jsonl"));
        wanted[0]["collector"] = json!(VERSION);
        assert_eq!(parsed(&text), wanted);
        let found = read(&text, &own).unwrap();
        assert_eq!(found.len(), steps.len());
        for (line, step) in found.iter().zip(&steps) {
            assert!(line.is(step));
            assert_eq!(line.write, kind(&step.write).1);
            assert_eq!((&line.read, &line.status), (&step.read, &step.status));
        }
    }
}
