#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]

use std::cell::Cell;
use std::collections::HashMap;
use std::env;
use std::fmt::{Display, Write as _};
use std::marker::PhantomData;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

static EMBEDDED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/catalogues.rs"));

const CONTEXT_END: char = '\u{4}';

const TWO_FORMS: &str = "n != 1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
}

#[derive(Debug)]
pub struct Catalogue {
    texts: HashMap<String, String>,
    plurals: HashMap<String, Vec<String>>,
    rule: String,
}

#[derive(Default)]
struct Entry {
    context: String,
    id: Option<String>,
    plural: bool,
    forms: Vec<String>,
    fuzzy: bool,
}

#[derive(Clone, Copy)]
enum Part {
    Context,
    Id,
    IdPlural,
    Form(usize),
}

fn unquote(quoted: &str) -> String {
    let inner = quoted.strip_prefix('"').map_or(quoted, |rest| {
        rest.rfind('"').map_or(rest, |end| &rest[..end])
    });
    if !inner.contains('\\') {
        return inner.to_owned();
    }
    let mut bytes = Vec::with_capacity(inner.len());
    let mut rest = inner.bytes().peekable();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match rest.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(b'r') => bytes.push(b'\r'),
            Some(b'a') => bytes.push(7),
            Some(b'b') => bytes.push(8),
            Some(b'v') => bytes.push(11),
            Some(b'f') => bytes.push(12),
            Some(b'x') => {
                let mut value = 0u32;
                while let Some(digit) = rest.peek().and_then(|&next| char::from(next).to_digit(16))
                {
                    value = value * 16 + digit;
                    rest.next();
                }
                bytes.push(value as u8);
            }
            Some(first @ b'0'..=b'7') => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    let Some(digit) = rest.peek().and_then(|&next| char::from(next).to_digit(8))
                    else {
                        break;
                    };
                    value = value * 8 + digit;
                    rest.next();
                }
                bytes.push(value as u8);
            }
            Some(other) => bytes.push(other),
            None => bytes.push(b'\\'),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Catalogue {
    pub fn parse(po: &str) -> Self {
        #[cfg(test)]
        tests::PARSED.set(tests::PARSED.get() + 1);
        let mut catalogue = Self {
            texts: HashMap::new(),
            plurals: HashMap::new(),
            rule: TWO_FORMS.to_string(),
        };
        let mut entry = Entry::default();
        let mut part = None;
        let mut unused = String::new();
        for line in po.lines() {
            let line = line.trim();
            if line.is_empty() {
                catalogue.keep(std::mem::take(&mut entry));
                part = None;
                continue;
            }
            if let Some(comment) = line.strip_prefix('#') {
                if !entry.forms.is_empty() {
                    catalogue.keep(std::mem::take(&mut entry));
                    part = None;
                }
                if comment.starts_with(',') && comment.contains("fuzzy") {
                    entry.fuzzy = true;
                }
                continue;
            }
            let quoted = if line.starts_with('"') {
                line
            } else {
                let (keyword, quoted) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                if matches!(keyword, "msgctxt" | "msgid") && entry.id.is_some() {
                    catalogue.keep(std::mem::take(&mut entry));
                }
                part = match keyword {
                    "msgctxt" => Some(Part::Context),
                    "msgid" => {
                        entry.id = Some(String::new());
                        Some(Part::Id)
                    }
                    "msgid_plural" => {
                        entry.plural = true;
                        Some(Part::IdPlural)
                    }
                    "msgstr" => Some(Part::Form(0)),
                    _ => keyword
                        .strip_prefix("msgstr[")
                        .and_then(|rest| rest.strip_suffix(']'))
                        .and_then(|index| index.parse().ok())
                        .filter(|index| *index < 16)
                        .map(Part::Form),
                };
                if let Some(Part::Form(index)) = part
                    && entry.forms.len() <= index
                {
                    entry.forms.resize(index + 1, String::new());
                }
                quoted.trim()
            };
            let target = match part {
                Some(Part::Context) => &mut entry.context,
                Some(Part::Id) => entry.id.get_or_insert_default(),
                Some(Part::IdPlural) => &mut unused,
                Some(Part::Form(index)) => &mut entry.forms[index],
                None => continue,
            };
            target.push_str(&unquote(quoted));
        }
        catalogue.keep(entry);
        catalogue
    }

    fn keep(&mut self, entry: Entry) {
        let Some(id) = entry.id else {
            return;
        };
        if id.is_empty() && entry.context.is_empty() {
            for line in entry.forms.first().map_or("", String::as_str).lines() {
                if let Some(("Plural-Forms", forms)) = line.split_once(':') {
                    let rule = forms
                        .split(';')
                        .find_map(|part| part.trim().strip_prefix("plural="));
                    if let Some(rule) = rule {
                        self.rule = rule.trim().to_string();
                    }
                }
            }
            return;
        }
        if entry.fuzzy || entry.forms.iter().all(String::is_empty) {
            return;
        }
        let key = if entry.context.is_empty() {
            id
        } else {
            format!("{}{CONTEXT_END}{id}", entry.context)
        };
        if entry.plural {
            self.plurals.insert(key, entry.forms);
        } else if let Some(text) = entry.forms.into_iter().next() {
            self.texts.insert(key, text);
        }
    }

    pub fn get<'a>(&'a self, text: &'a str) -> &'a str {
        self.texts.get(text).map_or(text, String::as_str)
    }

    pub fn get_in<'a>(&'a self, context: &str, text: &'a str) -> &'a str {
        self.texts
            .get(&format!("{context}{CONTEXT_END}{text}"))
            .map_or(text, String::as_str)
    }

    pub fn get_counted<'a>(&'a self, one: &'a str, many: &'a str, count: usize) -> &'a str {
        self.plurals
            .get(one)
            .and_then(|forms| forms.get(plural_form(&self.rule, count as u64)))
            .filter(|form| !form.is_empty())
            .map_or(if count == 1 { one } else { many }, String::as_str)
    }

    pub fn len(&self) -> usize {
        self.texts.len() + self.plurals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

struct Rule<'a> {
    rest: &'a [u8],
    count: u64,
}

