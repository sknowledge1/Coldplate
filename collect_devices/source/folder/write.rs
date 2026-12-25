use std::collections::BTreeMap;
use std::ops::Range;

use coldplate_proto::checksum::report_checksum_is_valid;
use serde_json::{Value, json};

use super::{About, Packed, Publish, VERSION, feature_name, reactions};
use crate::ask::Answers;
use crate::families::{self, Counter};
use crate::mask::Mask;
use crate::record::{Kind, Recording};

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn bytes(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect()
}

pub(super) fn spans(old: &[u8], new: &[u8]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for (at, _) in old.iter().zip(new).enumerate().filter(|(_, (a, b))| a != b) {
        match found.last_mut() {
            Some(span) if span.end == at => span.end += 1,
            _ => found.push(at..at + 1),
        }
    }
    found
}

pub(super) fn runs(old: &[u8], new: &[u8]) -> Value {
    spans(old, new)
        .into_iter()
        .map(|span| json!([span.start, hex(&new[span])]))
        .collect()
}

pub(super) fn status_lines(lines: &[(u64, u8, Vec<u8>)], status: u8) -> String {
    let mut last: BTreeMap<u8, &[u8]> = BTreeMap::new();
    let mut text = String::new();
    for (at, id, report) in lines {
        let what = match last.insert(*id, report) {
            Some(old) if old.len() == report.len() => runs(old, report),
            _ => Value::String(hex(report)),
        };
        let line = if *id == status {
            json!([at, what])
        } else {
            json!([at, what, id])
        };
        text.push_str(&format!("{line}\n"));
    }
    text
}

pub(super) type Line = (u64, Option<u8>, Vec<u8>);

pub(super) fn status_report(last: Option<&Vec<u8>>, what: &Value) -> Option<Vec<u8>> {
    if let Value::String(whole) = what {
        return bytes(whole);
    }
    let mut report = last?.clone();
    for run in what.as_array()? {
        let at = usize::try_from(run[0].as_u64()?).ok()?;
        let new = bytes(run[1].as_str()?)?;
        report.get_mut(at..at + new.len())?.copy_from_slice(&new);
    }
    Some(report)
}

pub(super) fn read_status(text: &str) -> Option<Vec<Line>> {
    let mut last: BTreeMap<Option<u8>, Vec<u8>> = BTreeMap::new();
    text.lines()
        .map(|line| {
            let line: Value = serde_json::from_str(line).ok()?;
            let id = match line.get(2) {
                Some(id) => Some(u8::try_from(id.as_u64()?).ok()?),
                None => None,
            };
            let report = status_report(last.get(&id), &line[1])?;
            last.insert(id, report.clone());
            Some((line[0].as_u64()?, id, report))
        })
        .collect()
}

fn period(lines: &[(u64, u8, Vec<u8>)], status: u8) -> u64 {
    let times: Vec<u64> = lines
        .iter()
        .filter(|(_, id, _)| *id == status)
        .map(|(at, _, _)| *at)
        .collect();
    let mut gaps: Vec<u64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    gaps.sort_unstable();
    let middle = gaps.len() / 2;
    match gaps.len() {
        0 => 1000,
        n if n % 2 == 1 => gaps[middle],
        _ => (gaps[middle - 1] + gaps[middle]).div_ceil(2),
    }
    .max(1)
}

fn counts(counter: &Counter, little: bool, lines: &[(u64, u8, Vec<u8>)], status: u8) -> bool {
    let read = |report: &[u8]| {
        let field = report.get(counter.at..counter.at + counter.size)?;
        let add = |value: u64, byte: &u8| value << 8 | u64::from(*byte);
        Some(if little {
            field.iter().rev().fold(0, add)
        } else {
            field.iter().fold(0, add)
        })
    };
    let values: Option<Vec<(u64, u64)>> = lines
        .iter()
        .filter(|(_, id, _)| *id == status)
        .map(|(at, _, report)| Some((*at, read(report)?)))
        .collect();
    let Some(values) = values else {
        return false;
    };
    let (Some(first), Some(last)) = (values.first(), values.last()) else {
        return false;
    };
    if values.windows(2).any(|pair| pair[1].1 < pair[0].1) || last.1 == first.1 {
        return false;
    }
    let (time, counted) = (last.0 - first.0, (last.1 - first.1) * counter.step_ms);
    counted.abs_diff(time) <= time / 50 + 2 * counter.step_ms + 600
}

fn save_kind(recording: &Recording, kind: Kind, len: usize) -> Kind {
    let listed = |kind: Kind| {
        recording
            .reports
            .get(&recording.interface)
            .is_some_and(|all| {
                all.iter()
                    .any(|&(k, id, n)| (k, id, usize::from(n)) == (kind, 2, len))
            })
    };
    match (listed(Kind::Output), listed(Kind::Feature)) {
        (true, false) => Kind::Output,
        (false, true) => Kind::Feature,
        _ => kind,
    }
}

