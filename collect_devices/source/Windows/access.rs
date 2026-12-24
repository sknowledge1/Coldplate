#[expect(dead_code, reason = "Windows lets every program read these devices")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Open,
    Missing,
    Elsewhere(String),
}

pub(crate) fn check() -> Access {
    Access::Open
}

pub(crate) fn install(_in_terminal: bool) -> Result<(), String> {
    Err("Windows has no udev rule.".into())
}
