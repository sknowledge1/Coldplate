use std::cmp::Reverse;
use std::fmt;
use std::str::FromStr;

use super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, TemperatureSensor};
use crate::checksum::{report_checksum_is_valid, seal_report};
use crate::octo::{self, Effect, brightness_byte, format_decimal, parse_decimal};

pub const CONTROLLER_COUNT: usize = 20;
pub const STRIP_COUNT: usize = 4;
pub const PARAMETER_COUNT: usize = 9;
pub const PALETTE_COLOURS: usize = 6;
pub const PARAMETER_LIMIT: i32 = 100;
pub const FIRST_LED_LIMIT: i32 = STRIP_LEDS - CONTROLLER_LEDS;

pub const STRIP_LEDS: i32 = 90;
pub const CONTROLLER_LEDS: i32 = 15;

const STRUCTURE_VERSION: u16 = 1;
const STRUCTURE_VERSION_OFFSET: usize = 0x01;
const TEMPERATURE_OFFSETS_OFFSET: usize = 0x08;
const BRIGHTNESS_OFFSET: usize = 16;
const RECORDS_OFFSET: usize = 19;
const RECORD_LEN: usize = 70;
const ON_AT: usize = 0;
const EFFECT_AT: usize = 1;
const SOURCE_FLAGS_AT: usize = 4;
const FLAGS_AT: usize = 5;
const SOURCE_AT: usize = 6;
const NO_SOURCE: [u8; 2] = [0xFF; 2];
const PARAMETERS_AT: usize = 22;
const PALETTE_AT: usize = 46;
const ROUTES_OFFSET: usize = 1419;
const ROUTE_LEN: usize = 3;
const ROUTES_END: usize = ROUTES_OFFSET + ROUTE_LEN * CONTROLLER_COUNT;
const ASSIGNMENTS_END: usize = 0x642;

pub const EFFECTS: [Effect; 16] = [
    Effect::SingleColour,
    Effect::Breathing,
    Effect::RotatingRainbow,
    Effect::Blinking,
    Effect::ColourChange,
    Effect::Sequence,
    Effect::Scanner,
    Effect::Laser,
    Effect::Wave,
    Effect::ColourSequence,
    Effect::ColourShift,
    Effect::Flame,
    Effect::Rain,
    Effect::Snowfall,
    Effect::Stardust,
    Effect::SwipingRainbow,
];

