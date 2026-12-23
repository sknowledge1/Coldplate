use std::fs;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MOST: usize = 2000;

static FILE: OnceLock<PathBuf> = OnceLock::new();

fn file_beside(state: &Path) -> PathBuf {
    state.with_file_name("crash.txt")
}

pub fn keep_beside(state: &Path) {
    let _ = FILE.set(file_beside(state));
}

pub fn write(panic: &PanicHookInfo, thread: &str) {
    let Some(file) = FILE.get() else {
        return;
    };
    let place = panic.location().map(ToString::to_string);
    let _ = fs::write(
        file,
        format!(
            "Coldplate {}, thread {thread}, {}: {}",
            env!("CARGO_PKG_VERSION"),
            place.as_deref().unwrap_or("unknown place"),
            panic.payload_as_str().unwrap_or("no message"),
        ),
    );
}

pub fn take(state: &Path) -> Option<String> {
    let file = file_beside(state);
    let bytes = fs::read(&file).ok()?;
    let _ = fs::remove_file(&file);
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MOST)]);
    let home = std::env::var("HOME").unwrap_or_default();
    let real = fs::canonicalize(&home).unwrap_or_default();
    let text = without_private(&text, &real.to_string_lossy());
    Some(without_private(&text, &home)).filter(|text| !text.is_empty())
}

fn without_private(text: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    let text = if home.is_empty() {
        text.to_owned()
    } else {
        text.replace(home, "~")
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut shown = String::with_capacity(text.len());
    let mut digits = String::new();
    for c in text.chars().map(Some).chain([None]) {
        if let Some(digit) = c.filter(char::is_ascii_digit) {
            digits.push(digit);
            continue;
        }
        shown.push_str(if digits.len() >= 5 { "#####" } else { &digits });
        digits.clear();
        shown.extend(c);
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_is_told_once_without_home_or_serial() {
        let folder = tempfile::tempdir().unwrap();
        let state = folder.path().join("engine.json");
        assert_eq!(take(&state), None);
        fs::write(folder.path().join("crash.txt"), "a\nb").unwrap();
        assert_eq!(take(&state).as_deref(), Some("a b"));
        assert_eq!(take(&state), None);
        assert_eq!(
            without_private(
                "src/a.rs:1234:5: no /home/me/x for 12345-00042",
                "/home/me/"
            ),
            "src/a.rs:1234:5: no ~/x for #####-#####"
        );
    }
}
