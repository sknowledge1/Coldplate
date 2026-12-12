// Parts of this file are derived from aqdctl (https://github.com/detrophy/aqdctl,
// commit 7283d18), Copyright (C) 2026 detrophy, licensed GPL-3.0-or-later.

use std::fmt;
use std::str::FromStr;

use super::{CalibrationPoint, Chart, LedController, Page};
use crate::octo::{
    Effect, FieldLayout, LED_RECORD_LEN, LED_SOURCE_NONE, LedField, ParseValueError,
    format_decimal, parse_decimal,
};

pub(crate) const LED_RECORDS_OFFSET: usize = 0x05C;
const CONTROLLERS_ON_FIRST_STRIP: usize = 6;
const STRIP_LEDS: [i32; 2] = [90, 10];

const PAGES: usize = 0x009;
const DISPLAY_FLAGS: usize = 0x015;
const CHARTS: usize = 0x016;
const CALIBRATION_CORRECTIONS: usize = 0x031;
const CALIBRATION_RATES: usize = 0x045;
pub(crate) const STANDBY: usize = 0x28D;
pub(crate) const ALARM_ACTIONS: usize = 0x29A;
const ALARM_ENABLE: usize = 0x29B;
pub(crate) const SIGNAL_OUTPUT: usize = 0x2A6;

pub(crate) const PAGE_CHANGE_OFF: i32 = 61;
pub(crate) const USB_SPEC_LIMIT: i32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Alarm {
    Flow,
    Internal,
    External,
    WaterQuality,
}

impl Alarm {
    pub const ALL: [Self; 4] = [
        Self::Flow,
        Self::Internal,
        Self::External,
        Self::WaterQuality,
    ];

    fn bit(self) -> u8 {
        match self {
            Self::Flow => 0x01,
            Self::Internal => 0x02,
            Self::External => 0x04,
            Self::WaterQuality => 0x08,
        }
    }

    fn limit_offset(self) -> usize {
        match self {
            Self::Flow => 0x29E,
            Self::Internal => 0x2A0,
            Self::External => 0x2A2,
            Self::WaterQuality => 0x2A4,
        }
    }

    pub fn fires_below(self) -> bool {
        matches!(self, Self::Flow | Self::WaterQuality)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::Internal => "internal",
            Self::External => "external",
            Self::WaterQuality => "water-quality",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalOutput {
    SpeedSignal,
    FlowSignal,
    SpeedFromFlow,
    PowerSwitch,
    OnDuringAlarm,
    OffDuringAlarm,
}

impl SignalOutput {
    pub const ALL: [Self; 6] = [
        Self::SpeedSignal,
        Self::FlowSignal,
        Self::SpeedFromFlow,
        Self::PowerSwitch,
        Self::OnDuringAlarm,
        Self::OffDuringAlarm,
    ];

    pub fn from_code(code: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.code() == code)
    }

    pub fn code(self) -> i32 {
        self as i32
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::SpeedSignal => "speed-signal",
            Self::FlowSignal => "flow-signal",
            Self::SpeedFromFlow => "speed-from-flow",
            Self::PowerSwitch => "power-switch",
            Self::OnDuringAlarm => "on-during-alarm",
            Self::OffDuringAlarm => "off-during-alarm",
        }
    }