fn plural_form(rule: &str, count: u64) -> usize {
    let mut rule = Rule {
        rest: rule.as_bytes(),
        count,
    };
    usize::try_from(rule.choice()).unwrap_or(0)
}

impl Rule<'_> {
    fn takes(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_ascii_start();
        match self.rest.strip_prefix(token.as_bytes()) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn choice(&mut self) -> u64 {
        let condition = self.either();
        if !self.takes("?") {
            return condition;
        }
        let this = self.choice();
        self.takes(":");
        let that = self.choice();
        if condition != 0 { this } else { that }
    }

    fn either(&mut self) -> u64 {
        let mut value = self.both();
        while self.takes("||") {
            let other = self.both();
            value = u64::from(value != 0 || other != 0);
        }
        value
    }

    fn both(&mut self) -> u64 {
        let mut value = self.comparison();
        while self.takes("&&") {
            let other = self.comparison();
            value = u64::from(value != 0 && other != 0);
        }
        value
    }

    fn comparison(&mut self) -> u64 {
        let mut value = self.remainder();
        while let Some(sign) = ["==", "!=", "<=", ">=", "<", ">"]
            .into_iter()
            .find(|sign| self.takes(sign))
        {
            let other = self.remainder();
            value = u64::from(match sign {
                "==" => value == other,
                "!=" => value != other,
                "<=" => value <= other,
                ">=" => value >= other,
                "<" => value < other,
                _ => value > other,
            });
        }
        value
    }

    fn remainder(&mut self) -> u64 {
        let mut value = self.term();
        while self.takes("%") {
            value = value.checked_rem(self.term()).unwrap_or(0);
        }
        value
    }

    fn term(&mut self) -> u64 {
        if self.takes("(") {
            let value = self.choice();
            self.takes(")");
            return value;
        }
        if self.takes("n") {
            return self.count;
        }
        let digits = self
            .rest
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let (number, rest) = self.rest.split_at(digits);
        self.rest = rest;
        number.iter().fold(0u64, |value, digit| {
            value
                .saturating_mul(10)
                .saturating_add(u64::from(digit - b'0'))
        })
    }
}

pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    fill_counted(text, values, None)
}