pub(super) fn device_json(
    recording: &Recording,
    about: &About,
    packed: &Packed,
    options: &Publish,
) -> String {
    let family = families::of(recording);
    let (status_kind, status) = family.status.unwrap_or((Kind::Input, 1));
    let present = |id: Option<u8>| id.filter(|&id| packed.files.contains_key(&feature_name(id)));
    let (settings, names) = (
        present(family.settings),
        present(family.names.map(|n| n.report)),
    );
    let settings = settings.or_else(|| present((!family.known()).then_some(3)));
    let save = family
        .save
        .map(|(kind, data)| (save_kind(recording, kind, data.len()), data));
    let kind_text = |kind: Kind| {
        if kind == Kind::Output {
            "output"
        } else {
            "feature"
        }
    };
    let sealed = settings.or(names).is_some_and(|id| {
        recording
            .files
            .get(&feature_name(id))
            .is_some_and(|report| report_checksum_is_valid(report))
    });
    let reports: BTreeMap<String, Vec<Value>> = recording
        .reports
        .iter()
        .map(|(number, all)| {
            let all = all
                .iter()
                .map(|&(kind, id, len)| json!([kind as u8, id, len]));
            (number.to_string(), all.collect())
        })
        .collect();
    let counters: Vec<Value> = family
        .counters
        .iter()
        .filter(|counter| counts(counter, family.little, &packed.lines, status))
        .map(|c| json!({"offset": c.at, "size": c.size, "step_ms": c.step_ms}))
        .collect();
    let packets: Vec<Value> = family
        .packets
        .iter()
        .map(|p| json!({"kind": p.kind, "id": p.id, "length": p.length}))
        .collect();
    let changed: Vec<Value> = packed
        .changed
        .iter()
        .map(|&(kind, id, at, len, why)| {
            json!({"report": [kind as u8, id], "offset": at, "length": len, "why": why.text()})
        })
        .collect();
    let missing: Vec<Value> = packed
        .missing
        .iter()
        .map(|m| json!({"what": m.what, "why": m.why}))
        .collect();
    let statuses = packed
        .lines
        .iter()
        .filter(|(_, id, _)| *id == status)
        .count();
    let rows = [
        ("format", json!(2)),
        ("name", json!(recording.product_name)),
        ("model", json!(about.model)),
        ("product", json!(recording.product)),
        ("firmware", json!(about.firmware)),
        ("unit", json!(about.unit)),
        ("interface", json!(recording.interface)),
        ("reports", json!(reports)),
        (
            "byteorder",
            json!(if family.little { "little" } else { "big" }),
        ),
        ("firmware_offset", json!(family.firmware)),
        ("serial_offset", json!(family.serial)),
        ("serial_size", json!(family.serial_size)),
        (
            "status",
            json!({
                "kind": if status_kind == Kind::Feature { "feature" } else { "input" },
                "id": status,
                "period_ms": period(&packed.lines, status),
            }),
        ),
        ("settings", json!(settings)),
        ("names", json!(names)),
        (
            "save",
            json!(save.map(|(kind, data)| json!({"kind": kind_text(kind), "data": hex(data)}))),
        ),
        (
            "save_kind",
            json!(kind_text(save.map_or(Kind::Output, |(kind, _)| kind))),
        ),
        ("checksum", json!(if sealed { "crc16_usb" } else { "none" })),
        ("counters", Value::Array(counters)),
        ("packets", Value::Array(packets)),
        ("changed", Value::Array(changed)),
        ("missing", Value::Array(missing)),
        ("software", json!(recording.software)),
        ("recorded", json!(options.recorded)),
        ("statuses", json!(statuses)),
        (
            "made_with",
            json!(format!("collector {VERSION} {}", std::env::consts::OS)),
        ),
    ];
    let mut text = String::from("{\n");
    for (n, (key, value)) in rows.iter().enumerate() {
        let value = match value {
            Value::Array(items) if items.iter().any(Value::is_object) => {
                let items: Vec<_> = items.iter().map(|item| format!("    {item}")).collect();
                format!("[\n{}\n  ]", items.join(",\n"))
            }
            value => value.to_string(),
        };
        let comma = if n + 1 < rows.len() { "," } else { "" };
        text.push_str(&format!("  \"{key}\": {value}{comma}\n"));
    }
    text.push_str("}\n");
    text
}

fn joined(mut words: Vec<String>) -> String {
    words.dedup();
    if words.is_empty() {
        "none".into()
    } else {
        words.join(", ")
    }
}