    pub fn can_cut_power(self) -> bool {
        matches!(
            self,
            Self::PowerSwitch | Self::OnDuringAlarm | Self::OffDuringAlarm
        )
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SpeedSignal => "puts out a fan speed signal",
            Self::FlowSignal => "puts out the signal of a high flow sensor",
            Self::SpeedFromFlow => {
                "puts out a fan speed signal made from the flow, 1000 rpm per 100 l/h"
            }
            Self::PowerSwitch => {
                "an alarm presses the computer's power button for 1 s, which can shut it down or \
                 suspend it, as its operating system decides"
            }
            Self::OnDuringAlarm => {
                "an alarm switches the output on while it lasts; what the computer then does \
                 depends on what is connected to it"
            }
            Self::OffDuringAlarm => {
                "the output is on only while there is no alarm, so an add-on that cuts the power \
                 when the signal goes away cuts it during every alarm"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    TemperatureUnit,
    FlowUnit,
    PageChange,
    Page(Page),
    Brightness,
    IdleBrightness,
    Rotate,
    Invert,
    AutoInvert,
    DeviceKeys,
    MenuLock,
    ChartSource(Chart),
    ChartInterval(Chart),

    UsbOverLimit,
    UsbCurrent,
    AquabusAddress,
    StandbyWhenUsbDisconnected,
    StandbyOnUsbSuspend,
    StandbyWithoutAquabus,
    StandbyAlarmsOff,
    StandbyDisplayOff,
    StandbyLedsOff,
    StandbyVolumeStops,

    InternalOffset,
    ExternalOffset,
    Coolant,
    Connector,
    CalibrationRate(CalibrationPoint),
    CalibrationCorrection(CalibrationPoint),
    WaterQualityFullAt,
    WaterQualityZeroAt,

    LedBrightness,
    LedStripsEnabled,
    Led(LedController, LedField),

    AlarmBuzzer,
    AlarmBlinkLed,
    AlarmStopSignal,
    Alarm(Alarm),
    AlarmLimit(Alarm),
    AlarmStartupDelay,
    SignalOutput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    U8(usize),
    U16(usize),
    I16(usize),
    Bit8 {
        offset: usize,
        mask: u8,
        inverted: bool,
    },
}

impl Layout {
    pub(crate) fn span(self) -> (usize, usize) {
        match self {
            Self::U8(offset) | Self::Bit8 { offset, .. } => (offset, 1),
            Self::U16(offset) | Self::I16(offset) => (offset, 2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number {
        decimals: u32,
        unit: &'static str,
        min: i32,
        max: i32,
        step: i32,
    },
    Switch,
    Choice {
        names: &'static [(i32, &'static str)],
        unit: &'static str,
    },
    PageChange,
    LedEffect,
    LedSource,
}

const TEMPERATURE_UNITS: &[(i32, &str)] = &[(0, "celsius"), (1, "fahrenheit")];
const FLOW_UNITS: &[(i32, &str)] = &[(0, "litres"), (2, "gallons")];
const BRIGHTNESS_LEVELS: &[(i32, &str)] = &[(0, "high"), (1, "medium"), (2, "low")];
const IDLE_BRIGHTNESS_LEVELS: &[(i32, &str)] =
    &[(0, "high"), (1, "medium"), (2, "low"), (3, "off")];
const CHART_SOURCES: &[(i32, &str)] = &[
    (0, "flow"),
    (1, "internal-temperature"),
    (2, "external-temperature"),
    (3, "conductivity"),
    (4, "water-quality"),
    (5, "power"),
    (6, "supply-voltage"),
];
pub const LED_SOURCES: &[(i32, &str)] = &[
    (LED_SOURCE_NONE, "none"),
    (0, "flow"),
    (1, "internal-temperature"),
    (2, "external-temperature"),
    (3, "conductivity"),
    (4, "water-quality"),
    (5, "power"),
];
// 0.5 s is stored as 1, not 5; the device's rule for other values is unknown.
const CHART_INTERVALS: &[(i32, &str)] = &[
    (1, "0.5"),
    (10, "1"),
    (50, "5"),
    (100, "10"),
    (300, "30"),
    (600, "60"),
    (3000, "300"),
    (6000, "600"),
];
const COOLANTS: &[(i32, &str)] = &[(0, "dp-ultra"), (1, "distilled-water")];
const CONNECTORS: &[(i32, &str)] = &[(0, "over-7mm"), (1, "under-7mm")];
const SIGNAL_OUTPUTS: &[(i32, &str)] = &[
    (0, "speed-signal"),
    (1, "flow-signal"),
    (2, "speed-from-flow"),
    (3, "power-switch"),
    (4, "on-during-alarm"),
    (5, "off-during-alarm"),
];

fn strip_of(controller: LedController) -> usize {
    usize::from(controller.index() >= CONTROLLERS_ON_FIRST_STRIP)
}

pub fn strip_leds(controller: LedController) -> i32 {
    STRIP_LEDS[strip_of(controller)]
}

pub(crate) fn led_record_offset(controller: LedController) -> usize {
    LED_RECORDS_OFFSET + LED_RECORD_LEN * controller.index()
}

const fn bit(offset: usize, mask: u8) -> Layout {
    Layout::Bit8 {
        offset,
        mask,
        inverted: false,
    }
}

impl Setting {
    pub(crate) fn layout(self) -> Layout {
        match self {
            Self::TemperatureUnit => Layout::U8(0x003),
            Self::FlowUnit => Layout::U8(0x004),
            Self::PageChange => Layout::U8(0x006),
            Self::Page(page) => {
                let index = page.index();
                bit(PAGES + 1 - index / 8, 1 << (index % 8))
            }
            Self::Brightness => Layout::U8(0x00F),
            Self::IdleBrightness => Layout::U8(0x010),
            Self::Rotate => bit(DISPLAY_FLAGS, 0x01),
            Self::Invert => bit(DISPLAY_FLAGS, 0x04),
            Self::AutoInvert => bit(DISPLAY_FLAGS, 0x08),
            Self::DeviceKeys => Layout::Bit8 {
                offset: DISPLAY_FLAGS,
                mask: 0x10,
                inverted: true,
            },
            Self::MenuLock => bit(DISPLAY_FLAGS, 0x20),
            Self::ChartSource(chart) => Layout::U16(CHARTS + 4 * chart.index()),
            Self::ChartInterval(chart) => Layout::U16(CHARTS + 4 * chart.index() + 2),

            Self::UsbOverLimit => Layout::U8(0x027),
            Self::UsbCurrent => Layout::U16(0x028),
            Self::AquabusAddress => Layout::U8(0x02A),
            Self::StandbyWhenUsbDisconnected => bit(STANDBY, 0x01),
            Self::StandbyOnUsbSuspend => bit(STANDBY, 0x02),
            Self::StandbyWithoutAquabus => bit(STANDBY, 0x04),
            Self::StandbyAlarmsOff => bit(STANDBY, 0x10),
            Self::StandbyDisplayOff => bit(STANDBY, 0x20),
            Self::StandbyLedsOff => bit(STANDBY, 0x40),
            Self::StandbyVolumeStops => bit(STANDBY, 0x80),

            Self::InternalOffset => Layout::I16(0x02B),
            Self::ExternalOffset => Layout::I16(0x02D),
            Self::Coolant => Layout::U8(0x02F),
            Self::Connector => Layout::U8(0x030),
            Self::CalibrationRate(point) => Layout::U16(CALIBRATION_RATES + 2 * point.index()),
            Self::CalibrationCorrection(point) => {
                Layout::I16(CALIBRATION_CORRECTIONS + 2 * point.index())
            }
            Self::WaterQualityFullAt => Layout::U16(0x292),
            Self::WaterQualityZeroAt => Layout::U16(0x294),

            Self::LedBrightness => Layout::U8(0x059),
            Self::LedStripsEnabled => Layout::Bit8 {
                offset: 0x05B,
                mask: 0x02,
                inverted: true,
            },
            Self::Led(controller, field) => {
                let base = led_record_offset(controller);
                match field.layout() {
                    FieldLayout::U8(at) => Layout::U8(base + at),
                    FieldLayout::U16(at) => Layout::U16(base + at),
                    FieldLayout::I16(at) => Layout::I16(base + at),
                }
            }

            Self::AlarmBuzzer => bit(ALARM_ACTIONS, 0x80),
            Self::AlarmBlinkLed => bit(ALARM_ACTIONS, 0x40),
            Self::AlarmStopSignal => bit(ALARM_ACTIONS, 0x20),
            Self::Alarm(alarm) => bit(ALARM_ENABLE, alarm.bit()),
            Self::AlarmLimit(alarm) => Layout::U16(alarm.limit_offset()),
            Self::AlarmStartupDelay => Layout::U8(0x29D),
            Self::SignalOutput => Layout::U8(SIGNAL_OUTPUT),
        }
    }

    pub fn kind(self) -> Kind {
        const fn number(decimals: u32, unit: &'static str, min: i32, max: i32) -> Kind {
            Kind::Number {
                decimals,
                unit,
                min,
                max,
                step: 1,
            }
        }
        const fn choice(names: &'static [(i32, &'static str)]) -> Kind {
            Kind::Choice { names, unit: "" }
        }

        match self {
            Self::TemperatureUnit => choice(TEMPERATURE_UNITS),
            Self::FlowUnit => choice(FLOW_UNITS),
            Self::PageChange => Kind::PageChange,
            Self::Brightness => choice(BRIGHTNESS_LEVELS),
            Self::IdleBrightness => choice(IDLE_BRIGHTNESS_LEVELS),
            Self::ChartSource(_) => choice(CHART_SOURCES),
            Self::ChartInterval(_) => Kind::Choice {
                names: CHART_INTERVALS,
                unit: "s",
            },
            Self::Coolant => choice(COOLANTS),
            Self::Connector => choice(CONNECTORS),
            Self::SignalOutput => choice(SIGNAL_OUTPUTS),

            Self::Page(_)
            | Self::Rotate
            | Self::Invert
            | Self::AutoInvert
            | Self::DeviceKeys
            | Self::MenuLock
            | Self::UsbOverLimit
            | Self::StandbyWhenUsbDisconnected
            | Self::StandbyOnUsbSuspend
            | Self::StandbyWithoutAquabus
            | Self::StandbyAlarmsOff
            | Self::StandbyDisplayOff
            | Self::StandbyLedsOff
            | Self::StandbyVolumeStops
            | Self::LedStripsEnabled
            | Self::AlarmBuzzer
            | Self::AlarmBlinkLed
            | Self::AlarmStopSignal
            | Self::Alarm(_) => Kind::Switch,

            Self::UsbCurrent => Kind::Number {
                decimals: 0,
                unit: "mA",
                min: USB_SPEC_LIMIT,
                max: 2000,
                step: 100,
            },
            Self::AquabusAddress => number(0, "", 58, 61),
            Self::InternalOffset | Self::ExternalOffset => number(2, "°C", -1500, 1500),
            Self::CalibrationRate(_) => number(1, "l/h", 0, 7500),
            Self::CalibrationCorrection(_) => number(2, "", -5000, 5000),
            Self::WaterQualityFullAt | Self::WaterQualityZeroAt => {
                number(1, "µS/cm", 1, i32::from(u16::MAX))
            }
            Self::LedBrightness => number(0, "", 0, 255),
            Self::Led(_, LedField::Effect) => Kind::LedEffect,
            Self::Led(_, LedField::Source) => Kind::LedSource,
            Self::Led(controller, field) => {
                let leds = strip_leds(controller);
                let (min, max) = match field {
                    LedField::Strip => (strip_of(controller) as i32, strip_of(controller) as i32),
                    LedField::FirstLed => (0, leds - 1),
                    LedField::LedCount => (1, leds),
                    _ => field.range(),
                };
                number(0, "", min, max)
            }
            Self::AlarmLimit(Alarm::Flow) => number(1, "l/h", 0, 10_000),
            Self::AlarmLimit(Alarm::Internal | Alarm::External) => number(2, "°C", 500, 10_000),
            Self::AlarmLimit(Alarm::WaterQuality) => number(2, "%", 500, 10_000),
            Self::AlarmStartupDelay => number(0, "s", 5, 100),
        }
    }

    pub fn unit(self) -> &'static str {
        match self.kind() {
            Kind::Number { unit, .. } | Kind::Choice { unit, .. } => unit,
            Kind::PageChange => "s",
            Kind::Switch | Kind::LedEffect | Kind::LedSource => "",
        }
    }