fn fill_counted(text: &str, values: &[&dyn Display], count: Option<usize>) -> String {
    let mut filled = String::with_capacity(text.len() + 16);
    let mut rest = text;
    let mut turn = 0;
    while let Some(at) = rest.find(['{', '}']) {
        filled.push_str(&rest[..at]);
        let brace = &rest[at..];
        if let Some(after) = brace.strip_prefix("{{") {
            filled.push('{');
            rest = after;
            continue;
        }
        if let Some(after) = brace.strip_prefix("}}").or_else(|| brace.strip_prefix('}')) {
            filled.push('}');
            rest = after;
            continue;
        }
        let Some(end) = brace.find('}') else {
            filled.push_str(brace);
            return filled;
        };
        let place = brace[1..end].trim();
        let value: Option<&dyn Display> = if place.is_empty() {
            turn += 1;
            values.get(turn - 1).copied()
        } else if place == "n" {
            count.as_ref().map(|count| count as &dyn Display)
        } else {
            place
                .parse::<usize>()
                .ok()
                .and_then(|index| values.get(index).copied())
        };
        match value {
            Some(value) => {
                let _ = write!(filled, "{value}");
            }
            None => filled.push_str(&brace[..=end]),
        }
        rest = &brace[end + 1..];
    }
    filled.push_str(rest);
    filled
}

fn catalogue_at(place: usize) -> Option<&'static Catalogue> {
    static READ: OnceLock<Vec<OnceLock<Catalogue>>> = OnceLock::new();
    let (_, po) = EMBEDDED.get(place)?;
    READ.get_or_init(|| EMBEDDED.iter().map(|_| OnceLock::new()).collect())
        .get(place)
        .map(|read| read.get_or_init(|| Catalogue::parse(po)))
}

fn own_name(po: &'static str) -> Option<&'static str> {
    po.lines()
        .find_map(|line| {
            line.strip_prefix("\"X-Language-Name:")?
                .strip_suffix("\\n\"")
        })
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

pub fn languages() -> &'static [Language] {
    static ALL: OnceLock<Vec<Language>> = OnceLock::new();
    ALL.get_or_init(|| {
        let english = Language {
            code: "en",
            name: "English",
        };
        std::iter::once(english)
            .chain(EMBEDDED.iter().map(|&(code, po)| Language {
                code,
                name: own_name(po).unwrap_or(code),
            }))
            .collect()
    })
}

pub fn catalogue(code: &str) -> Option<&'static Catalogue> {
    catalogue_at(EMBEDDED.iter().position(|(known, _)| *known == code)?)
}

static SPOKEN: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static OWN: Cell<Option<usize>> = const { Cell::new(None) };
    static CONFINED: Cell<usize> = const { Cell::new(0) };
}

fn spoken() -> usize {
    OWN.get().unwrap_or_else(|| SPOKEN.load(Ordering::Relaxed))
}

fn current() -> Option<&'static Catalogue> {
    catalogue_at(spoken().checked_sub(1)?)
}

pub fn set_language(code: &str) {
    let index = languages()
        .iter()
        .position(|language| language.code == code)
        .unwrap_or(0);
    if OWN.get().is_some() {
        OWN.set(Some(index));
    } else {
        SPOKEN.store(index, Ordering::Relaxed);
    }
}

pub fn language() -> &'static str {
    languages()
        .get(spoken())
        .map_or("en", |language| language.code)
}

fn language_of_locale(locale: &str) -> &'static str {
    let name = locale.split(['.', '@']).next().unwrap_or("");
    let alone = name.split(['_', '-']).next().unwrap_or("");
    let same = |code: &str, wanted: &str| code.replace('-', "_").eq_ignore_ascii_case(wanted);
    let named = name.replace('-', "_");
    languages()
        .iter()
        .find(|language| same(language.code, &named))
        .or_else(|| {
            languages()
                .iter()
                .find(|language| same(language.code, alone))
        })
        .or_else(|| {
            let wanted = chinese_of(&named)?;
            languages()
                .iter()
                .find(|language| same(language.code, wanted))
        })
        .map_or("en", |language| language.code)
}

fn chinese_of(locale: &str) -> Option<&'static str> {
    let mut parts = locale.split('_');
    if !parts.next()?.eq_ignore_ascii_case("zh") {
        return None;
    }
    let traditional = parts.any(|part| {
        ["TW", "HK", "MO", "Hant"]
            .iter()
            .any(|written| part.eq_ignore_ascii_case(written))
    });
    Some(if traditional { "zh_TW" } else { "zh_CN" })
}

fn language_of_environment(variable: impl Fn(&str) -> Option<String>) -> &'static str {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| variable(name).filter(|value| !value.is_empty()))
        .unwrap_or_default();
    language_of_locale(&locale)
}

