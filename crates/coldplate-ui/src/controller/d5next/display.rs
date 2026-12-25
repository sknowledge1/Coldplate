use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{
    CHART_INTERVALS, CHART_SOURCES, DISPLAY_CHARTS, DISPLAY_PAGES, DisplayField, FLOW_UNITS,
    PAGE_TIME_OFF, PAGE_TIMES, Settings,
};
use slint::ModelRc;

use super::super::props::{note_row, number_row, picker_row, refusing, switch_row};
use crate::{D5Display, MeterChart, PropRow};

const CYCLE: &str = "cycle";
const FIRST_CHART_PAGE: u8 = 12;

fn chart_page(chart: u8) -> DisplayField {
    DisplayField::Page(FIRST_CHART_PAGE + chart - 1)
}

fn page_label(number: u8) -> String {
    match number {
        1 => tr("Device information"),
        2 => tr("Pump speed and flow"),
        3 => tr("Pump power"),
        4 => tr("Pump speed and coolant temperature"),
        5 => tr("Fan power and speed"),
        6 => tr("Fan voltage and power"),
        7 => tr("Fan speed and coolant temperature"),
        8 => tr("Pump speed and fan speed"),
        9 => tr("Pump power and fan power"),
        10 => tr("Pump output and fan output"),
        11 => tr("Flow and coolant temperature"),
        16 => tr("Fan summary"),
        17 => tr("Pump summary"),
        number => trf("Chart {0}", &[&(number + 1 - FIRST_CHART_PAGE)]),
    }
}

pub(super) fn label(field: DisplayField) -> String {
    match field {
        DisplayField::TemperatureUnit => tr("Temperature"),
        DisplayField::FlowUnit => tr("Flow"),
        DisplayField::Brightness => tr("Brightness"),
        DisplayField::IdleBrightness => tr("Idle brightness"),
        DisplayField::PageTime => tr("Time per page"),
        DisplayField::Rotate => tr("Rotate 180°"),
        DisplayField::Invert => tr("Invert colours"),
        DisplayField::AutoInvert => tr("Alternate normal and inverted colours"),
        DisplayField::Keys => tr("Disable device keys"),
        DisplayField::Touch => tr("Use the touch controls"),
        DisplayField::Page(number) => page_label(number),
        DisplayField::ChartSource(chart) => trf("Chart {0} source", &[&chart]),
        DisplayField::ChartInterval(chart) => trf("Chart {0} interval", &[&chart]),
    }
}

fn source(code: i32) -> Option<String> {
    Some(match code {
        0 => tr("Coolant temperature"),
        1 => tr("Flow"),
        2 => tr("Fan output"),
        3 => tr("Fan voltage"),
        4 => tr("Fan current"),
        5 => tr("Fan power"),
        6 => tr("Fan speed"),
        7 => tr("Fan controller"),
        8 => tr("Pump output"),
        9 => tr("Pump voltage"),
        10 => tr("Pump current"),
        11 => tr("Pump power"),
        12 => tr("Pump speed"),
        13 => tr("Pump controller"),
        14 => tr("12 V supply"),
        15 => tr("5 V supply"),
        _ => return None,
    })
}

pub(super) fn value(field: DisplayField, raw: i32) -> String {
    let known = match (field, raw) {
        (DisplayField::Keys, 0) => Some(tr("On")),
        (DisplayField::Keys, 1) => Some(tr("Off")),
        (DisplayField::TemperatureUnit, 0) => Some("°C".into()),
        (DisplayField::TemperatureUnit, 1) => Some("°F".into()),
        (DisplayField::FlowUnit, 0) => Some(tr("Litres")),
        (DisplayField::FlowUnit, 2) => Some(tr("US gallons")),
        (DisplayField::FlowUnit, 4) => Some(tr("Imperial gallons")),
        (DisplayField::Brightness | DisplayField::IdleBrightness, 0) => Some(tr("High")),
        (DisplayField::Brightness | DisplayField::IdleBrightness, 1) => Some(tr("Medium")),
        (DisplayField::Brightness | DisplayField::IdleBrightness, 2) => Some(tr("Low")),
        (DisplayField::IdleBrightness, 3) | (DisplayField::PageTime, PAGE_TIME_OFF) => {
            Some(tr("Off"))
        }
        (DisplayField::PageTime, seconds) if field.accepts(seconds) => {
            Some(trf("{0} s", &[&seconds]))
        }
        (DisplayField::ChartInterval(_), 1) => Some(trf("{0} s", &[&"0.5"])),
        (DisplayField::ChartInterval(_), tenths) if field.accepts(tenths) => {
            Some(trf("{0} s", &[&(tenths / 10)]))
        }
        (DisplayField::ChartSource(_), code) => source(code),
        (_, 0) if field.switch() => Some(tr("Off")),
        (_, 1) if field.switch() => Some(tr("On")),
        _ => None,
    };
    known.unwrap_or_else(|| trf("Unknown value {0}", &[&raw]))
}

