//! Automatic exports that are laid out as the Windows software writes them.

use std::path::Path;

use coldplate_ipc::logfile::Layout;

use super::sampling::{csv_files, csv_of_two_devices, export_seconds};
use super::*;

const SERIAL: &str = "809041962";

fn windows_export(f: &mut Fixture, format: ExportFormat) -> PathBuf {
    let path = csv_of_two_devices(f);
    f.session.config.exports[0].format = format;
    f.session.config.exports[0].layout = Layout::Windows;
    path
}

/// Changes the export as the window does.
pub(super) fn edit(f: &mut Fixture, change: impl FnOnce(&mut ExportSet)) {
    let mut exports = f.session.config.exports.clone();
    change(&mut exports[0]);
    let request = Request::SetExports {
        exports,
        protocol: PROTOCOL,
    };
    assert_eq!(handle(f, request).reply, [Event::Done]);
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// The lines of a file whose every line ends with a semicolon and CRLF.
fn cells(text: &str) -> Vec<Vec<&str>> {
    assert!(text.ends_with(";\r\n"), "{text:?}");
    let lines = text.split_terminator("\r\n");
    lines
        .map(|line| line.strip_suffix(';').unwrap().split(';').collect())
        .collect()
}

#[test]
fn a_csv_has_three_head_lines_and_goes_on_after_a_restart() {
    let mut f = fixture();
    let path = windows_export(&mut f, ExportFormat::Csv);
    export_seconds(&mut f, 1..=2);
    f.session.automatic = Default::default();
    export_seconds(&mut f, 3..=3);
    f.session.disconnected();
    f.session.automatic = Default::default();
    export_seconds(&mut f, 4..=4);
    connect_again(&mut f);
    export_seconds(&mut f, 5..=5);
    let text = read(&path);
    let lines = cells(&text);
    let sensor = format!("octo:{SERIAL}:data\\temperatures\\0");
    assert_eq!(lines[0], ["Identifier", &sensor, "host/cpu/load"]);
    assert_eq!(lines[1][0], "Time");
    assert_eq!(lines[1][2], "CPU load");
    assert_eq!(lines[2], ["DATETIME", "TEMPERATURE_C", "PERCENT"]);
    let rows = &lines[3..];
    let times: Vec<_> = rows.iter().map(|row| row[0]).collect();
    let second = |second| format!("1970-01-01 00:00:0{second},000");
    assert_eq!(times, (1..=5).map(second).collect::<Vec<_>>());
    let there: Vec<_> = rows.iter().map(|row| row[1] != "NaN").collect();
    assert_eq!(there, [true, true, true, false, true]);
    assert!(rows.iter().all(|row| row[2] == "40"));
    assert_eq!(csv_files(&f), 1);
}

#[test]
fn another_choice_of_sources_or_layout_keeps_the_rows_in_a_file_of_their_own() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    export_seconds(&mut f, 1..=2);
    let own = read(&path);
    assert!(own.starts_with("time,"));
    edit(&mut f, |export| export.layout = Layout::Windows);
    export_seconds(&mut f, 3..=4);
    assert_eq!(read(&f._dir.path().join("values.csv.until-3")), own);
    let recorded = read(&path);
    assert_eq!(cells(&recorded).len(), 5);

    edit(&mut f, |export| export.values.truncate(1));
    export_seconds(&mut f, 5..=5);
    assert_eq!(read(&f._dir.path().join("values.csv.until-5")), recorded);
    let recorded = read(&path);
    assert_eq!(cells(&recorded).len(), 4);

    edit(&mut f, |export| export.layout = Layout::Coldplate);
    export_seconds(&mut f, 6..=6);
    assert_eq!(read(&f._dir.path().join("values.csv.until-6")), recorded);
    assert!(read(&path).starts_with("time,"));
    assert_eq!(csv_files(&f), 4);

    // The rows are also kept when the export becomes a file of another kind.
    edit(&mut f, |export| export.layout = Layout::Windows);
    export_seconds(&mut f, 7..=7);
    let recorded = read(&path);
    edit(&mut f, |export| export.format = ExportFormat::Xml);
    export_seconds(&mut f, 8..=8);
    assert_eq!(read(&f._dir.path().join("values.csv.until-8")), recorded);
}

