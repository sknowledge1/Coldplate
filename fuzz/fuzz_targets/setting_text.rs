#![no_main]

use coldplate_ipc::{hex, play};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::{aquaero, farbwerk360, highflow, octo, quadro};
use libfuzzer_sys::fuzz_target;

fn blank(id: u8, len: usize) -> Vec<u8> {
    let mut report = vec![0; len];
    report[0] = id;
    seal_report(&mut report);
    report
}

fn pick<T: Copy>(all: &[T], seed: usize) -> Option<T> {
    (!all.is_empty()).then(|| all[seed % all.len()])
}

fuzz_target!(|text: &str| {
    let (name, value) = text.split_once('=').unwrap_or((text, text));
    let seed = text.bytes().fold(0usize, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(usize::from(byte))
    });

    let octo_settings = octo::Setting::all();
    for setting in name
        .parse::<octo::Setting>()
        .ok()
        .into_iter()
        .chain(pick(&octo_settings, seed))
    {
        if let Ok(raw) = setting.parse(value) {
            let _ = setting.parse(&setting.format(raw));
        }
    }
    let quadro_settings = quadro::Setting::all();
    for setting in name
        .parse::<quadro::Setting>()
        .ok()
        .into_iter()
        .chain(pick(&quadro_settings, seed))
    {
        if let Ok(raw) = setting.parse(value) {
            let _ = setting.parse(&setting.format(raw));
        }
    }
    let highflow_settings = highflow::Setting::all();
    for setting in name
        .parse::<highflow::Setting>()
        .ok()
        .into_iter()
        .chain(pick(&highflow_settings, seed))
    {
        if let Ok(raw) = setting.parse(value) {
            let _ = setting.parse(&setting.format(raw));
        }
    }
    let farbwerk_settings = farbwerk360::Setting::all();
    for setting in name
        .parse::<farbwerk360::Setting>()
        .ok()
        .into_iter()
        .chain(pick(&farbwerk_settings, seed))
    {
        if let Ok(raw) = setting.parse(value) {
            let _ = setting.parse(&setting.format(raw));
        }
    }

    if let Ok(slot) = name.parse::<octo::NameSlot>()
        && let Ok(mut names) =
            octo::Names::from_report(&blank(octo::NAMES_REPORT_ID, octo::NAMES_REPORT_LEN))
        && names.set(slot, value).is_ok()
    {
        let _ = names.get(slot);
    }
    if let Ok(slot) = name.parse::<quadro::NameSlot>()
        && let Ok(mut names) =
            quadro::Names::from_report(&blank(quadro::NAMES_REPORT_ID, quadro::NAMES_REPORT_LEN))
        && names.set(slot, value).is_ok()
    {
        let _ = names.get(slot);
    }
    if let Ok(slot) = name.parse::<highflow::NameSlot>()
        && let Ok(mut names) = highflow::Names::from_report(&blank(
            highflow::NAMES_REPORT_ID,
            highflow::NAMES_REPORT_LEN,
        ))
        && names.set(slot, value).is_ok()
    {
        let _ = names.get(slot);
    }

    let _ = coldplate_proto::d5next::parse_offset(value);
    let _ = coldplate_proto::d5next::parse_alarm_limit(value);
    let _ = coldplate_proto::d5next::FanField::named(value);
    let _ = coldplate_proto::d5next::FanField::Power.parse(value);
    let _ = coldplate_proto::d5next::FanField::Minimum
        .parse_on(coldplate_proto::d5next::Channel::Pump, value);
    let _ = aquaero::OutputMode::from_key(text);
    let _ = octo::Effect::from_key(text);
    let _ = hex::decode(text);
    let _ = play::is_id(text);
    if let Some(seconds) = play::duration_of(text) {
        let _ = play::duration_text(seconds);
    }
});