    pub fn accepts(self, raw: i32) -> bool {
        match self.kind() {
            Kind::Number { min, max, step, .. } => {
                (min..=max).contains(&raw) && (raw - min) % step == 0
            }
            Kind::Switch => raw == 0 || raw == 1,
            Kind::Choice { names, .. } => names.iter().any(|&(code, _)| code == raw),
            Kind::PageChange => (3..=60).contains(&raw) || raw == PAGE_CHANGE_OFF,
            Kind::LedEffect => {
                raw == 0 || u8::try_from(raw).ok().and_then(Effect::from_code).is_some()
            }
            Kind::LedSource => LED_SOURCES.iter().any(|&(code, _)| code == raw),
        }
    }

    pub fn format(self, raw: i32) -> String {
        match self.kind() {
            Kind::Number { decimals, .. } => format_decimal(raw, decimals),
            Kind::Switch => if raw != 0 { "on" } else { "off" }.to_string(),
            Kind::Choice { names, .. } => names
                .iter()
                .find(|&&(code, _)| code == raw)
                .map_or_else(|| raw.to_string(), |(_, name)| name.to_string()),
            Kind::PageChange if raw == PAGE_CHANGE_OFF => "off".to_string(),
            Kind::PageChange => raw.to_string(),
            Kind::LedEffect => u8::try_from(raw)
                .ok()
                .and_then(Effect::from_code)
                .map_or_else(
                    || {
                        if raw == 0 {
                            "none".to_string()
                        } else {
                            raw.to_string()
                        }
                    },
                    |effect| effect.key().to_string(),
                ),
            Kind::LedSource => LED_SOURCES
                .iter()
                .find(|&&(code, _)| code == raw)
                .map_or_else(|| raw.to_string(), |(_, name)| name.to_string()),
        }
    }