pub(super) fn readme(
    recording: &Recording,
    about: &About,
    packed: &Packed,
    options: &Publish,
) -> String {
    let statuses = packed.lines.len();
    let seconds = packed.lines.last().map_or(0, |(at, _, _)| at / 1000);
    let mut why: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, _, _, len, reason) in &packed.changed {
        *why.entry(reason.text()).or_default() += len;
    }
    let changed = joined(
        why.iter()
            .map(|(why, len)| format!("{why} ({len} bytes)"))
            .collect(),
    );
    let missing = joined(
        packed
            .missing
            .iter()
            .map(|m| format!("{} ({})", m.what, m.why))
            .collect(),
    );
    let unexplained = if options.unexplained {
        "Bytes nobody can explain yet are published as read, because the owner agreed to that."
    } else {
        "Bytes nobody can explain yet are zero. `changed` in `device.json` lists each place."
    };
    let firmware = if about.firmware == 0 {
        String::from("firmware unknown")
    } else {
        format!("firmware {}", about.firmware)
    };
    let pages = if recording.pages.is_some() {
        format!(
            "| `pages.jsonl` | Pages of the Windows software {}. A line `{{\"page\": …}}` starts a page, \
             `of` is the entry chosen in its list. Then one line per thing: kind, text, x, y, width, height, state. \
             Some texts are replaced by `Text1`, `Text2` and so on |\n",
            recording.software
        )
    } else {
        String::new()
    };
    let reactions = if about.tests > 0 {
        format!(
            "| `{}` | Tests: {}, writes: {}. Each write with the answer, what a read gave back and the status reports that followed |\n",
            reactions::FILE,
            about.tests,
            packed.reactions.len(),
        )
    } else {
        String::new()
    };
    let writes = if about.tests > 0 {
        "The owner agreed to tests that write. How the device reacts to any other write is **open**."
    } else {
        "The collector only read. How the device reacts to writes is **open**."
    };
    format!(
        "# {name}, {firmware}

{seen} on {date}, read with Coldplate's device collector {VERSION} on {system}.
The serial number is replaced. Names read from the device are replaced by `Name1`, `Name2` and so on.
A name shown on a page of the Windows software can remain.
{unexplained}

| File | What it holds |
|---|---|
| `device.json` | Model, firmware, report sizes, and what was replaced or left out |
| `usb-descriptors.bin`, `hid-report-descriptor-*.bin`, `string*.bin`, `bos.bin`, `msos20.bin` | What the device told the USB host |
| `feature-*.bin` | Its settings, names and other reports, with the replacements listed below |
| `status.jsonl` | {statuses} reports in {seconds} seconds: the first whole, then the bytes that changed |
{reactions}{pages}
Replaced or blanked: {changed}.
Not in this folder: {missing}.

{writes}
",
        name = recording.product_name,
        seen = if options.example {
            "**Made up** by `--demo`, not a real device,"
        } else {
            "**Seen** on a real device"
        },
        date = options.recorded,
        system = match std::env::consts::OS {
            "linux" => "Linux",
            "windows" => "Windows",
            other => other,
        },
    )
}

pub(super) fn setup(
    included: &[(&Recording, About)],
    answers: &Answers,
    mask: &Mask,
    options: &Publish,
) -> Value {
    let position = |place: u8| included.iter().position(|(r, _)| r.place == place);
    let devices: Vec<Value> = included
        .iter()
        .map(|(recording, about)| {
            let mut device = serde_json::Map::new();
            device.insert("folder".into(), json!(about.folder));
            if let Some(answer) = answers.devices.get(&recording.place) {
                if !answer.outputs.is_empty() {
                    let outputs: Vec<_> = answer.outputs.iter().map(|o| o.key()).collect();
                    device.insert("outputs".into(), json!(outputs));
                }
                let said: serde_json::Map<String, Value> = answer
                    .said()
                    .into_iter()
                    .map(|(key, text)| (key.to_owned(), json!(mask.words(&text))))
                    .collect();
                if !said.is_empty() {
                    device.insert("said".into(), Value::Object(said));
                }
            }
            Value::Object(device)
        })
        .collect();
    let mut found = json!({
        "format": 1,
        "recorded": options.recorded,
        "collector": VERSION,
        "system": std::env::consts::OS,
        "devices": devices,
    });
    let aquabus: Vec<Value> = answers
        .aquabus
        .iter()
        .filter_map(|(&(from, to), said)| {
            Some(json!({"from": position(from)?, "to": position(to)?, "said": said.key()}))
        })
        .collect();
    if !aquabus.is_empty() {
        found["aquabus"] = Value::Array(aquabus);
    }
    found
}