#[test]
fn a_file_with_another_heading_waits_for_the_device_before_it_is_set_aside() {
    for layout in [Layout::Windows, Layout::Coldplate] {
        let mut f = fixture();
        let path = csv_of_two_devices(&mut f);
        f.session.config.exports[0].layout = layout;
        std::fs::write(&path, "another\n").unwrap();
        f.session.disconnected();
        export_seconds(&mut f, 1..=2);
        assert_eq!(read(&path), "another\n");
        connect_again(&mut f);
        export_seconds(&mut f, 3..=4);
        assert_eq!(read(&f._dir.path().join("values.csv.until-3")), "another\n");
        assert_eq!(csv_files(&f), 2);
    }
}

#[test]
fn names_with_signs_of_the_file_do_not_break_its_columns() {
    let mut f = fixture();
    let path = windows_export(&mut f, ExportFormat::Csv);
    f.session.config.exports[0].values = vec!["host/hwmon/cpu/temp1".into()];
    f.session.host_sensors[0].name = "A;B \"q\"".into();
    export_seconds(&mut f, 1..=1);
    f.session.automatic = Default::default();
    export_seconds(&mut f, 2..=2);
    let text = read(&path);
    assert!(text.contains("\r\nTime;\"A;B \"\"q\"\"\";\r\n"), "{text}");
    assert_eq!(text.lines().count(), 5);
    assert_eq!(csv_files(&f), 1);
}

#[test]
fn a_quote_inside_a_name_does_not_begin_another_file() {
    for layout in [Layout::Windows, Layout::Coldplate] {
        let mut f = fixture();
        let path = csv_of_two_devices(&mut f);
        f.session.config.exports[0].layout = layout;
        for name in ["Pump 3/8\" outlet", "\"q\"", "a \"b\"; c, d", "end\""] {
            f.session.host_sensors[0].name = name.into();
            f.session.config.exports[0].path = f._dir.path().join("q.csv").display().to_string();
            let _ = std::fs::remove_file(f._dir.path().join("q.csv"));
            f.session.automatic = Default::default();
            export_seconds(&mut f, 1..=2);
            f.session.automatic = Default::default();
            export_seconds(&mut f, 3..=4);
            let text = read(&f._dir.path().join("q.csv"));
            let head = if layout.is_own() { 1 } else { 3 };
            assert_eq!(text.lines().count(), head + 4, "{layout:?} {name}: {text}");
        }
        assert!(!path.exists());
        assert_eq!(csv_files(&f), 1);
    }
}

#[test]
fn names_devices_and_types_are_those_of_the_windows_software() {
    let mut f = fixture();
    let path = windows_export(&mut f, ExportFormat::Csv);
    f.session.config.exports[0].values = ["octo/fan1/speed", "octo/fan1/output", "host/cpu/load"]
        .map(String::from)
        .into();
    let load = f.session.host_sensors.iter_mut();
    load.filter(|sensor| sensor.id == "cpu/load")
        .for_each(|sensor| sensor.unit = Unit::Rational);
    export_seconds(&mut f, 1..=1);
    let text = read(&path);
    let lines = cells(&text);
    assert_eq!(lines[1][1], lines[1][2]);
    assert_eq!(lines[2], ["DATETIME", "RPM", "PERCENT", "DECIMAL_NUMBER"]);
    edit(&mut f, |export| export.format = ExportFormat::Xml);
    export_seconds(&mut f, 2..=2);
    let text = read(&path);
    assert!(
        text.contains("<valueType>DECIMAL_NUMBER</valueType>"),
        "{text}"
    );
    assert!(text.contains("<device>System</device>"), "{text}");
}

#[test]
fn the_unit_itself_chooses_the_type_and_not_its_text() {
    let units = [
        (Unit::Minute, "MINUTES"),
        (Unit::Metre, "NUMBER"),
        (Unit::MegabyteDecimal, "SIZE_MB"),
        (Unit::Megabyte, "NUMBER"),
        (Unit::Ohm, "NUMBER"),
    ];
    for (unit, kind) in units {
        let mut f = fixture();
        let path = windows_export(&mut f, ExportFormat::Csv);
        f.session.config.exports[0].values = vec!["host/cpu/load".into()];
        for sensor in &mut f.session.host_sensors {
            sensor.unit = unit;
        }
        export_seconds(&mut f, 1..=1);
        assert_eq!(cells(&read(&path))[2], ["DATETIME", kind], "{unit:?}");
    }
}

