use chrono::{DateTime, Datelike as _, Offset as _, TimeZone, Timelike as _};

use crate::region::DateWords;

const LONGEST: usize = 256;

#[derive(Debug, PartialEq)]
enum Piece {
    Field(char, usize),
    Words(String),
}

fn standard(letter: char, words: &DateWords) -> Option<(String, bool)> {
    let short_day = words.short_day.as_str();
    let (short_time, long_time) = if words.twelve_hours {
        ("h:mm tt", "h:mm:ss tt")
    } else {
        ("HH:mm", "HH:mm:ss")
    };
    let month_first = short_day.starts_with('M');
    let ordinal = if words.day_sign == "." { "\\." } else { "" };
    let long_day = if month_first {
        "dddd, MMMM d, yyyy".to_string()
    } else if words.months[0].ends_with('月') {
        "yyyy年M月d日 dddd".to_string()
    } else if words.months[0].ends_with('월') {
        "yyyy년 M월 d일 dddd".to_string()
    } else {
        format!("dddd, d{ordinal} MMMM yyyy")
    };
    let pattern = match letter {
        'd' => short_day.to_string(),
        'D' => long_day,
        't' => short_time.to_string(),
        'T' => long_time.to_string(),
        'f' => format!("{long_day} {short_time}"),
        'F' | 'U' => format!("{long_day} {long_time}"),
        'g' => format!("{short_day} {short_time}"),
        'G' => format!("{short_day} {long_time}"),
        'm' | 'M' if month_first => "MMMM d".to_string(),
        'm' | 'M' => format!("d{ordinal} MMMM"),
        'y' | 'Y' => "MMMM yyyy".to_string(),
        's' => "yyyy'-'MM'-'dd'T'HH':'mm':'ss".to_string(),
        'u' => "yyyy'-'MM'-'dd HH':'mm':'ss'Z'".to_string(),
        'o' | 'O' => "yyyy'-'MM'-'dd'T'HH':'mm':'ss'.'fffffffK".to_string(),
        'r' | 'R' => "ddd, dd MMM yyyy HH':'mm':'ss 'GMT'".to_string(),
        _ => return None,
    };
    Some((pattern, matches!(letter, 'r' | 'R')))
}

fn pieces(pattern: &str) -> Vec<Piece> {
    let mut found: Vec<Piece> = Vec::new();
    let say = |found: &mut Vec<Piece>, letter: char| match found.last_mut() {
        Some(Piece::Words(words)) => words.push(letter),
        _ => found.push(Piece::Words(letter.to_string())),
    };
    let mut letters = pattern.chars().take(LONGEST).peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\'' | '"' => {
                for quoted in letters.by_ref().take_while(|quoted| *quoted != letter) {
                    say(&mut found, quoted);
                }
            }
            '\\' => {
                if let Some(plain) = letters.next() {
                    say(&mut found, plain);
                }
            }
            '%' => {}
            ':' | '/' => found.push(Piece::Field(letter, 1)),
            'd' | 'f' | 'F' | 'g' | 'h' | 'H' | 'K' | 'm' | 'M' | 's' | 't' | 'y' | 'z' => {
                let mut count = 1;
                while letters.next_if_eq(&letter).is_some() {
                    count += 1;
                }
                found.push(Piece::Field(letter, count));
            }
            other => say(&mut found, other),
        }
    }
    found
}

fn pattern_of(format: &str, words: &DateWords) -> (String, bool) {
    let mut letters = format.chars();
    let only = letters.next().filter(|_| letters.next().is_none());
    match only {
        Some(letter) => standard(letter, words).unwrap_or_else(|| (format.to_string(), false)),
        None if format.is_empty() => pattern_of("G", words),
        None => (format.to_string(), false),
    }
}

pub fn shows_seconds(format: &str, words: &DateWords) -> bool {
    pieces(&pattern_of(format, words).0)
        .iter()
        .any(|piece| matches!(piece, Piece::Field('s' | 'f' | 'F', _)))
}

