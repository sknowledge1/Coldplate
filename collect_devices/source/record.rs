use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Input = 1,
    Output = 2,
    Feature = 3,
}

impl Kind {
    pub fn text(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
            Self::Feature => "feature",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Missing {
    pub what: String,
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Ok,
    Refused,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Write {
    Feature(Vec<u8>),
    Output(Vec<u8>),
    Bulk(Vec<u8>),
}

pub(crate) const TEST_NAMES: [&[u8]; 3] = [
    b"abcdefghijklmnopqrstuvw",
    b"abcdefghijklmnopqrstuvwx",
    b"Pr\xfcfung",
];

#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub test: &'static str,
    pub at: u64,
    pub write: Write,
    pub answer: Answer,
    pub took: u64,
    pub read: Option<Vec<u8>>,
    pub status: Vec<(u64, Vec<u8>)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Recording {
    pub key: String,
    pub place: u8,
    pub serial: String,
    pub product: u16,
    pub product_name: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub interface: u8,
    pub reports: BTreeMap<u8, Vec<(Kind, u8, u16)>>,
    pub stream: Vec<(u64, Vec<u8>)>,
    pub missing: Vec<Missing>,
    pub reactions: Vec<Step>,
    #[cfg_attr(
        all(windows, not(feature = "desktop")),
        expect(dead_code, reason = "only Linux runs tests")
    )]
    pub tests_complete: bool,
    pub pages: Option<Vec<serde_json::Value>>,
    pub software: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    Refused,
    NoAnswer,
    Gone,
    Other(String),
}

pub(crate) trait Link: Send {
    fn feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>, Fault>;
    fn set_feature(&mut self, report: &[u8]) -> Result<(), Fault>;
    fn output(&mut self, report: &[u8]) -> Result<(), Fault>;
    fn bulk(&mut self, packet: &[u8]) -> Result<(), Fault>;
    fn input(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, Fault>;
}

pub(crate) trait Time {
    fn now(&self) -> Duration;
    fn wait(&self, time: Duration);
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Package {
    pub title: String,
    pub body: String,
    pub branch: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub names: BTreeMap<String, String>,
    pub changes: Vec<String>,
    pub blanks: bool,
}
