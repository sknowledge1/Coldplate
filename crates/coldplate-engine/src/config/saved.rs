use std::fs;

use super::*;

const ENGINE: &str = include_str!("saved/engine.toml");
const AUTOMATION: &str = include_str!("saved/automation.json");

#[test]
fn service_starts_immediately_without_a_saved_delay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.toml");
    for text in ["", "[service]"] {
        let config = Config::load_from(&path, text).unwrap();
        assert_eq!(config.service.start_delay, 0);
    }
}

#[test]
fn upgrade_resets_custom_start_delay_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.toml");
    fs::write(&path, "[service]\nstart-delay = 120\nwake-hold = 45").unwrap();
    let config = Config::load_or_default(&path).unwrap();
    assert_eq!(config.service.start_delay, 0);
    assert_eq!(config.service.wake_hold, 45);
    config.save(&path).unwrap();
    let mut config = Config::load(&path).unwrap();
    assert_eq!(config.service.start_delay, 0);
    config.service.start_delay = 120;
    config.save(&path).unwrap();
    let reloaded = Config::load_or_default(&path).unwrap();
    assert_eq!(reloaded.service.start_delay, 120);
    assert_eq!(reloaded.service.wake_hold, 45);
}

#[test]
fn settings_saved_by_released_versions_still_open() {
    for release in [6, 10, 11, 12] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("engine.toml");
        fs::write(&path, ENGINE).unwrap();
        let saved = AUTOMATION.replace(": 11,\n", &format!(": {release},\n"));
        fs::write(Config::automation_path(&path), saved).unwrap();
        let config = Config::load_or_default(&path).unwrap();
        assert_eq!(config.service.start_delay, 0);
        assert_eq!(config.software_sensors.iter().flatten().count(), 2);
        let marks = [(2, false), (7, true)].into();
        assert_eq!(config.pump_marks["10000-00001"], marks);
        let play = &config.play;
        let names = [&config.logs[0].name, &play.inputs[0].name];
        assert_eq!(names, ["Cooling", "Room"]);
        let names = [&play.sensors[0].name, &play.actions[0].name];
        assert_eq!(names, ["Warmest water", "Warm water"]);
        assert_eq!(play.profiles.rules[0].profile, 2);
    }
}

#[test]
fn a_damaged_aquaero_name_does_not_stop_the_settings_from_opening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.toml");
    let text = "[aquaero_names.55555-00001]\ntemp1 = \" Water \"\nfan99 = \"Gone\"\nfan1 = \" \"\n[aquaero_names.55555-00002]\nrelay = \"Gone\"\n";
    let config = Config::load_from(&path, text).unwrap();
    assert_eq!(config.aquaero_names.len(), 1);
    let names = &config.aquaero_names["55555-00001"];
    assert_eq!(names.own("temp1"), Some("Water"));
    assert_eq!(names.own("fan1"), None);
    config.save(&path).unwrap();
    assert_eq!(
        Config::load(&path).unwrap().aquaero_names,
        config.aquaero_names
    );
}
