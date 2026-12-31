//! What the region of the user says about numbers and times.

use std::ffi::{CStr, c_int};
use std::ptr;
use std::sync::OnceLock;

const DAY: u32 = 86_400;

fn said(category: c_int, items: &[libc::nl_item]) -> Vec<String> {
    // SAFETY: the name is a C string and a null base asks for a new locale.
    let locale = unsafe { libc::newlocale(category, c"".as_ptr(), ptr::null_mut()) };
    if locale.is_null() {
        return vec![String::new(); items.len()];
    }
    let text = |item: &libc::nl_item| {
        // SAFETY: the locale is alive, and the C string it gives is copied before the locale is freed.
        unsafe { CStr::from_ptr(libc::nl_langinfo_l(*item, locale)) }
            .to_string_lossy()
            .into_owned()
    };
    let texts = items.iter().map(text).collect();
    // SAFETY: nothing uses the locale after this.
    unsafe { libc::freelocale(locale) };
    texts
}

/// Whether people here write 12,5 instead of 12.5.
pub fn decimal_comma() -> bool {
    said(libc::LC_NUMERIC_MASK, &[libc::RADIXCHAR]) == [","]
}

/// What the two halves of the day are called, where a clock has twelve hours.
pub fn day_halves() -> Option<[String; 2]> {
    let texts = said(
        libc::LC_TIME_MASK,
        &[libc::T_FMT, libc::AM_STR, libc::PM_STR],
    );
    let [format, am, pm] = texts.try_into().ok()?;
    let twelve = ["%r", "%I", "%l", "%p", "%P"];
    let named = !am.is_empty() && !pm.is_empty();
    (named && twelve.iter().any(|part| format.contains(part))).then_some([am, pm])
}

/// The words and signs people here use in a date.
#[derive(Debug, Clone, PartialEq)]
pub struct DateWords {
    pub weekdays: [String; 7],
    pub short_weekdays: [String; 7],
    pub months: [String; 12],
    pub short_months: [String; 12],
    pub halves: [String; 2],
    pub day_sign: String,
    pub time_sign: String,
    pub short_day: String,
    pub twelve_hours: bool,
}

impl DateWords {
    pub fn english() -> Self {
        let owned = |name: &str| name.to_string();
        let weekdays = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        Self {
            weekdays: weekdays.map(owned),
            short_weekdays: weekdays.map(|name| owned(&name[..3])),
            months: months.map(owned),
            short_months: months.map(|name| owned(&name[..3])),
            halves: ["AM", "PM"].map(owned),
            day_sign: owned("/"),
            time_sign: owned(":"),
            short_day: owned("MM/dd/yyyy"),
            twelve_hours: true,
        }
    }

    fn read() -> Self {
        let items: Vec<libc::nl_item> = (0..7)
            .map(|day| libc::DAY_1 + day)
            .chain((0..7).map(|day| libc::ABDAY_1 + day))
            .chain((0..12).map(|month| libc::MON_1 + month))
            .chain((0..12).map(|month| libc::ABMON_1 + month))
            .chain([libc::AM_STR, libc::PM_STR, libc::D_FMT, libc::T_FMT])
            .collect();
        let mut texts = said(libc::LC_TIME_MASK, &items).into_iter();
        let mut words = Self::english();
        let names = words
            .weekdays
            .iter_mut()
            .chain(&mut words.short_weekdays)
            .chain(&mut words.months)
            .chain(&mut words.short_months)
            .chain(&mut words.halves);
        for (name, text) in names.zip(texts.by_ref()) {
            if !text.is_empty() {
                *name = text;
            }
        }
        let day = texts.next().unwrap_or_default();
        let time = texts.next().unwrap_or_default();
        words.day_sign = sign_in(&day).unwrap_or(words.day_sign);
        words.time_sign = sign_in(&time).unwrap_or(words.time_sign);
        words.short_day = day_order(&day).unwrap_or(words.short_day);
        words.twelve_hours = day_halves().is_some();
        words
    }

    pub fn of_the_region() -> &'static Self {
        static WORDS: OnceLock<DateWords> = OnceLock::new();
        WORDS.get_or_init(Self::read)
    }
}

fn fields(format: &str) -> Vec<(char, bool, &str)> {
    let mut found = Vec::new();
    for part in format.split('%').skip(1) {
        let bare = part.trim_start_matches(['-', '_', '0', '^', '#', 'E', 'O']);
        let mut letters = bare.chars();
        if let Some(letter) = letters.next() {
            found.push((letter, part.starts_with('-'), letters.as_str()));
        }
    }
    found
}

fn sign_in(format: &str) -> Option<String> {
    let found = fields(format);
    match found[..] {
        [('F', ..), ..] => Some("-".to_string()),
        [(_, _, sign), _, ..] if !sign.is_empty() && !sign.contains(char::is_alphanumeric) => {
            Some(sign.to_string())
        }
        _ => None,
    }
}

