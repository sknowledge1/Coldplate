#![no_main]

use coldplate_proto::checksum::seal_report;
use coldplate_proto::octo::{
    Backup, NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    Settings,
};
use libfuzzer_sys::fuzz_target;

fn framed(body: &[u8], id: u8, len: usize, head: &[u8]) -> Vec<u8> {
    let mut report = vec![0; len];
    report[0] = id;
    report[1..=head.len()].copy_from_slice(head);
    let start = head.len() + 1;
    let taken = body.len().min(len - 2 - start);
    report[start..start + taken].copy_from_slice(&body[..taken]);
    seal_report(&mut report);
    report
}

fn check(text: &str) {
    match Backup::from_xml(text) {
        Ok(backup) => {
            let _ = backup.made_with_text();
            let _ = Backup::from_xml(&backup.to_xml());
        }
        Err(error) => {
            let _ = error.to_string();
        }
    }
}

fuzz_target!(|input: (&str, &[u8], &[u8], u16, bool)| {
    let (text, settings, names, firmware, named) = input;
    check(text);

    let report = framed(
        settings,
        SETTINGS_REPORT_ID,
        SETTINGS_REPORT_LEN,
        &2u16.to_be_bytes(),
    );
    let Ok(settings) = Settings::from_report(&report) else {
        return;
    };
    let names = named
        .then(|| Names::from_report(&framed(names, NAMES_REPORT_ID, NAMES_REPORT_LEN, &[])).ok())
        .flatten();
    let backup = Backup {
        serial: text.to_string(),
        firmware,
        time: text.to_string(),
        title: String::new(),
        comment: text.to_string(),
        made_with: text.to_string(),
        settings,
        names,
    };
    let xml = backup.to_xml();
    check(&xml);
    check(&xml.replacen("<Title></Title>", &format!("<Title>{text}</Title>"), 1));
});
