//! What the region of the user says about numbers and times.

use std::ffi::{CStr, c_int};
use std::ptr;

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
