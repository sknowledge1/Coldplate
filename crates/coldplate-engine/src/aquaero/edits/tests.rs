use super::*;
use coldplate_ipc::aquaero::ModeChange;
use coldplate_proto::aquaero::{SETTINGS_REPORT_ID, STRUCTURE_VERSION};

pub(super) fn reports(hardware: u16, index: usize) -> (Status, Settings, Settings) {
    let status = Status {
        hardware,
        firmware: 2104,
        structure: STRUCTURE_VERSION,
    };
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    report[SETTINGS_REPORT_LEN - 1] = 0xb7;
    let before = Settings::from_report(&report).unwrap();
    let after = before
        .with_modes(&[(index, OutputMode::Pwm)], status.model().unwrap())
        .unwrap();
    (status, before, after)
}

#[test]
fn a_failed_backup_leaves_the_pending_change_recoverable() {
    let (status, before, after) = reports(5600, 3);
    let root = tempfile::tempdir().unwrap();
    let dir = folder(root.path(), "demo", status);
    MODES.keep(&dir, &before, &after, status).unwrap();
    fs::create_dir(dir.join("mode.pending.tmp")).unwrap();
    assert!(MODES.keep(&dir, &after, &before, status).is_err());
    assert_eq!(
        MODES.previous(&dir, &after, status),
        Some(ModeChange {
            output: 4,
            pwm: false
        })
    );
    assert_eq!(MODES.previous(&dir, &before, status), None);
}