    pub fn parse(self, text: &str) -> Result<i32, ParseValueError> {
        let text = text.trim();
        let raw = match self.kind() {
            Kind::Number { decimals, .. } => parse_decimal(text, decimals)?,
            Kind::Switch => match text {
                "on" | "1" | "true" | "yes" => 1,
                "off" | "0" | "false" | "no" => 0,
                _ => return Err(ParseValueError::NotASwitch),
            },
            Kind::Choice { names, .. } => {
                names
                    .iter()
                    .find(|&&(_, name)| name == text)
                    .ok_or(ParseValueError::UnknownName)?
                    .0
            }
            Kind::PageChange if text == "off" => PAGE_CHANGE_OFF,
            Kind::PageChange => parse_decimal(text, 0)?,
            Kind::LedEffect => match text {
                "none" => 0,
                _ => i32::from(
                    Effect::from_key(text)
                        .ok_or(ParseValueError::UnknownName)?
                        .code(),
                ),
            },
            Kind::LedSource => {
                LED_SOURCES
                    .iter()
                    .find(|&&(_, name)| name == text)
                    .ok_or(ParseValueError::UnknownName)?
                    .0
            }
        };
        if self.accepts(raw) {
            Ok(raw)
        } else {
            Err(ParseValueError::OutOfRange)
        }
    }