#[test]
fn a_software_sensor_that_nothing_feeds_keeps_the_type_of_its_unit() {
    for (unit, kind) in [(Unit::Metre, "NUMBER"), (Unit::Minute, "MINUTES")] {
        let mut f = fixture();
        let path = windows_export(&mut f, ExportFormat::Csv);
        f.session.config.exports[0].values = vec!["octo/soft1".into()];
        f.session.config.software_sensors[0] = Some("hwmon/gone".into());
        let mut report = later(&status_report(), 1, None);
        report[0x45..0x47].copy_from_slice(&750i16.to_be_bytes());
        report[0x65] = values::unit_code(unit);
        sample_report(&mut f, 1, &report);
        while f.session.automatic.busy() {
            f.session.automatic.completed(&f.session.events);
            std::thread::yield_now();
        }
        assert_eq!(cells(&read(&path))[2], ["DATETIME", kind], "{unit:?}");
    }
}

#[test]
fn xml_and_json_name_the_device_and_the_place_of_every_value() {
    let mut f = fixture();
    let path = windows_export(&mut f, ExportFormat::Xml);
    f.session.config.exports[0].name = "A & B".into();
    export_seconds(&mut f, 1..=1);
    let text = read(&path);
    assert!(
        text.starts_with("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<LogDataExport ")
    );
    assert!(text.contains("<Name>A &amp; B</Name>\r\n  <ExportTime>1970-01-01T00:00:01.000+00:00</ExportTime>\r\n  <Logdata>\r\n"));
    let load = "      <t>1970-01-01T00:00:01.000</t>\r\n      <value>40</value>\r\n      \
        <name>CPU load</name>\r\n      <unit>%</unit>\r\n      <valueType>PERCENT</valueType>\r\n";
    assert!(text.contains(load), "{text}");
    let device = format!(
        "      <device>OCTO</device>\r\n      \
         <DataSourcePath>octo:{SERIAL}:data\\temperatures\\0</DataSourcePath>\r\n"
    );
    assert!(text.contains(&device), "{text}");
    assert!(text.ends_with("    </LogDataSet>\r\n  </Logdata>\r\n</LogDataExport>"));

    f.session.disconnected();
    edit(&mut f, |export| export.format = ExportFormat::Json);
    export_seconds(&mut f, 2..=12);
    let text = read(&path);
    assert!(text.contains("\"Name\": \"A \\u0026 B\""), "{text}");
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let points = json["Logdata"].as_array().unwrap();
    assert_eq!(points[0]["value"], "NaN");
    assert_eq!(points[0]["t"], "0001-01-01T00:00:00.000");
    assert_eq!(points[1]["value"], 40);
    assert_eq!(points[1]["valueType"], "PERCENT");
    assert_eq!(points[1]["DataSourcePath"], "host/cpu/load");
}

#[test]
fn an_export_from_before_the_choice_keeps_its_file_and_its_place_in_the_settings() {
    let mut f = fixture();
    csv_of_two_devices(&mut f);
    let stored = f.session.config.exports.clone();
    let saved = serde_json::to_string(&stored).unwrap();
    assert!(!saved.contains("layout"), "{saved}");
    let mut edited: Vec<ExportSet> = serde_json::from_str(&saved).unwrap();
    assert_eq!(edited, stored);
    edited[0].interval = 5;
    let request = Request::SetExports {
        exports: edited,
        protocol: PROTOCOL,
    };
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(f.session.config.exports[0].layout, Layout::Coldplate);
}

#[test]
fn an_older_window_cannot_take_the_layout_away() {
    let mut f = fixture();
    windows_export(&mut f, ExportFormat::Csv);
    let stored = f.session.config.exports.clone();
    let ask = |f: &mut Fixture, exports: Vec<ExportSet>, protocol| {
        handle(f, Request::SetExports { exports, protocol }).reply
    };
    let mut lost = stored.clone();
    lost[0].layout = Layout::Coldplate;
    let reply = ask(&mut f, lost.clone(), 0);
    assert!(matches!(&reply[..], [Event::Failed { message }] if message.contains("older")));
    assert_eq!(f.session.config.exports, stored);
    assert_eq!(ask(&mut f, lost, PROTOCOL), [Event::Done]);
    f.session.config.exports = stored;
    assert_eq!(ask(&mut f, Vec::new(), 0), [Event::Done]);
}
