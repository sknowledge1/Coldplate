use std::ops::Range;

use coldplate_proto::checksum::{report_checksum_is_valid, seal_report};

const NEW: u16 = 10_000;
const NEW_ONE_WORD: u16 = 9_999;
pub(crate) const HALF: &str = "half of a serial number";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Serial {
    first: u16,
    second: Option<u16>,
}

impl Serial {
    pub fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| {
            (part.len() <= 5 && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        };
        let text = text.trim();
        let (first, second) = match text.split_once('-') {
            Some((first, second)) => (number(first)?, Some(number(second)?)),
            None => (number(text)?, None),
        };
        (first != 0 || second.is_some_and(|s| s != 0)).then_some(Self {
            first,
            second: second.filter(|&s| s != 0),
        })
    }

    pub fn words(first: u16, second: Option<u16>) -> Option<Self> {
        (first != 0 || second.is_some_and(|s| s != 0)).then_some(Self { first, second })
    }

    fn public(self, place: u8) -> Self {
        match self.second {
            Some(_) => Self {
                first: NEW,
                second: Some(u16::from(place)),
            },
            None => Self {
                first: NEW_ONE_WORD + u16::from(place),
                second: None,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Serial,
    Key,
    Name,
    Picture,
    Unexplained,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Self::Serial => "serial",
            Self::Key => "key",
            Self::Name => "name",
            Self::Picture => "picture",
            Self::Unexplained => "unexplained",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub why: Why,
    pub at: usize,
    pub len: usize,
    pub slot: usize,
}

impl Place {
    pub fn new(why: Why, at: usize, len: usize) -> Self {
        Self {
            why,
            at,
            len,
            slot: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Status,
    Feature,
    Test,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Masked {
    pub reports: Vec<Vec<u8>>,
    pub changed: Vec<(usize, usize, Why)>,
}

type Pair = (Vec<u8>, Vec<u8>);

pub(crate) struct Mask {
    serials: Vec<(u8, Serial)>,
    whole: Vec<Pair>,
    text: Vec<Pair>,
    halves: Vec<[u8; 2]>,
}

fn searched(half: u16) -> bool {
    half != NEW && half.to_be_bytes().iter().all(|&b| b != 0)
}

fn utf16(text: &str, encode: fn(u16) -> [u8; 2]) -> Vec<u8> {
    text.encode_utf16().flat_map(encode).collect()
}

fn texts(serial: Serial, new: Serial) -> Vec<(String, String)> {
    let forms = |value: u16| {
        let full = format!("{value:05}");
        let short = value.to_string();
        if short.len() == full.len() {
            vec![full]
        } else {
            vec![full, short]
        }
    };
    let tail = |value: u16, len: usize| format!("{value:05}")[5 - len..].to_owned();
    let mut found = Vec::new();
    for first in forms(serial.first) {
        let new_first = tail(new.first, first.len());
        let Some((second, new_second)) = serial.second.zip(new.second) else {
            found.push((first, new_first));
            continue;
        };
        for second in forms(second) {
            let new_second = tail(new_second, second.len());
            for between in ["-", ""] {
                found.push((
                    format!("{first}{between}{second}"),
                    format!("{new_first}{between}{new_second}"),
                ));
            }
        }
    }
    found.retain(|(old, _)| old.bytes().filter(u8::is_ascii_digit).count() >= 5);
    found.sort_by_key(|(old, _)| std::cmp::Reverse(old.len()));
    found
}

fn numbers(old: (u16, u16), new: (u16, u16)) -> Vec<Pair> {
    let join = |a: [u8; 2], b: [u8; 2]| [a, b].concat();
    let ten = |(first, second): (u16, u16)| u64::from(first) * 100_000 + u64::from(second);
    let mut found = vec![
        (
            join(old.0.to_be_bytes(), old.1.to_be_bytes()),
            join(new.0.to_be_bytes(), new.1.to_be_bytes()),
        ),
        (
            join(old.1.to_be_bytes(), old.0.to_be_bytes()),
            join(new.1.to_be_bytes(), new.0.to_be_bytes()),
        ),
        (
            join(old.0.to_le_bytes(), old.1.to_le_bytes()),
            join(new.0.to_le_bytes(), new.1.to_le_bytes()),
        ),
        (
            join(old.1.to_le_bytes(), old.0.to_le_bytes()),
            join(new.1.to_le_bytes(), new.0.to_le_bytes()),
        ),
    ];
    if let (Ok(old), Ok(new)) = (u32::try_from(ten(old)), u32::try_from(ten(new))) {
        found.push((old.to_be_bytes().into(), new.to_be_bytes().into()));
        found.push((old.to_le_bytes().into(), new.to_le_bytes().into()));
    }
    let packed = |value: (u16, u16)| {
        let digits = format!("{:010}", ten(value)).into_bytes();
        digits
            .as_chunks()
            .0
            .iter()
            .map(|[high, low]| (high - b'0') << 4 | (low - b'0'))
            .collect()
    };
    found.push((packed(old), packed(new)));
    found
}

fn replace(data: &mut [u8], pairs: &[Pair], skip: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let hit = pairs.iter().find(|(old, _)| {
            data[at..].starts_with(old)
                && !skip
                    .iter()
                    .any(|taken| taken.start < at + old.len() && at < taken.end)
        });
        if let Some((old, new)) = hit {
            data[at..at + old.len()].copy_from_slice(new);
            found.push(at..at + old.len());
            at += old.len();
        } else {
            at += 1;
        }
    }
    found
}

impl Mask {
    pub fn new(serials: impl IntoIterator<Item = (u8, Serial)>) -> Self {
        let serials: Vec<_> = serials.into_iter().collect();
        let (mut whole, mut text, mut halves) = (Vec::new(), Vec::new(), Vec::new());
        for &(place, serial) in &serials {
            let new = serial.public(place);
            if let (Some(second), Some(new_second)) = (serial.second, new.second) {
                whole.extend(numbers((serial.first, second), (new.first, new_second)));
            }
            for (old, new) in texts(serial, new) {
                text.push((utf16(&old, u16::to_le_bytes), utf16(&new, u16::to_le_bytes)));
                text.push((utf16(&old, u16::to_be_bytes), utf16(&new, u16::to_be_bytes)));
                text.push((old.into_bytes(), new.into_bytes()));
            }
            for half in [Some(serial.first), serial.second].into_iter().flatten() {
                if searched(half) {
                    halves.push(half.to_be_bytes());
                    halves.push(half.to_le_bytes());
                }
            }
        }
        for pairs in [&mut whole, &mut text] {
            pairs.retain(|(old, new)| old != new);
            pairs.sort_by_key(|(old, _)| std::cmp::Reverse(old.len()));
        }
        halves.sort_unstable();
        halves.dedup();
        Self {
            serials,
            whole,
            text,
            halves,
        }
    }

    fn own(&self, place: u8) -> Option<Serial> {
        self.serials
            .iter()
            .find(|(p, _)| *p == place)
            .map(|(_, serial)| *serial)
    }

    pub fn file(&self, data: &[u8]) -> Vec<u8> {
        let mut data = data.to_vec();
        replace(&mut data, &self.text, &[]);
        replace(&mut data, &self.whole, &[]);
        data
    }

    pub fn left_in(&self, data: &[u8]) -> Option<String> {
        let end = data.len() - if report_checksum_is_valid(data) { 2 } else { 0 };
        self.text
            .iter()
            .chain(&self.whole)
            .find(|(old, _)| data[..end].windows(old.len()).any(|part| part == old))
            .map(|(old, _)| String::from_utf8_lossy(old).into_owned())
    }

    pub fn words(&self, text: &str) -> String {
        let mut data = text.as_bytes().to_vec();
        replace(&mut data, &self.text, &[]);
        String::from_utf8_lossy(&data).into_owned()
    }

    pub fn usb_serial(&self, place: u8, descriptor: &[u8]) -> Vec<u8> {
        let (units, _) = descriptor.get(2..).unwrap_or_default().as_chunks();
        let long = units.contains(&[b'-', 0]);
        let new = match self.own(place).map(|serial| serial.public(place)) {
            Some(Serial {
                first,
                second: Some(second),
            }) => format!("{first:05}-{second:05}"),
            Some(Serial { first, .. }) if long => format!("{first:05}-00000"),
            Some(Serial { first, .. }) => format!("{first:05}"),
            None => "0".repeat(units.len()),
        };
        let text = utf16(&new, u16::to_le_bytes);
        let mut found = vec![text.len() as u8 + 2, 3];
        found.extend(text);
        found
    }

    pub fn reports(
        &self,
        place: u8,
        what: What,
        little: bool,
        places: &[Place],
        unknown: &[Range<usize>],
        reports: &[Vec<u8>],
    ) -> Result<Masked, &'static str> {
        let mut found = Masked::default();
        let mut taken = Vec::new();
        for raw in reports {
            let sealed = what != What::Status && report_checksum_is_valid(raw);
            let end = raw.len() - if sealed { 2 } else { 0 };
            let mut report = raw.clone();
            let mut done: Vec<Range<usize>> = Vec::new();
            for known in places {
                let range = known.at.min(end)..(known.at + known.len).min(end);
                if range.is_empty() {
                    continue;
                }
                let slot = &mut report[range.clone()];
                match known.why {
                    Why::Serial => {
                        let Some(new) = self.own(place).map(|serial| serial.public(place)) else {
                            slot.fill(0);
                            done.push(range);
                            continue;
                        };
                        let words = [new.first, new.second.unwrap_or(0)];
                        for (word, value) in slot.as_chunks_mut().0.iter_mut().zip(words) {
                            *word = if little {
                                value.to_le_bytes()
                            } else {
                                value.to_be_bytes()
                            };
                        }
                    }
                    Why::Name if slot[0] != 0 => {
                        let name = format!("Name{}", known.slot);
                        slot.fill(0);
                        slot[..name.len()].copy_from_slice(name.as_bytes());
                    }
                    _ => slot.fill(0),
                }
                if report[range.clone()] != raw[range.clone()] {
                    if !found
                        .changed
                        .iter()
                        .any(|(at, _, why)| (*at, *why) == (known.at, known.why))
                    {
                        found.changed.push((known.at, range.len(), known.why));
                    }
                    done.push(range);
                }
            }
            for pairs in [&self.text, &self.whole] {
                for range in replace(&mut report[1..end], pairs, &[]) {
                    let range = range.start + 1..range.end + 1;
                    let inside = done
                        .iter()
                        .any(|d| d.start <= range.start && range.end <= d.end);
                    let entry = (range.start, range.len(), Why::Serial);
                    if !inside && !found.changed.contains(&entry) {
                        found.changed.push(entry);
                    }
                    done.push(range);
                }
            }
            if report != *raw && sealed {
                seal_report(&mut report);
            }
            taken.push((done, end));
            found.reports.push(report);
        }
        if self.half_stays(what, unknown, &found.reports, &taken) {
            return Err(HALF);
        }
        found.changed.sort_by_key(|&(at, _, _)| at);
        Ok(found)
    }

    fn half_stays(
        &self,
        what: What,
        unknown: &[Range<usize>],
        reports: &[Vec<u8>],
        taken: &[(Vec<Range<usize>>, usize)],
    ) -> bool {
        let free = |n: usize, at: usize| {
            let (done, end) = &taken[n];
            at + 2 <= *end
                && unknown.iter().any(|u| u.start <= at && at + 2 <= u.end)
                && !done.iter().any(|d| d.start < at + 2 && at < d.end)
        };
        let has = |n: usize, at: usize, half: &[u8; 2]| {
            reports[n].get(at..at + 2) == Some(&half[..]) && free(n, at)
        };
        let shortest = reports.iter().map(Vec::len).min().unwrap_or(0);
        let longest = reports.iter().map(Vec::len).max().unwrap_or(0);
        self.halves.iter().any(|half| match what {
            What::Feature => (0..reports.len()).any(|n| (1..longest).any(|at| has(n, at, half))),
            What::Status => (1..shortest).any(|at| (0..reports.len()).all(|n| has(n, at, half))),
            What::Test => false,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    pub user: String,
    pub computer: String,
    pub home: String,
}

impl Words {
    pub fn of_this_computer() -> Self {
        let any = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| std::env::var(name).ok())
                .unwrap_or_default()
        };
        let computer = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .unwrap_or_else(|_| any(&["COMPUTERNAME"]));
        Self {
            user: any(&["USER", "LOGNAME", "USERNAME"]),
            computer: computer.trim().split('.').next().unwrap_or("").to_owned(),
            home: any(&["HOME", "USERPROFILE"]),
        }
    }

    pub fn stops(&self, data: &[u8]) -> Option<String> {
        self.found(data, &[&self.home, &self.user, &self.computer])
    }

    pub fn stops_factory_text(&self, data: &[u8]) -> Option<String> {
        self.found(data, &[&self.home])
    }

    fn found(&self, data: &[u8], words: &[&String]) -> Option<String> {
        let narrow: String = data.iter().map(|&b| char::from(b)).collect();
        let utf8 = String::from_utf8_lossy(data).into_owned();
        let wide = |from: usize, decode: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = data
                .get(from..)
                .unwrap_or_default()
                .as_chunks()
                .0
                .iter()
                .map(|&pair| decode(pair))
                .collect();
            String::from_utf16_lossy(&units)
        };
        let views = [
            narrow,
            utf8,
            wide(0, u16::from_le_bytes),
            wide(1, u16::from_le_bytes),
            wide(0, u16::from_be_bytes),
            wide(1, u16::from_be_bytes),
        ];
        views.iter().find_map(|view| {
            words
                .iter()
                .filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() > 2)
                .find_map(|word| word_in(view, word))
                .or_else(|| mail_in(view))
        })
    }
}

fn joins(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn word_in(text: &str, word: &str) -> Option<String> {
    let folded: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
    let text: Vec<char> = text.chars().collect();
    let same = |at: usize| {
        text[at..at + folded.len()]
            .iter()
            .zip(&folded)
            .all(|(a, b)| a == b || a.to_lowercase().eq([*b]))
    };
    (0..(text.len() + 1).saturating_sub(folded.len()))
        .find(|&at| {
            same(at)
                && !joins(at.checked_sub(1).map(|n| text[n]))
                && !joins(text.get(at + folded.len()).copied())
        })
        .map(|at| text[at..at + folded.len()].iter().collect())
}

fn mail_in(text: &str) -> Option<String> {
    let text: Vec<char> = text.chars().collect();
    let local = |c: &char| c.is_ascii_alphanumeric() || "._+-".contains(*c);
    let host = |c: &char| c.is_ascii_alphanumeric() || *c == '-' || *c == '.';
    (0..text.len()).filter(|&n| text[n] == '@').find_map(|at| {
        let start = at - text[..at].iter().rev().take_while(|c| local(c)).count();
        let mut end = at + 1 + text[at + 1..].iter().take_while(|c| host(c)).count();
        while end > at + 1 && !text[end - 1].is_ascii_alphanumeric() {
            end -= 1;
        }
        let domain: String = text[at + 1..end].iter().collect();
        let (name, top) = domain.rsplit_once('.')?;
        let sound = start < at
            && !name.is_empty()
            && top.len() >= 2
            && top.bytes().all(|b| b.is_ascii_alphabetic());
        sound.then(|| text[start..end].iter().collect())
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    fn all(value: &Value) -> Vec<Vec<u8>> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|hex| bytes(hex.as_str().unwrap()))
            .collect()
    }

    fn number(value: &Value, key: &str) -> usize {
        value[key].as_u64().unwrap() as usize
    }

    fn vectors() -> Value {
        serde_json::from_str(include_str!("testdata/mask.json")).unwrap()
    }

    #[test]
    fn the_shared_cases_hold() {
        for case in vectors()["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let serials = case["serials"].as_array().unwrap().iter().zip(1..);
            let mask = Mask::new(
                serials
                    .map(|(text, place)| (place, Serial::parse(text.as_str().unwrap()).unwrap())),
            );
            let place = number(case, "unit") as u8;
            let input = all(&case["input"]);
            let what = match case["what"].as_str().unwrap() {
                "usb-serial" => {
                    assert_eq!(
                        mask.usb_serial(place, &input[0]),
                        all(&case["expected"])[0],
                        "{name}"
                    );
                    continue;
                }
                "file" => {
                    assert_eq!(mask.file(&input[0]), all(&case["expected"])[0], "{name}");
                    continue;
                }
                "status" => What::Status,
                _ => What::Feature,
            };
            let mut little = false;
            let mut places = Vec::new();
            for known in case["places"].as_array().unwrap() {
                let why = match known["why"].as_str().unwrap() {
                    "serial" => Why::Serial,
                    "key" => Why::Key,
                    "name" => Why::Name,
                    "picture" => Why::Picture,
                    _ => Why::Unexplained,
                };
                little |= known["byteorder"] == "little";
                let (at, len) = (number(known, "offset"), number(known, "length"));
                for n in 0..known["count"].as_u64().unwrap_or(1) as usize {
                    places.push(Place {
                        slot: n + 1,
                        ..Place::new(why, at + n * len, len)
                    });
                }
            }
            let whole = 0..usize::MAX;
            let unknown = std::slice::from_ref(&whole);
            let found = mask.reports(place, what, little, &places, unknown, &input);
            if let Some(why) = case["kept_back"].as_str() {
                assert_eq!(found, Err(why), "{name}");
                continue;
            }
            let found = found.unwrap_or_else(|why| panic!("{name}: {why}"));
            assert_eq!(found.reports, all(&case["expected"]), "{name}");
            let changed: Vec<_> = case["changed"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| {
                    let at = |n: usize| entry[n].as_u64().unwrap() as usize;
                    (at(0), at(1), entry[2].as_str().unwrap())
                })
                .collect();
            let ours: Vec<_> = found
                .changed
                .iter()
                .map(|&(at, len, why)| (at, len, why.text()))
                .collect();
            assert_eq!(ours, changed, "{name}");
        }
    }

    #[test]
    fn a_private_word_stops_the_packing() {
        for case in vectors()["stops"].as_array().unwrap() {
            let word = |key: &str| case["words"][key].as_str().unwrap().to_owned();
            let words = Words {
                user: word("user"),
                computer: word("computer"),
                home: word("home"),
            };
            assert_eq!(
                words
                    .stops(&bytes(case["input"].as_str().unwrap()))
                    .as_deref(),
                case["stops"].as_str(),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn the_makers_own_text_may_hold_a_short_user_name() {
        let words = Words {
            user: "aqua".into(),
            computer: "octo".into(),
            home: "/home/aqua".into(),
        };
        assert_eq!(words.stops_factory_text(b"Aqua Computer OCTO"), None);
        assert_eq!(words.stops(b"Aqua Computer").as_deref(), Some("Aqua"));
    }
}
