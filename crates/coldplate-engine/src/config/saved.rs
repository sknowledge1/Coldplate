use std::fs;
use std::time::Duration;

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
        assert!(!Config::from_newer(&path));
        assert_eq!(Config::keep_newer(&path).unwrap(), None);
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

#[test]
fn an_older_version_keeps_a_copy_of_the_data_sources_of_alerts() {
    const LAST_WITHOUT_THEM: u32 = 12;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.toml");
    fs::write(&path, ENGINE).unwrap();
    fs::write(Config::automation_path(&path), AUTOMATION).unwrap();
    let mut config = Config::load(&path).unwrap();
    let alert = config.play.actions[0].clone();
    config.play.actions = (2..=5)
        .map(|kind| {
            let mut action = alert.clone();
            action.id = format!("kind-{kind}");
            action.action = Action::of_kind(kind);
            *action.action.data_mut().unwrap() = vec!["octo/sensor1".to_string()];
            action
        })
        .collect();
    config.save(&path).unwrap();
    let stamp = Config::version_in(&Config::automation_path(&path)).unwrap();
    assert!(stamp > LAST_WITHOUT_THEM);
    assert_eq!(Config::load(&path).unwrap().play, config.play);

    // What a version that knows less does with these settings.
    let saved = fs::read_to_string(Config::automation_path(&path)).unwrap();
    let unknown = super::SETTINGS_VERSION + 1;
    let newer = saved.replacen(&format!(": {stamp},"), &format!(": {unknown},"), 1);
    fs::write(Config::automation_path(&path), &newer).unwrap();
    assert!(Config::from_newer(&path));
    config.play.actions.clear();
    config.save(&path).unwrap();
    let kept = Config::newer_copy(&path).join("automation.json");
    assert_eq!(fs::read_to_string(kept).unwrap(), newer);
}

#[test]
fn a_program_watched_by_a_sensor_and_an_action_is_there_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.toml");
    fs::write(&path, ENGINE).unwrap();
    fs::write(Config::automation_path(&path), AUTOMATION).unwrap();
    let mut config = Config::load(&path).unwrap();
    let kind = Kind::Process {
        name: "firefox".to_string(),
    };
    let mut watched = Block::new(9, kind, 40.0, 200.0);
    watched.name = "Browser".to_string();
    let play = &mut config.play;
    play.sensors[0].graph.blocks.push(watched.clone());
    play.actions[0].graph.blocks.push(watched);
    config.save(&path).unwrap();
    assert_eq!(Config::load(&path).unwrap().play, config.play);
}

#[test]
fn going_back_to_a_version_without_reading_ids_never_gives_one_to_another_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine.toml");
    let automation = Config::automation_path(&path);
    fs::write(&path, ENGINE).unwrap();
    fs::write(&automation, AUTOMATION).unwrap();
    let ids = |config: &Config| {
        let actions = config.play.actions.iter().map(|action| action.id.clone());
        let hotkeys = config.play.hotkeys.iter();
        actions
            .chain(hotkeys.map(|hotkey| hotkey.reading.clone()))
            .collect::<Vec<_>>()
    };
    let first = ids(&Config::load(&path).unwrap());
    assert!(!first.is_empty());
    assert_eq!(ids(&Config::load(&path).unwrap()), first);

    // The older version saves a list that looks as it did at first, though the
    // entry in it is a copy of the one that had the ID.
    let later = fs::metadata(&automation).unwrap().modified().unwrap() + Duration::from_secs(60);
    fs::write(&automation, AUTOMATION).unwrap();
    let file = fs::File::options().write(true).open(&automation).unwrap();
    file.set_modified(later).unwrap();
    let again = ids(&Config::load(&path).unwrap());
    assert_eq!(again.len(), first.len());
    assert!(again.iter().all(|id| !first.contains(id)));
}