fn options(field: DisplayField) -> Vec<i32> {
    match field {
        DisplayField::TemperatureUnit => vec![0, 1],
        DisplayField::FlowUnit => FLOW_UNITS.to_vec(),
        DisplayField::Brightness => vec![0, 1, 2],
        DisplayField::IdleBrightness => vec![0, 1, 2, 3],
        DisplayField::ChartSource(_) => (0..CHART_SOURCES).collect(),
        DisplayField::ChartInterval(_) => CHART_INTERVALS.to_vec(),
        _ => Vec::new(),
    }
}

fn row(settings: &Settings, field: DisplayField) -> PropRow {
    let raw = field.get(settings);
    let name = label(field);
    if field.switch() {
        let on = (raw != 0) != (field == DisplayField::Keys);
        return switch_row(&field.name(), &name, on);
    }
    let codes = options(field);
    let Some(index) = codes.iter().position(|code| *code == raw) else {
        return note_row(&trf("{0}: {1}", &[&name, &value(field, raw)]));
    };
    let words: Vec<_> = codes.iter().map(|code| value(field, *code)).collect();
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    picker_row(&field.name(), &name, &words, index)
}

pub(super) fn change(draft: &Settings, key: &str, entered: &str) -> Result<Settings, String> {
    let number = entered
        .parse::<i32>()
        .map_err(|_| tr("Read the D5 NEXT settings again."))?;
    if key == CYCLE {
        let seconds = if number == 0 {
            *PAGE_TIMES.end()
        } else {
            PAGE_TIME_OFF
        };
        return draft.with_display(DisplayField::PageTime, seconds);
    }
    let field = DisplayField::named(key)?;
    let codes = options(field);
    let raw = if field == DisplayField::Keys {
        i32::from(number == 0)
    } else if codes.is_empty() {
        number
    } else {
        let chosen = usize::try_from(number)
            .ok()
            .and_then(|index| codes.get(index));
        *chosen.ok_or_else(|| tr("Read the D5 NEXT settings again."))?
    };
    draft.with_display(field, raw)
}

pub(super) fn rows(settings: &Settings) -> D5Display {
    let seconds = DisplayField::PageTime.get(settings);
    let page_time = if DisplayField::PageTime.accepts(seconds) {
        refusing(number_row(
            &DisplayField::PageTime.name(),
            &label(DisplayField::PageTime),
            f64::from(seconds.min(*PAGE_TIMES.end())),
            1,
            0,
            (f64::from(*PAGE_TIMES.start()), f64::from(*PAGE_TIMES.end())),
        ))
    } else {
        note_row(&trf(
            "{0}: {1}",
            &[
                &label(DisplayField::PageTime),
                &value(DisplayField::PageTime, seconds),
            ],
        ))
    };
    let rows = |fields: &[DisplayField]| {
        let rows: Vec<_> = fields.iter().map(|field| row(settings, *field)).collect();
        ModelRc::from(rows.as_slice())
    };
    let charts: Vec<_> = (1..=DISPLAY_CHARTS)
        .map(|chart| MeterChart {
            page: row(settings, chart_page(chart)),
            source: row(settings, DisplayField::ChartSource(chart)),
            interval: row(settings, DisplayField::ChartInterval(chart)),
        })
        .collect();
    let pages: Vec<_> = (1..=DISPLAY_PAGES)
        .map(|page| row(settings, DisplayField::Page(page)))
        .collect();
    D5Display {
        brightness: rows(&[DisplayField::Brightness, DisplayField::IdleBrightness]),
        page_time,
        cycle: switch_row(
            CYCLE,
            &tr("Disable automatic page change"),
            seconds == PAGE_TIME_OFF,
        ),
        switches: rows(&[
            DisplayField::Rotate,
            DisplayField::Invert,
            DisplayField::AutoInvert,
            DisplayField::Keys,
            DisplayField::Touch,
        ]),
        invert: DisplayField::Invert.name().into(),
        inverts_itself: DisplayField::AutoInvert.get(settings) != 0,
        units: rows(&[DisplayField::TemperatureUnit, DisplayField::FlowUnit]),
        pages: ModelRc::from(pages.as_slice()),
        charts: ModelRc::from(charts.as_slice()),
    }
}

pub(super) fn caution(before: &Settings, after: &Settings) -> String {
    let off = |field: DisplayField| field.get(before) != 0 && field.get(after) == 0;
    if off(DisplayField::Keys) {
        tr("This turns off the keys on the pump. You can turn them on again here over USB.")
    } else {
        String::new()
    }
}
