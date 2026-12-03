use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use coldplate_ipc::i18n::trf;

const MOST_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Window,
    Service,
    Outputs,
}

impl Category {
    pub const ALL: [Self; 3] = [Self::Window, Self::Service, Self::Outputs];

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Window => "events-window.log",
            Self::Service => "events.log",
            Self::Outputs => "events-outputs.log",
        }
    }

    pub fn path_in(self, data_dir: &Path) -> PathBuf {
        data_dir.join(self.file_name())
    }
}

pub struct EventLog {
    path: Option<PathBuf>,
    on: bool,
}

impl EventLog {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self { path, on: true }
    }

    pub fn of(category: Category, data_dir: &Path, on: bool) -> Self {
        Self {
            path: Some(category.path_in(data_dir)),
            on,
        }
    }

    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    pub fn note(&self, text: &str) {
        eprintln!("{text}");
        if !self.on {
            return;
        }
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        if let Err(error) = self.append(&format!("{stamp}  {}\n", text.replace('\n', " "))) {
            eprintln!("cannot write the event log: {error}");
        }
    }

    pub fn note_as(&self, level: &str, text: &str) {
        // i18n: a line of the event log: {0} says how weighty it is, such as "Warning", {1} what happened
        self.note(&trf("[{0}] {1}", &[&level, &text]));
    }

    fn append(&self, line: &str) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        if fs::metadata(path).is_ok_and(|file| file.len() > MOST_BYTES) {
            let text = fs::read(path)?;
            let middle = text.len() / 2;
            let cut = text[middle..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(text.len(), |at| middle + at + 1);
            fs::write(path, &text[cut..])?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line.as_bytes())
    }
}
