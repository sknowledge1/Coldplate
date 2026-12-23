use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{
    CHART_INTERVALS, CHART_SOURCES, DISPLAY_CHARTS, DISPLAY_PAGES, DisplayField, FLOW_UNITS,
    PAGE_TIME_OFF, PAGE_TIMES, Settings,
};
use slint::ModelRc;

use super::super::props::{choice_row, note_row, number_row, refusing, switch_row};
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
        DisplayField::Keys => tr("Enable device keys"),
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
        return switch_row(&field.name(), &name, raw != 0);
    }
    let codes = options(field);
    let Some(index) = codes.iter().position(|code| *code == raw) else {
        return note_row(&trf("{0}: {1}", &[&name, &value(field, raw)]));
    };
    let words: Vec<_> = codes.iter().map(|code| value(field, *code)).collect();
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    choice_row(&field.name(), &name, &words, index)
}

pub(super) fn change(draft: &Settings, key: &str, entered: &str) -> Result<Settings, String> {
    let number = entered
        .parse::<i32>()
        .map_err(|_| tr("Read the D5 NEXT settings again."))?;
    if key == CYCLE {
        let seconds = if number == 0 {
            PAGE_TIME_OFF
        } else {
            *PAGE_TIMES.end()
        };
        return draft.with_display(DisplayField::PageTime, seconds);
    }
    let field = DisplayField::named(key)?;
    let codes = options(field);
    let raw = if codes.is_empty() {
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
    let mut fields = vec![
        row(settings, DisplayField::Brightness),
        row(settings, DisplayField::IdleBrightness),
    ];
    let seconds = DisplayField::PageTime.get(settings);
    if DisplayField::PageTime.accepts(seconds) {
        let cycles = seconds != PAGE_TIME_OFF;
        fields.push(switch_row(CYCLE, &tr("Change pages automatically"), cycles));
        if cycles {
            fields.push(refusing(number_row(
                &DisplayField::PageTime.name(),
                &tr("Time per page (s)"),
                f64::from(seconds),
                1,
                0,
                (f64::from(*PAGE_TIMES.start()), f64::from(*PAGE_TIMES.end())),
            )));
        }
    } else {
        fields.push(note_row(&trf(
            "{0}: {1}",
            &[
                &label(DisplayField::PageTime),
                &value(DisplayField::PageTime, seconds),
            ],
        )));
    }
    fields.push(row(settings, DisplayField::Rotate));
    if DisplayField::AutoInvert.get(settings) == 0 {
        fields.push(row(settings, DisplayField::Invert));
    }
    fields.extend(
        [
            DisplayField::AutoInvert,
            DisplayField::Keys,
            DisplayField::Touch,
            DisplayField::TemperatureUnit,
            DisplayField::FlowUnit,
        ]
        .map(|field| row(settings, field)),
    );
    let charts: Vec<_> = (1..=DISPLAY_CHARTS)
        .map(|chart| MeterChart {
            page: row(settings, chart_page(chart)),
            source: row(settings, DisplayField::ChartSource(chart)),
            interval: row(settings, DisplayField::ChartInterval(chart)),
        })
        .collect();
    let pages: Vec<_> = (1..=DISPLAY_PAGES)
        .map(DisplayField::Page)
        .filter(|page| (1..=DISPLAY_CHARTS).all(|chart| chart_page(chart) != *page))
        .map(|page| row(settings, page))
        .collect();
    D5Display {
        fields: ModelRc::from(fields.as_slice()),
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