fn day_order(format: &str) -> Option<String> {
    let mut parts = Vec::new();
    for (letter, bare, _) in fields(format) {
        parts.push(match letter {
            'd' if !bare => "dd",
            'd' | 'e' => "d",
            'm' if !bare => "MM",
            'm' => "M",
            'b' | 'h' => "MMM",
            'B' => "MMMM",
            'y' | 'Y' => "yyyy",
            'F' => return Some("yyyy/MM/dd".to_string()),
            'D' => return Some("MM/dd/yyyy".to_string()),
            _ => continue,
        });
    }
    (parts.len() == 3).then(|| parts.join("/"))
}

/// How people here write a date in numbers, always with the whole year, for chrono.
pub fn date_format() -> String {
    let texts = said(libc::LC_TIME_MASK, &[libc::D_FMT, libc::D_T_FMT]);
    numbered(&texts[0])
        .filter(|_| texts[1] != "%a %b %e %H:%M:%S %Y")
        .unwrap_or_else(|| "%Y-%m-%d".to_string())
}

/// None for a format that has more than numbers, and for one without a day, month or year.
fn numbered(format: &str) -> Option<String> {
    // Where the month comes first, a date has no leading zeros.
    let plain = format.starts_with("%m/");
    let mut written = String::new();
    let mut parts = Vec::new();
    let mut letters = format.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            written.push(letter);
            continue;
        }
        let mut kind = letters.next()?;
        let short = kind == '-' || plain;
        if matches!(kind, '-' | 'E' | 'O') {
            kind = letters.next()?;
        }
        written.push_str(match (kind, short) {
            ('d', false) => "%d",
            ('d', true) | ('e', _) => "%-d",
            ('m', false) => "%m",
            ('m', true) => "%-m",
            ('y' | 'Y', _) => "%Y",
            _ => return None,
        });
        parts.push(kind.to_ascii_lowercase());
    }
    parts.sort_unstable();
    matches!(parts[..], ['d' | 'e', 'm', 'y']).then_some(written)
}

/// A time of day as people here write it. The end of the day is 24:00 everywhere.
pub fn clock_text(seconds: u32, halves: Option<&[String; 2]>) -> String {
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    halved(hour, &format!("{minute:02}:{second:02}"), halves)
}

/// The same without the seconds, for where room is short.
pub fn short_clock_text(seconds: u32, halves: Option<&[String; 2]>) -> String {
    let (hour, minute) = (seconds / 3600, seconds / 60 % 60);
    halved(hour, &format!("{minute:02}"), halves)
}

fn halved(hour: u32, rest: &str, halves: Option<&[String; 2]>) -> String {
    match halves {
        Some(names) if hour < 24 => {
            let twelve = (hour + 11) % 12 + 1;
            format!("{twelve}:{rest} {}", names[usize::from(hour >= 12)])
        }
        _ => format!("{hour:02}:{rest}"),
    }
}

/// Reads a time of day with 24 hours, or with 12 and the half of the day.
pub fn read_clock(text: &str, halves: Option<&[String; 2]>) -> Option<u32> {
    let text = text.trim().to_lowercase();
    let ends = |names: [&str; 2]| {
        let place = |name: &&str| text.strip_suffix(*name).map(str::trim_end);
        let [am, pm] = names;
        place(&am)
            .map(|rest| (rest, 0))
            .or_else(|| place(&pm).map(|rest| (rest, 12)))
    };
    let own = halves.map(|names| [names[0].to_lowercase(), names[1].to_lowercase()]);
    let half = own
        .as_ref()
        .and_then(|[am, pm]| ends([am, pm]))
        .or_else(|| ends(["am", "pm"]));
    let digits = half.map_or(text.as_str(), |(rest, _)| rest);
    let parts: Vec<u32> = digits
        .split(':')
        .map(|part| part.trim().parse().ok())
        .collect::<Option<_>>()?;
    let (hour, minute, second) = match parts[..] {
        [hour] if half.is_some() => (hour, 0, 0),
        [hour, minute] => (hour, minute, 0),
        [hour, minute, second] => (hour, minute, second),
        _ => return None,
    };
    let hour = match half {
        Some((_, later)) if (1..=12).contains(&hour) => hour % 12 + later,
        Some(_) => return None,
        None => hour,
    };
    if hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    Some(hour * 3600 + minute * 60 + second).filter(|seconds| *seconds <= DAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_gives_the_sign_and_the_order_of_a_date() {
        for (format, sign, order) in [
            ("%m/%d/%Y", Some("/"), Some("MM/dd/yyyy")),
            ("%d.%m.%Y", Some("."), Some("dd/MM/yyyy")),
            ("%d/%m/%y", Some("/"), Some("dd/MM/yyyy")),
            ("%-d. %-m. %Y", Some(". "), Some("d/M/yyyy")),
            ("%F", Some("-"), Some("yyyy/MM/dd")),
            ("%Y年%m月%d日", None, Some("yyyy/MM/dd")),
            ("", None, None),
        ] {
            assert_eq!(sign_in(format).as_deref(), sign, "{format}");
            assert_eq!(day_order(format).as_deref(), order, "{format}");
        }
        assert_eq!(sign_in("%H.%M.%S").as_deref(), Some("."));
        assert_eq!(sign_in("%T"), None);
    }
}
