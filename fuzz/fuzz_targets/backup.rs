#![no_main]

use coldplate_proto::checksum::seal_report;
use coldplate_proto::highflow;
use coldplate_proto::octo::{
    Backup, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
};
use libfuzzer_sys::fuzz_target;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn framed(body: &[u8], id: u8, len: usize, head: &[u8]) -> Vec<u8> {
    let mut report = vec![0; len];
    report[0] = id;
    report[1..=head.len()].copy_from_slice(head);
    let start = head.len() + 1;
    let taken = body.len().min(len - 2 - start);
    report[start..start + taken].copy_from_slice(&body[..taken]);
    seal_report(&mut report);
    report[0] = 0;
    report
}

fn base64(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let group = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for position in 0..4 {
            if position <= chunk.len() {
                text.push(ALPHABET[(group >> (18 - 6 * position)) as usize & 0x3F] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn templated(text: &str, settings: &[u8], names: Option<&[u8]>) -> String {
    let settings = framed(
        settings,
        SETTINGS_REPORT_ID,
        SETTINGS_REPORT_LEN,
        &2u16.to_be_bytes(),
    );
    let mut items = format!(
        "<DeviceDataItem><Name>settings</Name><Data>{}</Data></DeviceDataItem>",
        base64(&settings)
    );
    if let Some(names) = names {
        let mut flash = framed(names, NAMES_REPORT_ID, NAMES_REPORT_LEN, &[]);
        flash.resize(SETTINGS_REPORT_LEN, 0);
        items.push_str(&format!(
            "<DeviceDataItem><Name>flash</Name><Data>{}</Data></DeviceDataItem>",
            base64(&flash)
        ));
    }
    let escaped = escape(text);
    format!(
        "<DeviceBackup><DeviceSerial>{escaped}</DeviceSerial><DeviceType>octo</DeviceType>\
         <Software>{escaped}</Software><Time>{escaped}</Time><Title>{text}</Title>\
         <Comment>{escaped}</Comment><AquasuiteVersion>{escaped}</AquasuiteVersion>\
         <Data>{items}</Data></DeviceBackup>"
    )
}

fn check(text: &str) {
    match Backup::from_xml(text) {
        Ok(backup) => {
            let _ = backup.made_with_text();
        }
        Err(error) => {
            let _ = error.to_string();
        }
    }
}

fn meter(text: &str, settings_data: &[u8], name_data: &[u8]) {
    use coldplate_ipc::highflow::{Section, backup::Target};

    let target = Target {
        serial: "00000-00001".into(),
        firmware: 1017,
        demo: true,
    };
    let _ = target.open(text.as_bytes());
    let report = |data: &[u8], id, len, head: &[u8]| {
        let mut bytes = framed(data, id, len, head);
        bytes[0] = id;
        bytes
    };
    let settings = |body: &[u8]| {
        highflow::Settings::from_report(&report(
            body,
            highflow::SETTINGS_REPORT_ID,
            highflow::SETTINGS_REPORT_LEN,
            &[0, 1],
        ))
    };
    let names = |body: &[u8]| {
        highflow::Names::from_report(&report(
            body,
            highflow::NAMES_REPORT_ID,
            highflow::NAMES_REPORT_LEN,
            &[],
        ))
    };
    if let (Ok(saved), Ok(labels), Ok(current), Ok(before)) = (
        settings(settings_data),
        names(name_data),
        settings(&[]),
        names(&[]),
    ) && let Ok(bytes) = target.backup(&saved, &labels)
        && let Ok(file) = target.open(&bytes)
    {
        let _ = file.keeps_other_values(&current, &before);
        let _ = file.names(&before);
        for page in [
            Section::Calibration,
            Section::Display,
            Section::Alarms,
            Section::Standby,
            Section::Lighting,
        ] {
            let _ = file.settings(&current, page);
        }
    }
}

fn farbwerk(text: &str, data: &[u8], before: &[u8]) {
    use coldplate_ipc::farbwerk::{
        self, Snapshot,
        backup::{Page, Target},
    };
    use coldplate_proto::farbwerk360::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings};
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1025,
        demo: true,
    };
    let _ = target.open(text.as_bytes());
    let settings = |data: &[u8]| {
        let mut bytes = framed(data, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, &[0, 1]);
        bytes[0] = SETTINGS_REPORT_ID;
        Settings::from_report(&bytes)
    };
    if let (Ok(saved), Ok(current)) = (settings(data), settings(before)) {
        let history = Snapshot::new(target.firmware, &current, Some(&saved));
        if let Some(previous) = history.restore(&current)
            && let Some(slot) = farbwerk::slot_undo(&current, &previous)
        {
            let _ = farbwerk::edit(&current, &previous, Some(&previous), 1, Some(slot));
        }
        let Some(file) = target
            .backup(&saved)
            .ok()
            .and_then(|bytes| target.open(&bytes).ok())
        else {
            return;
        };
        let _ = file.keeps_other_values(&current);
        for page in [Page::Sensors, Page::Rgbpx] {
            let _ = file.settings(&current, page);
        }
    }
}

fn pump(text: &str, data: &[u8], before: &[u8]) {
    use coldplate_ipc::d5next::Snapshot;
    use coldplate_ipc::d5next::backup::{Page, Target};
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings, Status};
    let target = Target {
        serial: "00000-00006".into(),
        firmware: 1019,
        demo: true,
    };
    let _ = target.open(text.as_bytes());
    let settings = |data: &[u8]| {
        let mut bytes = framed(data, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, &[0, 1]);
        bytes[0] = SETTINGS_REPORT_ID;
        Settings::from_report(&bytes)
    };
    if let (Ok(saved), Ok(current)) = (settings(data), settings(before))
        && let Ok(bytes) = target.backup(&saved)
        && let Ok(file) = target.open(&bytes)
    {
        let status = Status {
            firmware: target.firmware,
            coolant_centidegrees: Some(2800),
            ..Default::default()
        };
        let state = Snapshot::new(&status, &current);
        for page in [Page::Sensors, Page::Pump, Page::Fan, Page::Rgbpx] {
            let _ = file.preview(&state, page);
        }
        for channel in coldplate_proto::d5next::Channel::ALL {
            let _ = coldplate_ipc::d5next::source::missing_source(
                &current,
                channel,
                coldplate_ipc::d5next::source::Inputs::from(&status),
            );
        }
    }
}

fn quadro(text: &str, data: &[u8], names: &[u8]) {
    use coldplate_ipc::quadro::Target;
    use coldplate_proto::quadro::{
        NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings,
    };
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1034,
        demo: true,
        profile: Some(1),
    };
    let report = |data: &[u8], id, len| {
        let mut bytes = framed(data, id, len, &[0, 3]);
        bytes[0] = id;
        bytes.resize(NAMES_REPORT_LEN, 0);
        base64(&bytes)
    };
    let mut current = framed(&[], SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, &[0, 3]);
    current[0] = SETTINGS_REPORT_ID;
    let Ok(current) = Settings::from_report(&current) else {
        return;
    };
    let xml = format!(
        "<DeviceBackup><DeviceType>quadro</DeviceType><DeviceSerial>00000-00004</DeviceSerial>\
         <Software>1034</Software><Data>\
         <DeviceDataItem><Name>settings</Name><Data>{}</Data></DeviceDataItem>\
         <DeviceDataItem><Name>flash</Name><Data>{}</Data></DeviceDataItem></Data></DeviceBackup>",
        report(data, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN),
        report(names, NAMES_REPORT_ID, NAMES_REPORT_LEN),
    );
    for input in [text, &xml] {
        if let Ok(backup) = target.windows_backup(input.as_bytes()) {
            let _ = backup.summary(&current);
        }
    }
}

fuzz_target!(|input: (&str, &[u8], &[u8], bool)| {
    let (text, settings, names, named) = input;
    check(text);
    check(&templated(text, settings, named.then_some(names)));
    meter(text, settings, names);
    farbwerk(text, settings, names);
    pump(text, settings, names);
    quadro(text, settings, names);
});
