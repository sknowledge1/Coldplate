use std::rc::Rc;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::highflow::{Chart, Kind, NameSlot, Names, Page, Setting, Settings};
use slint::{ModelRc, VecModel};

use super::super::props::{
    choice_row, note_row, number_row, refusing, same, splice_props, switch_row, sync_rows,
};
use crate::{FlowSetup, MeterChart, PropRow};

#[derive(Default)]
pub(super) struct Lists {
    fields: Rc<VecModel<PropRow>>,
    charts: Rc<VecModel<MeterChart>>,
}

fn page_label(page: Page, names: Option<&Names>) -> String {
    let name = match page.number() {
        1 => tr("Logo"),
        2 => tr("Flow"),
        3 => tr("Coolant temperature"),
        4 => tr("External temperature"),
        5 => tr("Conductivity"),
        6 => tr("Water quality"),
        7 => tr("Volume"),
        8 => tr("Dissipated power"),
        9 => tr("Flow and coolant temperature"),
        10 => tr("Conductivity and water quality"),
        11 => tr("Both temperatures"),
        12 => tr("Flow and volume"),
        number => trf("Chart {0}", &[&(number - 12)]),
    };
    let slot = match page.number() {
        2 => NameSlot::Flow,
        3 => NameSlot::Internal,
        4 => NameSlot::External,
        5 => NameSlot::Conductivity,
        6 => NameSlot::WaterQuality,
        7 => NameSlot::Volume,
        8 => NameSlot::Power,
        _ => return name,
    };
    super::names::named(names, slot, &name)
}

pub(super) fn label(setting: Setting, names: Option<&Names>) -> String {
    match setting {
        Setting::TemperatureUnit => tr("Temperature"),
        Setting::FlowUnit => tr("Flow and volume"),
        Setting::Brightness => tr("Brightness"),
        Setting::IdleBrightness => tr("Idle brightness"),
        Setting::PageChange => tr("Time per page"),
        Setting::Page(p) => page_label(p, names),
        Setting::Rotate => tr("Rotate 180°"),
        Setting::Invert => tr("Invert colours"),
        Setting::AutoInvert => tr("Alternate normal and inverted colours"),
        Setting::DeviceKeys => tr("Enable device keys"),
        Setting::MenuLock => tr("Lock device menu"),
        Setting::ChartSource(n) => trf("Chart {0} source", &[&n.number()]),
        Setting::ChartInterval(n) => trf("Chart {0} interval", &[&n.number()]),
        _ => setting.to_string(),
    }
}

pub(super) fn value(setting: Setting, raw: i32, names: Option<&Names>) -> String {
    match (setting, raw) {
        (Setting::TemperatureUnit, 0) => "°C".into(),
        (Setting::TemperatureUnit, 1) => "°F".into(),
        (Setting::FlowUnit, 0) => tr("Litres"),
        (Setting::FlowUnit, 2) => tr("US gallons"),
        (Setting::Brightness | Setting::IdleBrightness, 0) => tr("High"),
        (Setting::Brightness | Setting::IdleBrightness, 1) => tr("Medium"),
        (Setting::Brightness | Setting::IdleBrightness, 2) => tr("Low"),
        (Setting::IdleBrightness, 3) | (Setting::PageChange, 61) => tr("Off"),
        (Setting::PageChange | Setting::ChartInterval(_), _) if setting.accepts(raw) => {
            trf("{0} s", &[&setting.format(raw)])
        }
        (Setting::ChartSource(_), 0..=5) => super::names::source(names, raw),
        (Setting::ChartSource(_), 6) => tr("Supply voltage"),
        (_, 0) if setting.kind() == Kind::Switch => tr("Off"),
        (_, 1) if setting.kind() == Kind::Switch => tr("On"),
        _ => trf("Unknown value {0}", &[&raw]),
    }
}

fn field(settings: &Settings, setting: Setting, saved: Option<&Names>) -> PropRow {
    let raw = settings.get(setting);
    let name = label(setting, saved);
    let key = setting.to_string();
    if let Kind::Choice { names, .. } = setting.kind() {
        let Some(index) = names.iter().position(|(code, _)| *code == raw) else {
            return note_row(&trf("{0}: {1}", &[&name, &value(setting, raw, saved)]));
        };
        let options: Vec<_> = names
            .iter()
            .map(|(code, _)| value(setting, *code, saved))
            .collect();
        let labels: Vec<_> = options.iter().map(String::as_str).collect();
        choice_row(&key, &name, &labels, index)
    } else {
        switch_row(&key, &name, raw != 0)
    }
}

pub(super) fn edit(key: &str, choice: i32) -> Option<(Setting, i32)> {
    if key == "cycle" {
        return Some((
            Setting::PageChange,
            match choice {
                0 => 61,
                1 => 60,
                _ => return None,
            },
        ));
    }
    let setting = key.parse::<Setting>().ok()?;
    let raw = match setting.kind() {
        Kind::Choice { names, .. } => names.get(choice as usize)?.0,
        _ => choice,
    };
    Some((setting, raw))
}

pub(super) fn show(
    setup: &mut FlowSetup,
    lists: &Lists,
    before: &Settings,
    settings: &Settings,
    names: Option<&Names>,
) {
    let mut fields: Vec<_> = [
        Setting::TemperatureUnit,
        Setting::FlowUnit,
        Setting::Brightness,
        Setting::IdleBrightness,
        Setting::Rotate,
        Setting::Invert,
        Setting::AutoInvert,
        Setting::DeviceKeys,
        Setting::MenuLock,
    ]
    .map(|setting| field(settings, setting, names))
    .into();
    let seconds = settings.get(Setting::PageChange);
    if Setting::PageChange.accepts(seconds) {
        fields.push(switch_row(
            "cycle",
            &tr("Change pages automatically"),
            seconds != 61,
        ));
        if seconds != 61 {
            fields.push(refusing(number_row(
                "display.page-change",
                &tr("Time per page (s)"),
                f64::from(seconds),
                1,
                0,
                (3.0, 60.0),
            )));
        }
    } else {
        fields.push(note_row(&trf(
            "{0}: {1}",
            &[
                &label(Setting::PageChange, names),
                &value(Setting::PageChange, seconds, names),
            ],
        )));
    }
    let pages: Vec<_> = Page::all()
        .take(12)
        .map(|p| field(settings, Setting::Page(p), names))
        .collect();
    let charts: Vec<_> = Chart::all()
        .zip(Page::all().skip(12))
        .map(|(chart, page)| MeterChart {
            page: field(settings, Setting::Page(page), names),
            source: field(settings, Setting::ChartSource(chart), names),
            interval: field(settings, Setting::ChartInterval(chart), names),
        })
        .collect();
    splice_props(&lists.fields, fields);
    sync_rows(&lists.charts, charts, |a, b| {
        same(&a.page, &b.page) && same(&a.source, &b.source) && same(&a.interval, &b.interval)
    });
    setup.fields = lists.fields.clone().into();
    setup.pages = ModelRc::from(pages.as_slice());
    setup.charts = lists.charts.clone().into();
    setup.lock_change = (before.get(Setting::DeviceKeys) != 0
        && settings.get(Setting::DeviceKeys) == 0)
        || (before.get(Setting::MenuLock) == 0 && settings.get(Setting::MenuLock) != 0);
}