pub fn date_text<Tz: TimeZone>(
    format: &str,
    time: &DateTime<Tz>,
    utc: bool,
    words: &DateWords,
) -> String {
    if format == "U" && !utc {
        return date_text(format, &time.to_utc(), true, words);
    }
    let (pattern, plain) = pattern_of(format, words);
    let english;
    let words = if plain {
        english = DateWords::english();
        &english
    } else {
        words
    };
    let minutes_ahead = time.offset().fix().local_minus_utc() / 60;
    let sign = if minutes_ahead < 0 { '-' } else { '+' };
    let (ahead_hours, ahead_minutes) = (minutes_ahead.abs() / 60, minutes_ahead.abs() % 60);
    let twelve = (time.hour() + 11) % 12 + 1;
    let year = time.year();
    let fraction = |count: usize| {
        let ticks = format!("{:07}", (time.nanosecond() % 1_000_000_000) / 100);
        ticks[..count.min(7)].to_string()
    };
    let padded = |number: u32, count: usize| {
        if count == 1 {
            number.to_string()
        } else {
            format!("{number:02}")
        }
    };
    let mut out = String::new();
    for piece in pieces(&pattern) {
        let said = match piece {
            Piece::Words(words) => words,
            Piece::Field('d', count @ (1 | 2)) => padded(time.day(), count),
            Piece::Field('d', count) => {
                let names = if count == 3 {
                    &words.short_weekdays
                } else {
                    &words.weekdays
                };
                names[time.weekday().num_days_from_sunday() as usize].clone()
            }
            Piece::Field('M', count @ (1 | 2)) => padded(time.month(), count),
            Piece::Field('M', count) => {
                let names = if count == 3 {
                    &words.short_months
                } else {
                    &words.months
                };
                names[time.month0() as usize].clone()
            }
            Piece::Field('y', count @ (1 | 2)) => padded(year.rem_euclid(100) as u32, count),
            Piece::Field('y', count) => format!("{year:0count$}"),
            Piece::Field('h', count) => padded(twelve, count),
            Piece::Field('H', count) => padded(time.hour(), count),
            Piece::Field('m', count) => padded(time.minute(), count),
            Piece::Field('s', count) => padded(time.second(), count),
            Piece::Field('f', count) => fraction(count),
            Piece::Field('F', count) => {
                let shown = fraction(count).trim_end_matches('0').to_string();
                if shown.is_empty() && out.ends_with('.') {
                    out.pop();
                }
                shown
            }
            Piece::Field('t', count) => {
                let half = &words.halves[usize::from(time.hour() >= 12)];
                if count == 1 {
                    half.chars().take(1).collect()
                } else {
                    half.clone()
                }
            }
            Piece::Field('K', _) if utc => "Z".to_string(),
            Piece::Field('z', 1) => format!("{sign}{ahead_hours}"),
            Piece::Field('z', 2) => format!("{sign}{ahead_hours:02}"),
            Piece::Field('z' | 'K', _) => format!("{sign}{ahead_hours:02}:{ahead_minutes:02}"),
            Piece::Field('g', _) => "AD".to_string(),
            Piece::Field('/', _) => words.day_sign.clone(),
            Piece::Field(':', _) => words.time_sign.clone(),
            Piece::Field(letter, _) => letter.to_string(),
        };
        out.push_str(&said);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn german() -> DateWords {
        let mut words = DateWords::english();
        words.weekdays[3] = "Mittwoch".into();
        words.short_weekdays[3] = "Mi".into();
        words.months[11] = "Dezember".into();
        words.short_months[11] = "Dez".into();
        words.day_sign = ".".into();
        words.short_day = "dd/MM/yyyy".into();
        words.twelve_hours = false;
        words
    }

    fn said(format: &str, words: &DateWords) -> String {
        let time = chrono::FixedOffset::east_opt(3600)
            .and_then(|zone| zone.with_ymd_and_hms(2026, 12, 30, 22, 6, 7).single())
            .expect("a time");
        date_text(format, &time, false, words)
    }

    #[test]
    fn the_format_decides_the_order_and_the_clock_and_the_region_gives_the_words() {
        let (english, german) = (DateWords::english(), german());
        for (format, there, here) in [
            ("HH:mm:ss", "22:06:07", "22:06:07"),
            ("H:m", "22:6", "22:6"),
            ("h:mm tt", "10:06 PM", "10:06 PM"),
            ("MM/dd/yyyy", "12/30/2026", "12.30.2026"),
            (
                "dddd, dd MMMM yyyy",
                "Wednesday, 30 December 2026",
                "Mittwoch, 30 Dezember 2026",
            ),
            ("ddd, d MMM yy", "Wed, 30 Dec 26", "Mi, 30 Dez 26"),
            ("yyy", "2026", "2026"),
            ("T", "10:06:07 PM", "22:06:07"),
            ("d", "12/30/2026", "30.12.2026"),
            (
                "D",
                "Wednesday, December 30, 2026",
                "Mittwoch, 30. Dezember 2026",
            ),
            ("", "12/30/2026 10:06:07 PM", "30.12.2026 22:06:07"),
            (
                "U",
                "Wednesday, December 30, 2026 9:06:07 PM",
                "Mittwoch, 30. Dezember 2026 21:06:07",
            ),
            (
                "r",
                "Wed, 30 Dec 2026 22:06:07 GMT",
                "Wed, 30 Dec 2026 22:06:07 GMT",
            ),
        ] {
            assert_eq!(said(format, &english), there, "{format}");
            assert_eq!(said(format, &german), here, "{format}");
        }
    }

    #[test]
    fn quoted_and_escaped_letters_stay_as_they_are() {
        let words = DateWords::english();
        assert_eq!(said("HH 'hours' mm\\m", &words), "22 hours 06m");
        assert_eq!(said("HH 'open", &words), "22 open");
        assert_eq!(said("%h", &words), "10");
        assert_eq!(said("HH:mm zzz", &words), "22:06 +01:00");
        assert_eq!(said("ss.FFF", &words), "07");
        assert_eq!(said("ß→\\", &words), "ß→");
        assert_eq!(said("yyyyyyyyyy ffffffffff", &words), "0000002026 0000000");
    }

    #[test]
    fn only_shown_seconds_count() {
        let words = DateWords::english();
        for format in ["HH:mm:ss", "T", "", "G", "s", "mm.f"] {
            assert!(shows_seconds(format, &words), "{format}");
        }
        for format in ["HH:mm", "t", "D", "HH 'seconds'", "HH\\s"] {
            assert!(!shows_seconds(format, &words), "{format}");
        }
    }
}