    pub fn all() -> Vec<Self> {
        let mut all = vec![Self::TemperatureUnit, Self::FlowUnit, Self::PageChange];
        all.extend(Page::all().map(Self::Page));
        all.extend([
            Self::Brightness,
            Self::IdleBrightness,
            Self::Rotate,
            Self::Invert,
            Self::AutoInvert,
            Self::DeviceKeys,
            Self::MenuLock,
        ]);
        for chart in Chart::all() {
            all.extend([Self::ChartSource(chart), Self::ChartInterval(chart)]);
        }
        all.extend([
            Self::UsbOverLimit,
            Self::UsbCurrent,
            Self::AquabusAddress,
            Self::StandbyWhenUsbDisconnected,
            Self::StandbyOnUsbSuspend,
            Self::StandbyWithoutAquabus,
            Self::StandbyAlarmsOff,
            Self::StandbyDisplayOff,
            Self::StandbyLedsOff,
            Self::StandbyVolumeStops,
            Self::InternalOffset,
            Self::ExternalOffset,
            Self::Coolant,
            Self::Connector,
        ]);
        for point in CalibrationPoint::all() {
            all.extend([
                Self::CalibrationRate(point),
                Self::CalibrationCorrection(point),
            ]);
        }
        all.extend([
            Self::WaterQualityFullAt,
            Self::WaterQualityZeroAt,
            Self::LedBrightness,
            Self::LedStripsEnabled,
        ]);
        for controller in LedController::all() {
            all.extend(
                LedField::all()
                    .into_iter()
                    .map(|field| Self::Led(controller, field)),
            );
        }
        all.extend([
            Self::AlarmBuzzer,
            Self::AlarmBlinkLed,
            Self::AlarmStopSignal,
        ]);
        for alarm in Alarm::ALL {
            all.extend([Self::Alarm(alarm), Self::AlarmLimit(alarm)]);
        }
        all.extend([Self::AlarmStartupDelay, Self::SignalOutput]);
        all
    }
}