pub fn system_language() -> &'static str {
    if OWN.get().is_some() {
        return "en";
    }
    language_of_environment(|name| env::var(name).ok())
}

pub fn language_for(choice: &str) -> &'static str {
    if choice.is_empty() {
        return system_language();
    }
    languages()
        .iter()
        .find(|language| language.code == choice)
        .map_or("en", |language| language.code)
}

#[derive(Debug)]
pub struct Confined(PhantomData<*const ()>);

pub fn confine_to_thread() -> Confined {
    if CONFINED.replace(CONFINED.get() + 1) == 0 {
        OWN.set(Some(0));
    }
    Confined(PhantomData)
}

impl Drop for Confined {
    fn drop(&mut self) {
        let left = CONFINED.get().saturating_sub(1);
        CONFINED.set(left);
        if left == 0 {
            OWN.set(None);
        }
    }
}

pub fn tr(text: &str) -> String {
    match current() {
        Some(catalogue) => catalogue.get(text).to_owned(),
        None => text.to_owned(),
    }
}

pub fn tr_static(text: &'static str) -> &'static str {
    match current() {
        Some(catalogue) => catalogue.get(text),
        None => text,
    }
}

pub const fn tr_later(text: &'static str) -> &'static str {
    text
}

pub fn trf(text: &str, values: &[&dyn Display]) -> String {
    fill(
        current().map_or(text, |catalogue| catalogue.get(text)),
        values,
    )
}

pub fn trn(one: &str, many: &str, count: usize, values: &[&dyn Display]) -> String {
    let text = match current() {
        Some(catalogue) => catalogue.get_counted(one, many, count),
        None if count == 1 => one,
        None => many,
    };
    fill_counted(text, values, Some(count))
}

pub fn trc(context: &str, text: &str) -> String {
    match current() {
        Some(catalogue) => catalogue.get_in(context, text).to_owned(),
        None => text.to_owned(),
    }
}

pub fn trc_static(context: &str, text: &'static str) -> &'static str {
    match current() {
        Some(catalogue) => catalogue.get_in(context, text),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        pub(super) static PARSED: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn every_built_in_language_has_a_name_texts_and_a_form_for_each_count() {
        assert_eq!(languages().len(), EMBEDDED.len() + 1);
        for (language, (code, po)) in languages()[1..].iter().zip(EMBEDDED) {
            assert_eq!(language.code, *code);
            assert_eq!(Some(language.name), own_name(po), "{code}");
            let catalogue = Catalogue::parse(po);
            assert!(catalogue.texts.len() > 1000, "{code}: {}", catalogue.len());
            assert!(!catalogue.plurals.is_empty(), "{code}");
            for (text, forms) in &catalogue.plurals {
                for count in 0..=200 {
                    let form = forms.get(plural_form(&catalogue.rule, count));
                    assert!(form.is_some_and(|f| !f.is_empty()), "{code}: {text}");
                }
            }
        }
    }

    #[test]
    fn a_quoted_line_is_read_with_and_without_escapes() {
        assert_eq!(unquote("\"L\u{fc}fter\""), "L\u{fc}fter");
        assert_eq!(unquote("\"\\\"L\u{fc}fter\\\"\\n\""), "\"L\u{fc}fter\"\n");
        assert_eq!(unquote("\"\\303\\xbc\""), "\u{fc}");
        assert_eq!(unquote("\"\""), "");
    }

    #[test]
    fn a_language_is_read_only_when_a_text_of_it_is_shown() {
        const TEXT: &str = "Settings";
        let _own = confine_to_thread();
        let before = PARSED.get();
        set_language(language_for("en"));
        assert_eq!(language_of_locale("de_DE.UTF-8"), "de");
        assert_eq!(tr(TEXT), TEXT);
        assert_eq!(languages()[1].name, "Deutsch");
        assert_eq!(PARSED.get(), before);

        set_language(language_for("de"));
        assert_eq!(language(), "de");
        assert_eq!(tr(TEXT), "Einstellungen");
        let german = catalogue("de").map(|german| german.get(TEXT));
        assert_eq!(german, Some("Einstellungen"));
        set_language("en");
        assert_eq!(tr(TEXT), TEXT);
        assert!(catalogue("en").is_none());
    }
}