fn effect_of(raw: i32) -> Option<Effect> {
    let code = u8::try_from(raw).ok()?;
    EFFECTS.into_iter().find(|effect| effect.code() == code)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Controller(u8);

impl Controller {
    pub fn new(index: usize) -> Option<Self> {
        (index < CONTROLLER_COUNT).then_some(Self(index as u8))
    }

    pub fn from_number(number: usize) -> Option<Self> {
        number.checked_sub(1).and_then(Self::new)
    }

    pub fn index(self) -> usize {
        usize::from(self.0)
    }

    pub fn number(self) -> usize {
        self.index() + 1
    }

    pub fn all() -> impl Iterator<Item = Self> {
        (0..CONTROLLER_COUNT).map(|index| Self(index as u8))
    }

    fn record(self) -> usize {
        RECORDS_OFFSET + RECORD_LEN * self.index()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedField {
    Strip,
    FirstLed,
    Effect,
    Flags,
    Parameter(u8),
    Colour(u8),
    Intensity(u8),
}

impl LedField {
    fn all() -> Vec<Self> {
        let mut all = vec![Self::Strip, Self::FirstLed, Self::Effect, Self::Flags];
        all.extend((0..PARAMETER_COUNT as u8).map(Self::Parameter));
        for colour in 0..PALETTE_COLOURS as u8 {
            all.extend([Self::Colour(colour), Self::Intensity(colour)]);
        }
        all
    }

    fn in_record(self) -> Option<Bytes> {
        Some(match self {
            Self::Strip | Self::FirstLed => return None,
            Self::Effect => Bytes::U8(EFFECT_AT),
            Self::Flags => Bytes::U8(FLAGS_AT),
            Self::Parameter(index) => Bytes::U16(PARAMETERS_AT + 2 * usize::from(index)),
            Self::Colour(colour) => Bytes::Grb(PALETTE_AT + 4 * usize::from(colour) + 1),
            Self::Intensity(colour) => Bytes::U8(PALETTE_AT + 4 * usize::from(colour)),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bytes {
    U8(usize),
    U16(usize),
    I16(usize),
    Grb(usize),
}

impl Bytes {
    fn at(self, base: usize) -> Self {
        match self {
            Self::U8(at) => Self::U8(base + at),
            Self::U16(at) => Self::U16(base + at),
            Self::I16(at) => Self::I16(base + at),
            Self::Grb(at) => Self::Grb(base + at),
        }
    }

    fn span(self) -> (usize, usize) {
        match self {
            Self::U8(at) => (at, 1),
            Self::U16(at) | Self::I16(at) => (at, 2),
            Self::Grb(at) => (at, 3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    TemperatureOffset(TemperatureSensor),
    Brightness,
    Led(Controller, LedField),
}

impl Setting {
    fn bytes(self) -> Option<Bytes> {
        match self {
            Self::TemperatureOffset(sensor) => {
                Some(Bytes::I16(TEMPERATURE_OFFSETS_OFFSET + 2 * sensor.index()))
            }
            Self::Brightness => Some(Bytes::U8(BRIGHTNESS_OFFSET)),
            Self::Led(controller, field) => {
                field.in_record().map(|bytes| bytes.at(controller.record()))
            }
        }
    }

    pub fn range(self) -> (i32, i32) {
        match self {
            Self::TemperatureOffset(_) => (-1_500, 1_500),
            Self::Brightness => (0, 255),
            Self::Led(_, field) => match field {
                LedField::Strip => (0, STRIP_COUNT as i32 - 1),
                LedField::FirstLed => (0, FIRST_LED_LIMIT),
                LedField::Effect | LedField::Flags | LedField::Intensity(_) => (0, 255),
                LedField::Parameter(_) => (0, PARAMETER_LIMIT),
                LedField::Colour(_) => (0, 0xFF_FFFF),
            },
        }
    }

    pub fn accepts(self, raw: i32) -> bool {
        let (low, high) = self.range();
        match self {
            Self::Led(_, LedField::Effect) => effect_of(raw).is_some(),
            _ => (low..=high).contains(&raw),
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::TemperatureOffset(_) => "°C",
            Self::Brightness => "%",
            Self::Led(..) => "",
        }
    }

    pub fn format(self, raw: i32) -> String {
        match self {
            Self::TemperatureOffset(_) => format_decimal(raw, 2),
            Self::Brightness => ((raw * 100 + 127) / 255).to_string(),
            Self::Led(_, LedField::Effect) => match effect_of(raw) {
                _ if raw == 0 => "none".to_string(),
                Some(effect) => effect.key().to_string(),
                None => raw.to_string(),
            },
            Self::Led(_, LedField::Colour(_)) => format!("#{raw:06x}"),
            Self::Led(..) => raw.to_string(),
        }
    }

    pub fn parse(self, text: &str) -> Result<i32, ParseValueError> {
        let text = text.trim();
        let raw = match self {
            Self::TemperatureOffset(_) => {
                parse_decimal(text, 2).map_err(ParseValueError::Offset)?
            }
            Self::Brightness => {
                let percent = whole_number(text)?;
                if !(0..=100).contains(&percent) {
                    return Err(ParseValueError::OutOfRange);
                }
                brightness_byte(f64::from(percent))
            }
            Self::Led(_, LedField::Effect) => {
                let effect = Effect::from_key(text).ok_or(ParseValueError::UnknownName)?;
                i32::from(effect.code())
            }
            Self::Led(_, LedField::Colour(_)) => {
                let digits = text.strip_prefix('#').unwrap_or(text);
                if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(ParseValueError::NotAColour);
                }
                i32::from_str_radix(digits, 16).map_err(|_| ParseValueError::NotAColour)?
            }
            Self::Led(..) => whole_number(text)?,
        };
        if self.accepts(raw) {
            Ok(raw)
        } else if matches!(self, Self::Led(_, LedField::Effect)) {
            Err(ParseValueError::UnknownName)
        } else {
            Err(ParseValueError::OutOfRange)
        }
    }

    pub fn all() -> Vec<Self> {
        let mut all: Vec<_> = TemperatureSensor::all()
            .map(Self::TemperatureOffset)
            .collect();
        all.push(Self::Brightness);
        for controller in Controller::all() {
            all.extend(
                LedField::all()
                    .into_iter()
                    .map(|field| Self::Led(controller, field)),
            );
        }
        all
    }
}

fn whole_number(text: &str) -> Result<i32, ParseValueError> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ParseValueError::NotANumber);
    }
    if negative && digits.bytes().any(|byte| byte != b'0') {
        return Err(ParseValueError::OutOfRange);
    }
    digits.parse().map_err(|_| ParseValueError::OutOfRange)
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TemperatureOffset(sensor) => write!(f, "sensor{}.offset", sensor.number()),
            Self::Brightness => f.write_str("rgbpx.brightness"),
            Self::Led(controller, field) => {
                write!(f, "rgbpx.led{}.", controller.number())?;
                match field {
                    LedField::Strip => f.write_str("strip"),
                    LedField::FirstLed => f.write_str("first-led"),
                    LedField::Effect => f.write_str("effect"),
                    LedField::Flags => f.write_str("flags"),
                    LedField::Parameter(index) => write!(f, "p{}", index + 1),
                    LedField::Colour(colour) => write!(f, "colour{}", colour + 1),
                    LedField::Intensity(colour) => write!(f, "colour{}.intensity", colour + 1),
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseSettingError(String);

impl fmt::Display for ParseSettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the farbwerk 360 has no setting called {:?}", self.0)
    }
}

impl std::error::Error for ParseSettingError {}

impl FromStr for Setting {
    type Err = ParseSettingError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let numbered = |text: &str, prefix: &str, count: usize| {
            let digits = text.strip_prefix(prefix)?;
            let number: usize = digits.parse().ok()?;
            (digits.bytes().all(|byte| byte.is_ascii_digit()) && (1..=count).contains(&number))
                .then(|| number - 1)
        };
        let parts: Vec<&str> = text.split('.').collect();
        let setting = match parts.as_slice() {
            [sensor, "offset"] => numbered(sensor, "sensor", TemperatureSensor::COUNT)
                .and_then(TemperatureSensor::new)
                .map(Self::TemperatureOffset),
            ["rgbpx", "brightness"] => Some(Self::Brightness),
            ["rgbpx", controller, field @ ..] => numbered(controller, "led", CONTROLLER_COUNT)
                .and_then(Controller::new)
                .zip(match field {
                    ["strip"] => Some(LedField::Strip),
                    ["first-led"] => Some(LedField::FirstLed),
                    ["effect"] => Some(LedField::Effect),
                    ["flags"] => Some(LedField::Flags),
                    [colour] if colour.starts_with("colour") => {
                        numbered(colour, "colour", PALETTE_COLOURS)
                            .map(|colour| LedField::Colour(colour as u8))
                    }
                    [parameter] => numbered(parameter, "p", PARAMETER_COUNT)
                        .map(|index| LedField::Parameter(index as u8)),
                    [colour, "intensity"] => numbered(colour, "colour", PALETTE_COLOURS)
                        .map(|colour| LedField::Intensity(colour as u8)),
                    _ => None,
                })
                .map(|(controller, field)| Self::Led(controller, field)),
            _ => None,
        };
        setting.ok_or_else(|| ParseSettingError(text.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseValueError {
    Offset(octo::ParseValueError),
    NotANumber,
    NotAColour,
    UnknownName,
    OutOfRange,
}

impl fmt::Display for ParseValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Offset(error) => return error.fmt(f),
            Self::NotANumber => "not a whole number",
            Self::NotAColour => "not a colour of the form #rrggbb",
            Self::UnknownName => "not one of the effects the farbwerk 360 is known to have",
            Self::OutOfRange => "outside the range this setting accepts",
        })
    }
}

impl std::error::Error for ParseValueError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    pub controller: Controller,
    pub strip: u8,
    pub first_led: u8,
}

impl Route {
    fn order(&self) -> (u8, Reverse<Controller>) {
        (self.strip, Reverse(self.controller))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    WrongLength { expected: usize, found: usize },
    WrongReportId { expected: u8, found: u8 },
    WrongChecksum,
    UnknownStructure { found: u16 },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, found } => {
                write!(
                    f,
                    "expected a settings report of {expected} bytes, found {found}"
                )
            }
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::WrongChecksum => f.write_str("the settings report has a wrong checksum"),
            Self::UnknownStructure { found } => write!(
                f,
                "the settings use structure version {found}, but only version \
                 {STRUCTURE_VERSION} is understood"
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetError {
    OutOfRange { setting: Setting, value: i32 },
    NotInUse(Controller),
    NotBlank(Controller),
    RoutesNotUnderstood,
}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange { setting, value } => {
                write!(f, "{setting} cannot be set to {value}")
            }
            Self::NotInUse(controller) => write!(
                f,
                "LED controller {} is not in use; adding controllers is not built yet",
                controller.number()
            ),
            Self::NotBlank(controller) => write!(
                f,
                "LED controller {} is not empty, so nothing is copied into it",
                controller.number()
            ),
            Self::RoutesNotUnderstood => f.write_str(
                "the table that places the LED controllers on the strips is not in the form \
                 Coldplate knows, so nothing is changed",
            ),
        }
    }
}

impl std::error::Error for SetError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    pub setting: Setting,
    pub from: Option<i32>,
    pub to: Option<i32>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings").finish_non_exhaustive()
    }
}

impl Settings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        if report.len() != SETTINGS_REPORT_LEN {
            return Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != SETTINGS_REPORT_ID {
            return Err(SettingsError::WrongReportId {
                expected: SETTINGS_REPORT_ID,
                found: report[0],
            });
        }
        if !report_checksum_is_valid(report) {
            return Err(SettingsError::WrongChecksum);
        }
        let structure = u16::from_be_bytes([
            report[STRUCTURE_VERSION_OFFSET],
            report[STRUCTURE_VERSION_OFFSET + 1],
        ]);
        if structure != STRUCTURE_VERSION {
            return Err(SettingsError::UnknownStructure { found: structure });
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn routes(&self) -> Option<Vec<Route>> {
        let table = &self.report[ROUTES_OFFSET..ROUTES_END];
        let mut routes: Vec<Route> = Vec::new();
        for (index, record) in table.chunks(ROUTE_LEN).enumerate() {
            if record[0] == 0 {
                return table[ROUTE_LEN * index..]
                    .iter()
                    .all(|&byte| byte == 0)
                    .then_some(routes);
            }
            let controller = Controller::from_number(usize::from(record[0]))?;
            if routes.iter().any(|route| route.controller == controller)
                || usize::from(record[1]) >= STRIP_COUNT
                || i32::from(record[2]) >= STRIP_LEDS
            {
                return None;
            }
            routes.push(Route {
                controller,
                strip: record[1],
                first_led: record[2],
            });
        }
        Some(routes)
    }

    pub fn in_use(&self, controller: Controller) -> bool {
        self.routes()
            .is_some_and(|routes| routes.iter().any(|route| route.controller == controller))
    }

    pub fn placements(&self) -> Option<Vec<Route>> {
        self.routes().filter(|routes| {
            routes.is_sorted_by_key(Route::order)
                && routes.iter().all(|r| {
                    i32::from(r.first_led) <= FIRST_LED_LIMIT
                        && self.report[r.controller.record()] == 0x0f
                })
        })
    }

    fn record(&self, controller: Controller) -> &[u8] {
        let at = controller.record();
        &self.report[at..at + RECORD_LEN]
    }

    pub fn same_record(&self, left: Controller, right: Controller) -> bool {
        self.record(left) == self.record(right)
    }

    pub fn is_blank(&self, controller: Controller) -> bool {
        let record = self.record(controller);
        record[ON_AT] == 0 && record[EFFECT_AT] == 0
    }

    pub fn follows_no_source(&self, controller: Controller) -> bool {
        let record = self.record(controller);
        record[SOURCE_FLAGS_AT] == 0 && record[SOURCE_AT..SOURCE_AT + 2] == NO_SOURCE
    }

    pub fn no_assignments_past_table(&self) -> bool {
        self.report[ROUTES_END..ASSIGNMENTS_END]
            .iter()
            .all(|&byte| byte == 0)
    }

    pub fn changed_records(&self, other: &Self) -> Option<Vec<Controller>> {
        let outside = |at: &usize| !(RECORDS_OFFSET..ROUTES_END).contains(at);
        if (0..SETTINGS_REPORT_LEN - 2)
            .filter(outside)
            .any(|at| self.report[at] != other.report[at])
        {
            return None;
        }
        Some(
            Controller::all()
                .filter(|&controller| self.record(controller) != other.record(controller))
                .collect(),
        )
    }

    pub fn duplicate(
        &mut self,
        source: Controller,
        destination: Controller,
    ) -> Result<(), SetError> {
        let route = self.route(source)?;
        let record = self.record(source).to_vec();
        self.place(
            Route {
                controller: destination,
                ..route
            },
            &record,
        )
    }

    pub fn put_back(&mut self, controller: Controller, from: &Self) -> Result<(), SetError> {
        let route = from.route(controller)?;
        self.place(route, from.record(controller))
    }

    fn route(&self, controller: Controller) -> Result<Route, SetError> {
        self.placements()
            .ok_or(SetError::RoutesNotUnderstood)?
            .into_iter()
            .find(|route| route.controller == controller)
            .ok_or(SetError::NotInUse(controller))
    }

    fn place(&mut self, route: Route, record: &[u8]) -> Result<(), SetError> {
        let mut routes = self.placements().ok_or(SetError::RoutesNotUnderstood)?;
        let destination = route.controller;
        if routes.iter().any(|route| route.controller == destination) || !self.is_blank(destination)
        {
            return Err(SetError::NotBlank(destination));
        }
        let at = destination.record();
        self.report[at..at + RECORD_LEN].copy_from_slice(record);
        routes.push(route);
        self.write_routes(routes);
        seal_report(&mut self.report);
        Ok(())
    }

    pub fn remove(&mut self, controller: Controller) -> Result<(), SetError> {
        let mut routes = self.placements().ok_or(SetError::RoutesNotUnderstood)?;
        let count = routes.len();
        routes.retain(|route| route.controller != controller);
        if routes.len() == count {
            return Err(SetError::NotInUse(controller));
        }
        let at = controller.record();
        self.report[at + ON_AT] = 0;
        self.report[at + EFFECT_AT] = 0;
        self.write_routes(routes);
        seal_report(&mut self.report);
        Ok(())
    }

    fn write_routes(&mut self, mut routes: Vec<Route>) {
        routes.sort_by_key(Route::order);
        let table = &mut self.report[ROUTES_OFFSET..ROUTES_END];
        table.fill(0);
        for (triple, route) in table.chunks_mut(ROUTE_LEN).zip(&routes) {
            triple.copy_from_slice(&[
                route.controller.number() as u8,
                route.strip,
                route.first_led,
            ]);
        }
    }

    pub fn effect(&self, controller: Controller) -> Option<Effect> {
        effect_of(self.get(Setting::Led(controller, LedField::Effect))?)
    }

    pub fn get(&self, setting: Setting) -> Option<i32> {
        let report = &self.report;
        match setting.bytes() {
            Some(Bytes::U8(at)) => Some(i32::from(report[at])),
            Some(Bytes::U16(at)) => {
                Some(i32::from(u16::from_be_bytes([report[at], report[at + 1]])))
            }
            Some(Bytes::I16(at)) => {
                Some(i32::from(i16::from_be_bytes([report[at], report[at + 1]])))
            }
            Some(Bytes::Grb(at)) => {
                let (green, red, blue) = (report[at], report[at + 1], report[at + 2]);
                Some(i32::from_be_bytes([0, red, green, blue]))
            }
            None => {
                let Setting::Led(controller, field) = setting else {
                    return None;
                };
                let routes = self.routes()?;
                let route = routes.iter().find(|route| route.controller == controller)?;
                Some(i32::from(if field == LedField::Strip {
                    route.strip
                } else {
                    route.first_led
                }))
            }
        }
    }

    pub fn set(&mut self, setting: Setting, value: i32) -> Result<(), SetError> {
        if !setting.accepts(value) {
            return Err(SetError::OutOfRange { setting, value });
        }
        if let Setting::Led(controller, field) = setting {
            let mut routes = self.routes().ok_or(SetError::RoutesNotUnderstood)?;
            if !routes.is_sorted_by_key(Route::order) {
                return Err(SetError::RoutesNotUnderstood);
            }
            let route = routes
                .iter_mut()
                .find(|route| route.controller == controller)
                .ok_or(SetError::NotInUse(controller))?;
            match field {
                LedField::Strip => route.strip = value as u8,
                LedField::FirstLed => route.first_led = value as u8,
                _ => {}
            }
            self.write_routes(routes);
        }
        let report = &mut self.report;
        match setting.bytes() {
            Some(Bytes::U8(at)) => report[at] = value as u8,
            Some(Bytes::U16(at)) => {
                report[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes());
            }
            Some(Bytes::I16(at)) => {
                report[at..at + 2].copy_from_slice(&(value as i16).to_be_bytes());
            }
            Some(Bytes::Grb(at)) => {
                let [_, red, green, blue] = value.to_be_bytes();
                report[at..at + 3].copy_from_slice(&[green, red, blue]);
            }
            None => {}
        }
        seal_report(report);
        Ok(())
    }

    pub fn differences(&self, other: &Self) -> Vec<Difference> {
        Setting::all()
            .into_iter()
            .filter_map(|setting| {
                let (from, to) = (self.get(setting), other.get(setting));
                (from != to).then_some(Difference { setting, from, to })
            })
            .collect()
    }

    pub fn unexplained_differences(&self, other: &Self) -> Vec<usize> {
        let mut known = vec![false; SETTINGS_REPORT_LEN];
        for setting in Setting::all() {
            if let Some(bytes) = setting.bytes() {
                let (start, len) = bytes.span();
                known[start..start + len].fill(true);
            }
        }
        let placed = |settings: &Self| {
            let mut routes = settings.routes()?;
            routes.sort_by_key(|route| route.controller);
            Some(routes)
        };
        if let (Some(mine), Some(theirs)) = (placed(self), placed(other))
            && mine != theirs
        {
            known[ROUTES_OFFSET..ROUTES_END].fill(true);
        }
        (0..SETTINGS_REPORT_LEN - 2)
            .filter(|&offset| self.report[offset] != other.report[offset] && !known[offset])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINGLE_COLOUR: &str = "0f01f0000000ffff0a0f0000006400ff0000006400ff000000000000000000000000000000000000000000000000ff000000ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00";

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.split_whitespace().collect();
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    fn report(routes: &[[u8; 3]]) -> Vec<u8> {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[..19].copy_from_slice(&bytes("03 0001 0200a9 00000000000000000000 ff 0000"));
        for route in routes {
            let record = Controller::from_number(usize::from(route[0]))
                .unwrap()
                .record();
            report[record..record + RECORD_LEN].copy_from_slice(&bytes(SINGLE_COLOUR));
        }
        for (index, route) in routes.iter().enumerate() {
            let at = ROUTES_OFFSET + ROUTE_LEN * index;
            report[at..at + ROUTE_LEN].copy_from_slice(route);
        }
        seal_report(&mut report);
        report
    }

    fn led(controller: usize, field: &str) -> Setting {
        format!("rgbpx.led{controller}.{field}").parse().unwrap()
    }

    #[track_caller]
    fn assert_writes(changes: &[(Setting, &str)], expected: &[(usize, &[u8])]) {
        let before = Settings::from_report(&report(&[[2, 0, 0], [1, 0, 30]])).unwrap();
        let mut after = before.clone();
        for &(setting, text) in changes {
            after.set(setting, setting.parse(text).unwrap()).unwrap();
        }
        let mut wanted = before.as_report().to_vec();
        for &(offset, bytes) in expected {
            wanted[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
        seal_report(&mut wanted);
        assert_eq!(after.as_report(), &wanted[..]);
        assert!(Settings::from_report(after.as_report()).is_ok());
    }

    #[test]
    fn four_temperature_offsets_write_signed_hundredths_and_preserve_the_lights() {
        let first: Setting = "sensor1.offset".parse().unwrap();
        assert_writes(
            &[
                (first, "-15"),
                ("sensor2.offset".parse().unwrap(), "-0.01"),
                ("sensor3.offset".parse().unwrap(), "+1.25"),
                ("sensor4.offset".parse().unwrap(), "15.00"),
            ],
            &[(8, &[0xfa, 0x24, 0xff, 0xff, 0, 125, 0x05, 0xdc])],
        );
        let mut settings = Settings::from_report(&report(&[])).unwrap();
        let before = settings.clone();
        for raw in [-1501, 1501] {
            assert!(settings.set(first, raw).is_err());
        }
        for text in ["-15.01", "15.01", "0.001"] {
            assert!(first.parse(text).is_err());
        }
        assert_eq!(settings, before);
    }

    #[test]
    fn a_change_writes_only_its_own_bytes() {
        let second = RECORDS_OFFSET + RECORD_LEN;
        assert_writes(
            &[(led(2, "colour1"), "#ff8800")],
            &[(second + 47, &[0x88, 0xFF, 0x00])],
        );
        assert_writes(
            &[
                (led(2, "colour3"), "0a0b0c"),
                (led(2, "colour3.intensity"), "128"),
            ],
            &[(second + 54, &[0x80, 0x0B, 0x0A, 0x0C])],
        );
        assert_writes(
            &[
                (led(2, "effect"), "wave"),
                (led(2, "flags"), "130"),
                (led(2, "p1"), "25"),
                (led(2, "p8"), "100"),
            ],
            &[
                (second + 1, &[0x0A]),
                (second + 5, &[0x82]),
                (second + 22, &[0x00, 0x19]),
                (second + 36, &[0x00, 0x64]),
            ],
        );
        assert_writes(&[(Setting::Brightness, "50")], &[(16, &[127])]);
    }

    #[test]
    fn moving_a_controller_keeps_the_table_in_its_order() {
        assert_writes(
            &[(led(1, "first-led"), "75")],
            &[(ROUTES_OFFSET + 3, &[1, 0, 75])],
        );
        assert_writes(
            &[(led(2, "strip"), "3")],
            &[(ROUTES_OFFSET, &[1, 0, 30, 2, 3, 0])],
        );
    }

    #[test]
    fn values_the_device_must_not_be_given_are_refused() {
        for (setting, text) in [(led(1, "first-led"), "76"), (led(1, "strip"), "4")] {
            assert!(setting.parse(text).is_err(), "{setting} = {text}");
        }
        let mut settings = Settings::from_report(&report(&[[2, 0, 0], [1, 0, 30]])).unwrap();
        assert_eq!(
            settings.set(led(3, "effect"), 0x0A),
            Err(SetError::NotInUse(Controller::from_number(3).unwrap()))
        );
        assert_eq!(
            settings.set(led(1, "effect"), 0x15),
            Err(SetError::OutOfRange {
                setting: led(1, "effect"),
                value: 0x15
            })
        );
        let mut unsorted = Settings::from_report(&report(&[[1, 0, 30], [2, 0, 0]])).unwrap();
        assert_eq!(
            unsorted.set(led(1, "p1"), 10),
            Err(SetError::RoutesNotUnderstood)
        );
        assert!("rgbpx.led1.p10".parse::<Setting>().is_err());
        assert!("rgbpx.led1.colour7".parse::<Setting>().is_err());
    }

    #[test]
    fn duplicating_copies_the_whole_record_and_keeps_the_table_sorted() {
        let first = Controller::from_number(1).unwrap();
        let third = Controller::from_number(3).unwrap();
        for (routes, table) in [
            ([[2, 0, 0], [1, 0, 30]], [3, 0, 30, 2, 0, 0, 1, 0, 30]),
            ([[1, 0, 30], [2, 3, 5]], [3, 0, 30, 1, 0, 30, 2, 3, 5]),
        ] {
            let mut raw = report(&routes);
            raw[first.record() + 13] = 0x42;
            raw[first.record() + 69] = 0x99;
            raw[third.record() + 2..third.record() + 8]
                .copy_from_slice(&[0xf0, 0, 0, 0, 0xff, 0xff]);
            raw[1600] = 0x78;
            seal_report(&mut raw);
            let before = Settings::from_report(&raw).unwrap();
            let mut after = before.clone();
            after.duplicate(first, third).unwrap();
            let mut wanted = raw;
            wanted.copy_within(first.record()..first.record() + RECORD_LEN, third.record());
            wanted[ROUTES_OFFSET..ROUTES_OFFSET + 9].copy_from_slice(&table);
            seal_report(&mut wanted);
            assert_eq!(after.as_report(), &wanted[..]);
            assert_eq!(before.changed_records(&after), Some(vec![third]));
            assert_eq!(
                after.duplicate(first, third),
                Err(SetError::NotBlank(third))
            );
        }
        let fourth = Controller::from_number(4).unwrap();
        let raw = report(&[[2, 0, 0], [1, 0, 30]]);
        assert_eq!(
            Settings::from_report(&raw)
                .unwrap()
                .duplicate(third, fourth),
            Err(SetError::NotInUse(third))
        );
        for offset in [0, 1] {
            let mut marked = raw.clone();
            marked[fourth.record() + offset] = 0x0f;
            seal_report(&mut marked);
            let mut settings = Settings::from_report(&marked).unwrap();
            assert!(!settings.is_blank(fourth));
            assert_eq!(
                settings.duplicate(first, fourth),
                Err(SetError::NotBlank(fourth))
            );
        }
        let mut unsorted = Settings::from_report(&report(&[[1, 0, 30], [2, 0, 0]])).unwrap();
        assert_eq!(
            unsorted.duplicate(first, third),
            Err(SetError::RoutesNotUnderstood)
        );
    }

    #[test]
    fn removing_clears_only_the_two_marks_and_the_triple() {
        let first = Controller::from_number(1).unwrap();
        let second = Controller::from_number(2).unwrap();
        let raw = report(&[[2, 0, 0], [1, 0, 30]]);
        let before = Settings::from_report(&raw).unwrap();
        let mut after = before.clone();
        after.remove(second).unwrap();
        let mut wanted = raw;
        wanted[second.record()..second.record() + 2].fill(0);
        wanted[ROUTES_OFFSET..ROUTES_OFFSET + 6].copy_from_slice(&[1, 0, 30, 0, 0, 0]);
        seal_report(&mut wanted);
        assert_eq!(after.as_report(), &wanted[..]);
        assert!(after.is_blank(second));
        assert_eq!(before.changed_records(&after), Some(vec![second]));
        assert_eq!(
            after.clone().remove(second),
            Err(SetError::NotInUse(second))
        );
        after.remove(first).unwrap();
        assert_eq!(after.routes(), Some(Vec::new()));
        assert!(
            after.as_report()[ROUTES_OFFSET..ROUTES_END]
                .iter()
                .all(|&byte| byte == 0)
        );
    }

    #[test]
    fn putting_back_copies_the_backup_record_over_residue_and_keeps_the_table_sorted() {
        let third = Controller::from_number(3).unwrap();
        let mut saved = report(&[[2, 0, 0], [1, 0, 30], [3, 1, 45]]);
        saved[third.record() + 1] = 0x05;
        saved[third.record() + 23] = 40;
        saved[third.record() + 69] = 0x99;
        seal_report(&mut saved);
        let backup = Settings::from_report(&saved).unwrap();
        let mut raw = report(&[[2, 0, 0], [1, 0, 30]]);
        raw[third.record() + 2..third.record() + 8].copy_from_slice(&[0xf0, 0, 0, 0, 0xff, 0xff]);
        raw[third.record() + 50] = 0x11;
        raw[1600] = 0x78;
        seal_report(&mut raw);
        let before = Settings::from_report(&raw).unwrap();
        let mut after = before.clone();
        after.put_back(third, &backup).unwrap();
        let mut wanted = raw.clone();
        wanted[third.record()..third.record() + RECORD_LEN]
            .copy_from_slice(&saved[third.record()..third.record() + RECORD_LEN]);
        wanted[ROUTES_OFFSET..ROUTES_OFFSET + 9].copy_from_slice(&[2, 0, 0, 1, 0, 30, 3, 1, 45]);
        seal_report(&mut wanted);
        assert_eq!(after.as_report(), &wanted[..]);
        assert_eq!(before.changed_records(&after), Some(vec![third]));
        assert_eq!(
            after.clone().put_back(third, &backup),
            Err(SetError::NotBlank(third))
        );
        let fourth = Controller::from_number(4).unwrap();
        assert_eq!(
            after.put_back(fourth, &backup),
            Err(SetError::NotInUse(fourth))
        );
        for offset in [0, 1] {
            let mut marked = raw.clone();
            marked[third.record() + offset] = 0x0f;
            seal_report(&mut marked);
            assert_eq!(
                Settings::from_report(&marked)
                    .unwrap()
                    .put_back(third, &backup),
                Err(SetError::NotBlank(third))
            );
        }
        let mut unsorted = Settings::from_report(&report(&[[1, 0, 30], [2, 0, 0]])).unwrap();
        assert_eq!(
            unsorted.put_back(third, &backup),
            Err(SetError::RoutesNotUnderstood)
        );
    }

    #[test]
    fn a_source_and_assignments_past_the_table_are_seen() {
        let first = Controller::from_number(1).unwrap();
        let raw = report(&[[1, 0, 0]]);
        let settings = Settings::from_report(&raw).unwrap();
        assert!(settings.follows_no_source(first));
        assert!(settings.no_assignments_past_table());
        for (offset, value) in [
            (first.record() + 4, 0x40),
            (first.record() + 4, 0x80),
            (first.record() + 4, 0x01),
            (first.record() + 6, 0x00),
            (first.record() + 7, 0xfe),
            (ROUTES_END, 1),
            (ASSIGNMENTS_END - 1, 1),
            (BRIGHTNESS_OFFSET, 0),
        ] {
            let mut changed = raw.clone();
            changed[offset] = value;
            seal_report(&mut changed);
            let changed = Settings::from_report(&changed).unwrap();
            let usable = changed.follows_no_source(first) && changed.no_assignments_past_table();
            assert_eq!(usable, offset == BRIGHTNESS_OFFSET, "offset {offset}");
            let expected = (offset > BRIGHTNESS_OFFSET && offset < ROUTES_END).then(|| vec![first]);
            assert_eq!(
                settings.changed_records(&changed),
                expected,
                "offset {offset}"
            );
        }
        let mut beyond = raw;
        beyond[ASSIGNMENTS_END] = 0x78;
        seal_report(&mut beyond);
        assert!(
            Settings::from_report(&beyond)
                .unwrap()
                .no_assignments_past_table()
        );
    }
}
