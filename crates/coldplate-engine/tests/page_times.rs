#[path = "../../coldplate-ui/src/date_format.rs"]
mod date_format;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/drawing.rs"]
mod drawing;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/model.rs"]
mod model;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/palette.rs"]
mod palette;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/region.rs"]
mod region;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/ring.rs"]
mod ring;

use chrono::TimeZone as _;
use date_format::{date_text, shows_seconds};
use drawing::{Kind, Node, Part, Tiles};
use region::{DateWords, day_order, sign_in};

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

#[test]
fn times_and_wrapping_rows_are_stored_in_a_form_older_versions_read() {
    let time = Part::Time {
        utc: true,
        format: "HH:mm".into(),
    };
    let words = Part::Words(vec!["at ".into()]);
    let wrap = |wrap| Kind::Stack {
        sideways: true,
        wrap,
    };
    let row = Node {
        kind: wrap(Some(Tiles::default())),
        children: vec![Node::text(vec![words, time], 12.0)],
        ..Node::default()
    };
    let stored = serde_json::to_value(&row).unwrap();
    assert_eq!(
        stored,
        serde_json::json!({
            "kind": { "stack": { "sideways": true, "wrap": {} } },
            "children": [{ "kind": { "text": {
                "parts": [{ "words": ["at "] }, { "words": [] }],
                "size": 12.0,
                "times": [{ "part": 1, "utc": true, "format": "HH:mm" }]
            } } }]
        })
    );
    assert_eq!(serde_json::from_value::<Node>(stored).unwrap(), row);
    let plain = serde_json::to_value(wrap(None)).unwrap();
    assert_eq!(plain, serde_json::json!({ "stack": { "sideways": true } }));
}