fn numbered(text: &str, prefix: &str) -> Option<usize> {
    let digits = text.strip_prefix(prefix)?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TemperatureUnit => f.write_str("display.temperature-unit"),
            Self::FlowUnit => f.write_str("display.flow-unit"),
            Self::PageChange => f.write_str("display.page-change"),
            Self::Page(page) => write!(f, "display.page{}", page.number()),
            Self::Brightness => f.write_str("display.brightness"),
            Self::IdleBrightness => f.write_str("display.idle-brightness"),
            Self::Rotate => f.write_str("display.rotate"),
            Self::Invert => f.write_str("display.invert"),
            Self::AutoInvert => f.write_str("display.auto-invert"),
            Self::DeviceKeys => f.write_str("display.keys"),
            Self::MenuLock => f.write_str("display.menu-lock"),
            Self::ChartSource(chart) => write!(f, "display.chart{}.source", chart.number()),
            Self::ChartInterval(chart) => write!(f, "display.chart{}.interval", chart.number()),
            Self::UsbOverLimit => f.write_str("system.usb-over-limit"),
            Self::UsbCurrent => f.write_str("system.usb-current"),
            Self::AquabusAddress => f.write_str("system.aquabus-address"),
            Self::StandbyWhenUsbDisconnected => f.write_str("system.standby.when-usb-disconnected"),
            Self::StandbyOnUsbSuspend => f.write_str("system.standby.on-usb-suspend"),
            Self::StandbyWithoutAquabus => f.write_str("system.standby.without-aquabus"),
            Self::StandbyAlarmsOff => f.write_str("system.in-standby.alarms-off"),
            Self::StandbyDisplayOff => f.write_str("system.in-standby.display-off"),
            Self::StandbyLedsOff => f.write_str("system.in-standby.leds-off"),
            Self::StandbyVolumeStops => f.write_str("system.in-standby.volume-stops"),
            Self::InternalOffset => f.write_str("sensor.internal.offset"),
            Self::ExternalOffset => f.write_str("sensor.external.offset"),
            Self::Coolant => f.write_str("flow.coolant"),
            Self::Connector => f.write_str("flow.connector"),
            Self::CalibrationRate(point) => write!(f, "flow.point{}.rate", point.number()),
            Self::CalibrationCorrection(point) => {
                write!(f, "flow.point{}.correction", point.number())
            }
            Self::WaterQualityFullAt => f.write_str("water-quality.full-at"),
            Self::WaterQualityZeroAt => f.write_str("water-quality.zero-at"),
            Self::LedBrightness => f.write_str("rgbpx.brightness"),
            Self::LedStripsEnabled => f.write_str("rgbpx.strips"),
            Self::Led(controller, field) => {
                write!(f, "rgbpx.led{}.", controller.number())?;
                field.write_name(f)
            }
            Self::AlarmBuzzer => f.write_str("alarm.buzzer"),
            Self::AlarmBlinkLed => f.write_str("alarm.blink-led"),
            Self::AlarmStopSignal => f.write_str("alarm.stop-signal"),
            Self::Alarm(alarm) => write!(f, "alarm.{}", alarm.key()),
            Self::AlarmLimit(alarm) => write!(f, "alarm.{}.limit", alarm.key()),
            Self::AlarmStartupDelay => f.write_str("alarm.startup-delay"),
            Self::SignalOutput => f.write_str("alarm.signal-output"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseSettingError(String);

impl fmt::Display for ParseSettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "there is no setting called {:?}", self.0)
    }
}

impl std::error::Error for ParseSettingError {}

impl FromStr for Setting {
    type Err = ParseSettingError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let alarm = |key: &str| Alarm::ALL.into_iter().find(|alarm| alarm.key() == key);
        let parts: Vec<&str> = text.split('.').collect();
        let setting = match parts.as_slice() {
            ["rgbpx", controller, field @ ..] if controller.starts_with("led") => {
                numbered(controller, "led")
                    .and_then(LedController::from_number)
                    .zip(LedField::parse(field))
                    .map(|(controller, field)| Self::Led(controller, field))
            }
            ["display", page] if numbered(page, "page").is_some() => numbered(page, "page")
                .and_then(Page::from_number)
                .map(Self::Page),
            ["display", chart, field] => numbered(chart, "chart")
                .and_then(Chart::from_number)
                .and_then(|chart| match *field {
                    "source" => Some(Self::ChartSource(chart)),
                    "interval" => Some(Self::ChartInterval(chart)),
                    _ => None,
                }),
            ["flow", point, field] => numbered(point, "point")
                .and_then(CalibrationPoint::from_number)
                .and_then(|point| match *field {
                    "rate" => Some(Self::CalibrationRate(point)),
                    "correction" => Some(Self::CalibrationCorrection(point)),
                    _ => None,
                }),
            ["alarm", key, "limit"] => alarm(key).map(Self::AlarmLimit),
            ["alarm", key] if alarm(key).is_some() => alarm(key).map(Self::Alarm),
            _ => Self::all()
                .into_iter()
                .find(|setting| !matches!(setting, Self::Led(..)) && setting.to_string() == text),
        };
        setting.ok_or_else(|| ParseSettingError(text.to_string()))
    }
}
