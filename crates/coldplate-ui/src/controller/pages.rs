use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use coldplate_engine::config::Config;
use coldplate_engine::readings::Source as DeviceSource;
use coldplate_engine::usb_readings;
use coldplate_ipc::i18n::{self, tr, tr_later, tr_static, trc_static, trf};
use coldplate_ipc::values::{FanValue, Source, ValueInfo};
use coldplate_ipc::{ControlKind, InputControl, PageValues, Request, SeenDevice, Unit};
use coldplate_proto::{
    ampinel, aquaero, aquaero4, aquastream, aquastream_xt, d5next, farbwerk_usb, farbwerk360,
    highflow, highflow_usb, leakshield, poweradjust3, quadro,
};
use i_slint_core::graphics::{GradientStop, LinearGradientBrush};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

mod code;
mod looks;

use self::code::CodeDraft;
use super::props::{
    button_row, choice_row, colour_row, drawn_picker_row, heading_row, number_row, picker_row,
    refusing, switch_row, tab_row, tabs, text_row, with_slider,
};
use super::{Awaiting, Controller, sync, sync_props};
use crate::chart;
use crate::date_format::{date_text, shows_seconds};
use crate::pages::drawing::{
    self, Align, Bound, Brush, Kind as NodeKind, Motion, Node, Paint, Part, Shape,
};
use crate::pages::layout_code;
use crate::pages::model::{
    AQUAERO_ROWS, Band, CARD, ChartRange, ControlFace, DIAL_SWEEP, DeviceUnits, Element, Exchange,
    Handle, LayoutCode, Look, MOST_GRID, NameLook, NumberLook, PageDef, PagesFile, RingLook,
    StatisticsPlace, Style, ValueLook, starter_ampinel, starter_aquaero, starter_aquaero4,
    starter_farbwerk_usb, starter_farbwerk360, starter_flow_meter, starter_high_flow_next,
    starter_high_flow_next_usb, starter_leakshield, starter_octo, starter_poweradjust3,
    starter_pump, starter_quadro, whole_degrees,
};
use crate::pages::palette::Colour;
use crate::pages::render::{self, FAN_MARGINS, FAN_PLOT, FanCard, Shown, likely_width};
use crate::pages::ring::{self, Cap, Stop};
use crate::pages::{icons, page_import};
use crate::region::{DateWords, clock_text, day_halves, short_clock_text};
use crate::{AxisTick, PageElement, PageInfo, Pages, Prim, PropRow, RingFace, RingStretch, Swatch};

mod edit;

pub(super) use edit::connect as connect_editing;
const FAN_SECONDS: usize = 15 * 60 - 1;
const NO_VALUE: &str = "- - -";
const MISSING: Color = Color::from_rgb_u8(0xB0, 0x78, 0x1E);

enum OverviewRequest {
    Place(usize),
    Device(u16, String),
}

enum DeviceKind {
    Aquaero,
    Quadro,
    D5Next,
    Aquastream,
    AquastreamXt,
    Poweradjust3,
    Aquaero4,
    FlowMeter,
    FarbwerkUsb,
    HighFlowNextUsb,
    HighFlowNextLinux(Vec<&'static str>),
    Farbwerk360Usb,
    Farbwerk360Linux,
    LinuxMeter,
    Leakshield,
    Ampinel,
}

struct Starter {
    name: String,
    prefix: String,
    other_prefix: Option<String>,
    kind: DeviceKind,
}

impl Starter {
    fn prefixes(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.prefix).chain(&self.other_prefix)
    }

    fn already_on(&self, page: &PageDef) -> bool {
        self.prefixes().any(|prefix| self.on_source(page, prefix))
    }

    fn on_source(&self, page: &PageDef, source: &str) -> bool {
        let prefix = format!("host/{source}");
        let has = |key: &str, fan: bool| {
            page.elements.iter().any(|e| {
                e.value.strip_prefix(&prefix) == Some(key)
                    && if fan {
                        matches!(e.look, Look::Fan { .. })
                    } else {
                        matches!(e.look, Look::Value(_))
                    }
            })
        };
        match self.kind {
            DeviceKind::Aquaero => AQUAERO_ROWS
                .into_iter()
                .flatten()
                .all(|key| has(key, false)),
            DeviceKind::Quadro => {
                quadro::Fan::all().all(|fan| has(&format!("fan{}/speed", fan.number()), true))
            }
            DeviceKind::D5Next | DeviceKind::Aquastream | DeviceKind::AquastreamXt => {
                has("pump/speed", true) && has("fan/speed", true)
            }
            DeviceKind::FarbwerkUsb => (1..=4).all(|n| {
                has(&format!("temp{n}"), false)
                    && ["red", "green", "blue"]
                        .iter()
                        .all(|colour| has(&format!("output{n}/{colour}"), false))
            }),
            DeviceKind::Farbwerk360Usb | DeviceKind::Farbwerk360Linux => {
                (1..=4).all(|n| has(&format!("temp{n}"), false))
            }
            DeviceKind::HighFlowNextUsb
            | DeviceKind::HighFlowNextLinux(_)
            | DeviceKind::FlowMeter
            | DeviceKind::LinuxMeter => {
                let keys = if source.starts_with("hwmon/") {
                    ["flow1", "temp1", "temp2"]
                } else {
                    ["flow", "internal", "external"]
                };
                keys.iter().all(|key| has(key, false))
            }
            DeviceKind::Poweradjust3 => has("fan/speed", true) && has("flow", false),
            DeviceKind::Aquaero4 => {
                (1..=4).all(|n| has(&format!("fan{n}/speed"), false)) && has("flow", false)
            }
            DeviceKind::Leakshield => ["pressure", "target", "level", "filled"]
                .iter()
                .all(|key| has(key, false)),
            DeviceKind::Ampinel => ["power", "current", "voltage", "hotspot"]
                .iter()
                .all(|key| has(key, false)),
        }
    }
}

fn linux_overview(product: u16) -> Option<(&'static str, &'static str)> {
    match product {
        highflow::USB_PRODUCT_ID => Some(("highflownext", "high flow NEXT")),
        farbwerk360::USB_PRODUCT_ID => Some(("farbwerk360", "farbwerk 360")),
        _ => None,
    }
}

fn linux_chip_id(device: &SeenDevice, driver: &str) -> Option<String> {
    let identity = if device.serial.is_empty() {
        let port = &device.hwmon.as_ref()?.port;
        if port.is_empty() {
            return None;
        }
        format!("port{port}")
    } else {
        format!("sn{:08x}", coldplate_ipc::short_hash(&device.serial))
    };
    Some(format!(
        "hwmon/{driver}@usb-0C70:{:04X}-{identity}",
        device.product
    ))
}

fn device_value(value: &str) -> Option<(&str, &str, &str)> {
    let (family, rest) = value.strip_prefix("host/")?.split_once('/')?;
    let (device, key) = rest.split_once('/')?;
    if !matches!(
        family,
        "quadro"
            | "aquaero-usb"
            | "d5next"
            | "aquastreamultimate"
            | "aquastreamxt"
            | "poweradjust3"
            | "aquaero4"
            | "farbwerk-usb"
            | "farbwerk360"
            | "highflow-usb"
            | "highflow-next"
            | "leakshield"
            | "ampinel"
    ) || device.len() != 16
        || !device.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some((family, device, key))
}

fn device_speed(value: &str) -> Option<String> {
    let (family, _, key) = device_value(value)?;
    match (family, key) {
        ("d5next" | "aquastreamultimate" | "aquastreamxt", "pump/speed") => Some(tr("Pump")),
        ("d5next" | "aquastreamultimate" | "aquastreamxt" | "poweradjust3", "fan/speed") => {
            Some(tr("Fan"))
        }
        ("aquaero-usb", _) => {
            use coldplate_engine::aquaero::{FanPart, PumpPart, Slot, slot};
            match slot(key)? {
                Slot::Fan(index, FanPart::Speed) => Some(trf("Fan {0}", &[&(index + 1)])),
                // i18n: {0} is the aquabus pump slot on an aquaero
                Slot::Pump(index, PumpPart::Speed) => Some(trf("Pump {0}", &[&(index + 1)])),
                _ => None,
            }
        }
        ("quadro" | "aquaero4", _) => {
            let number = key.strip_prefix("fan")?.strip_suffix("/speed")?;
            if number.len() != 1 {
                return None;
            }
            let fan = quadro::Fan::from_number(number.parse().ok()?)?;
            Some(trf("Fan {0}", &[&fan.number()]))
        }
        _ => None,
    }
}

struct Nested {
    prims: Rc<VecModel<Prim>>,
    y_ticks: Rc<VecModel<AxisTick>>,
    x_ticks: Rc<VecModel<AxisTick>>,
    ring: Rc<VecModel<RingStretch>>,
    track: Rc<VecModel<RingStretch>>,
}

impl Nested {
    fn new() -> Self {
        Self {
            prims: Rc::default(),
            y_ticks: Rc::default(),
            x_ticks: Rc::default(),
            ring: Rc::default(),
            track: Rc::default(),
        }
    }
}

struct PageList {
    pages: Vec<PageDef>,
    none: PageDef,
}

struct Renaming {
    index: usize,
    was: String,
    alone: bool,
}

impl PageList {
    fn labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = Vec::with_capacity(self.pages.len());
        for page in &self.pages {
            let mut label = page.name.clone();
            let mut number = 2;
            while labels.contains(&label)
                || (number > 2 && self.pages.iter().any(|other| other.name == label))
            {
                label = format!("{} ({number})", page.name);
                number += 1;
            }
            labels.push(label);
        }
        labels
    }
}

impl From<Vec<PageDef>> for PageList {
    fn from(pages: Vec<PageDef>) -> Self {
        Self {
            pages,
            none: PageDef::new("", Vec::new()),
        }
    }
}

impl std::ops::Deref for PageList {
    type Target = Vec<PageDef>;

    fn deref(&self) -> &Vec<PageDef> {
        &self.pages
    }
}

impl std::ops::DerefMut for PageList {
    fn deref_mut(&mut self) -> &mut Vec<PageDef> {
        &mut self.pages
    }
}

impl std::ops::Index<usize> for PageList {
    type Output = PageDef;

    fn index(&self, index: usize) -> &PageDef {
        self.pages.get(index).unwrap_or(&self.none)
    }
}

impl std::ops::IndexMut<usize> for PageList {
    fn index_mut(&mut self, index: usize) -> &mut PageDef {
        self.none = PageDef::new("", Vec::new());
        self.pages.get_mut(index).unwrap_or(&mut self.none)
    }
}

pub(super) struct PagesState {
    path: Option<PathBuf>,
    read_at: Option<std::time::SystemTime>,
    pages: PageList,
    place_next: Option<(f32, f32)>,
    settings: Option<ElementSettings>,
    starter_pending: bool,
    device_starters: BTreeSet<String>,
    device_codes: HashMap<String, String>,
    auto_starters: bool,
    check_starters: bool,
    requested_overview: Option<OverviewRequest>,
    newer_notice: Option<String>,
    starter_blocks: usize,
    unsaved: bool,
    renaming: Option<Renaming>,
    rename_refused: bool,
    import_session: u64,
    selection: Vec<usize>,
    nested: Vec<Nested>,
    pictures: HashMap<String, Option<slint::Image>>,
    page_model: Rc<VecModel<PageInfo>>,
    element_model: Rc<VecModel<PageElement>>,
    property_model: Rc<VecModel<PropRow>>,
    clipboard: Vec<Element>,
    service_takes_values: bool,
    values_sent: Option<Vec<PageValues>>,
}

fn color(colour: Colour) -> Color {
    Color::from_argb_u8(colour.alpha(), colour.red(), colour.green(), colour.blue())
}

fn fill(brush: &Brush) -> (Color, Option<(Color, f32)>) {
    match brush {
        Brush::Solid(colour) => (color(*colour), None),
        Brush::Gradient { from, to, stops } => {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let angle = dx.atan2(-dy).to_degrees();
            let first = stops.first().map_or(Colour::TRANSPARENT, |stop| stop.1);
            let last = stops.last().map_or(first, |stop| stop.1);
            (color(first), Some((color(last), angle)))
        }
    }
}

fn align_number(align: Align) -> i32 {
    match align {
        Align::Stretch | Align::Start => 0,
        Align::Centre => 1,
        Align::End => 2,
    }
}

fn ellipse(w: f32, h: f32, inset: f32) -> String {
    let (rx, ry) = ((w / 2.0 - inset).max(0.1), (h / 2.0 - inset).max(0.1));
    let (cx, cy) = (w / 2.0, h / 2.0);
    format!(
        "M{:.2} {cy:.2} A{rx:.2} {ry:.2} 0 1 1 {:.2} {cy:.2} A{rx:.2} {ry:.2} 0 1 1 {:.2} {cy:.2} Z",
        cx - rx,
        cx + rx,
        cx - rx
    )
}

fn polygon(points: &[(f32, f32)], w: f32, h: f32) -> String {
    let mut commands = String::new();
    for (index, (x, y)) in points.iter().enumerate() {
        let command = if index == 0 { 'M' } else { 'L' };
        commands.push_str(&format!("{command}{:.2} {:.2} ", x * w, y * h));
    }
    commands.push('Z');
    commands
}

struct Drawn {
    row: PageElement,
    prims: Vec<drawing::Prim>,
    y_ticks: Vec<AxisTick>,
    x_ticks: Vec<AxisTick>,
    ring: Vec<RingStretch>,
    track: Vec<RingStretch>,
}

fn upwards(stops: &[(f32, Colour)]) -> slint::Brush {
    let stops = stops.iter().map(|(position, colour)| GradientStop {
        position: *position,
        color: color(*colour),
    });
    slint::Brush::LinearGradient(LinearGradientBrush::new(180.0, stops))
}

fn ring_stretches(stretches: Vec<ring::Stretch>) -> Vec<RingStretch> {
    stretches
        .into_iter()
        .map(|stretch| RingStretch {
            from: stretch.from,
            to: stretch.to,
            from_colour: color(stretch.from_colour),
            to_colour: color(stretch.to_colour),
        })
        .collect()
}

fn shade(hue: f32, strength: f32, light: f32) -> Colour {
    let spread = strength * light.min(1.0 - light);
    let part = |shift: f32| {
        let turn = (shift + hue / 30.0) % 12.0;
        let level = light - spread * (turn - 3.0).min(9.0 - turn).clamp(-1.0, 1.0);
        (level * 255.0).round() as u32
    };
    Colour::rgb(part(0.0) << 16 | part(8.0) << 8 | part(4.0))
}

fn palette() -> Vec<Swatch> {
    const HUES: [f32; 8] = [172.0, 200.0, 224.0, 262.0, 322.0, 8.0, 38.0, 112.0];
    const LIGHTS: [f32; 7] = [0.22, 0.32, 0.42, 0.52, 0.62, 0.72, 0.82];
    LIGHTS
        .iter()
        .flat_map(|light| HUES.iter().map(|hue| shade(*hue, 0.55, *light)))
        .chain((0..11).map(|step| shade(212.0, 0.18, 0.06 + 0.085 * step as f32)))
        .chain([Colour::WHITE, Colour::rgb(0), Colour::TRANSPARENT])
        .map(|colour| Swatch {
            colour: color(colour),
            text: colour.to_string().into(),
        })
        .collect()
}

impl PagesState {
    pub(super) fn install(pages: &Pages, path: Option<PathBuf>, desktop: bool) -> Self {
        let read = path.as_ref().map(fs::read_to_string).transpose();
        let can_start = !desktop && !matches!(&read, Err(e) if e.kind() != io::ErrorKind::NotFound);
        let text = read.ok().flatten();
        let parsed = text.as_deref().map(PagesFile::parse);
        let newer_notice = path
            .as_deref()
            .filter(|_| text.as_deref().is_some_and(PagesFile::is_newer))
            .map(|path| match Config::keep_newer_file(path) {
                Ok(folder) => coldplate_ipc::newer_settings_text(&folder),
                Err(error) => {
                    coldplate_ipc::newer_settings_uncopied_text(&Config::newer_copy(path), &error)
                }
            });
        let unreadable = matches!(parsed, Some(Err(_)));
        let newer_notice = newer_notice.or_else(|| {
            let path = path.as_deref().filter(|_| unreadable)?;
            let kept = path.with_extension("json.unreadable");
            Some(match fs::copy(path, &kept) {
                // i18n: {0} is a file
                Ok(_) => trf(
                    "The file with the overview pages cannot be read, so the pages start out \
                     empty. It is kept unchanged as {0}.",
                    &[&kept.display()],
                ),
                // i18n: {0} is a file, {1} is what the system said went wrong
                Err(error) => trf(
                    "The file with the overview pages, {0}, cannot be read, and no copy of it \
                     could be kept: {1}. It is replaced when a page is changed.",
                    &[&path.display(), &error],
                ),
            })
        });
        let emptied =
            matches!(&parsed, Some(Ok(file)) if file.version > 0 && file.pages.is_empty());
        let mut stored = parsed.and_then(Result::ok).unwrap_or_default();
        for page in &mut stored.pages {
            page.unlocked &= page.elements.is_empty();
        }
        let can_start = can_start && newer_notice.is_none();
        let starter_pending = can_start && stored.pages.is_empty() && !emptied;
        let read_at = path
            .as_ref()
            .and_then(|path| fs::metadata(path).and_then(|file| file.modified()).ok());
        let state = Self {
            path,
            read_at,
            pages: PageList::from(if stored.pages.is_empty() && !emptied {
                // i18n: the name the first overview page starts out with
                vec![PageDef::new(&tr("Page"), Vec::new())]
            } else {
                stored.pages
            }),
            place_next: None,
            settings: None,
            starter_pending,
            device_starters: stored.device_starters,
            device_codes: HashMap::new(),
            auto_starters: can_start,
            check_starters: false,
            requested_overview: None,
            newer_notice,
            starter_blocks: 1,
            unsaved: false,
            renaming: None,
            rename_refused: false,
            import_session: 0,
            selection: Vec::new(),
            nested: Vec::new(),
            pictures: HashMap::new(),
            page_model: Rc::default(),
            element_model: Rc::default(),
            property_model: Rc::default(),
            clipboard: Vec::new(),
            service_takes_values: false,
            values_sent: None,
        };
        pages.set_pages(ModelRc::from(state.page_model.clone()));
        pages.set_elements(ModelRc::from(state.element_model.clone()));
        pages.set_properties(ModelRc::from(state.property_model.clone()));
        pages.set_palette(ModelRc::from(Rc::new(VecModel::from(palette()))));
        pages.set_current(if state.pages.is_empty() {
            -1
        } else {
            state.opens_on().unwrap_or(0) as i32
        });
        state
    }

    pub(super) fn opens_on(&self) -> Option<usize> {
        self.pages.iter().position(|page| page.autoload)
    }

    fn current_on_disk(&self) -> bool {
        self.path.as_ref().is_none_or(|path| {
            match fs::metadata(path).and_then(|file| file.modified()) {
                Ok(written) => Some(written) == self.read_at,
                Err(e) => self.read_at.is_none() && e.kind() == io::ErrorKind::NotFound,
            }
        })
    }

    fn invalidate_imports(&mut self) {
        self.import_session = self.import_session.wrapping_add(1);
    }

    fn save(&mut self) -> io::Result<()> {
        self.invalidate_imports();
        self.unsaved = false;
        let Some(path) = &self.path else {
            return Ok(());
        };
        if crate::choice::held_back() {
            return Ok(());
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        if fs::read_to_string(path).is_ok_and(|text| PagesFile::is_newer(&text)) {
            Config::keep_newer_file(path)?;
        }
        let file = PagesFile::new(self.pages.pages.clone(), self.device_starters.clone());
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_string_pretty(&file)?)?;
        fs::rename(temporary, path)?;
        self.read_at = fs::metadata(path).and_then(|file| file.modified()).ok();
        Ok(())
    }

    fn picture(&mut self, path: &str) -> Option<slint::Image> {
        if let Some(known) = self.pictures.get(path) {
            return known.clone();
        }
        let direct = Path::new(path);
        let beside = self.path.as_ref().and_then(|pages| {
            let name = path.rsplit(['/', '\\']).next()?;
            Some(pages.parent()?.join(name))
        });
        let loaded = [Some(direct.to_path_buf()), beside]
            .into_iter()
            .flatten()
            .find(|candidate| candidate.is_file())
            .and_then(|candidate| slint::Image::load_from_path(&candidate).ok());
        self.pictures.insert(path.to_string(), loaded.clone());
        loaded
    }

    pub(super) fn prim_row(&mut self, prim: &drawing::Prim) -> Prim {
        let mut row = Prim {
            x: prim.x,
            y: prim.y,
            w: prim.w,
            h: prim.h,
            stroke: prim
                .stroke
                .as_ref()
                .map(|stroke| fill(stroke).0)
                .unwrap_or_default(),
            stroke_width: prim.stroke_width,
            radius: prim.radius,
            motion: match prim.motion {
                Motion::Still => 0,
                Motion::Blink => 1,
                Motion::Spin => 2,
            },
            ..Prim::default()
        };
        if let Some(brush) = &prim.fill {
            let (start, blend) = fill(brush);
            row.fill = start;
            if let Some((end, angle)) = blend {
                row.blend = true;
                row.fill_end = end;
                row.angle = angle;
            }
        }
        match &prim.shape {
            Shape::Rectangle => row.kind = 0,
            Shape::Ellipse => {
                row.kind = 5;
                row.commands = ellipse(prim.w, prim.h, prim.stroke_width / 2.0).into();
            }
            Shape::Polygon(points) => {
                row.kind = 5;
                row.commands = polygon(points, prim.w, prim.h).into();
            }
            Shape::Outline(commands) => {
                row.kind = 5;
                row.commands = commands.as_str().into();
            }
            Shape::Text {
                text,
                size,
                bold,
                wrap,
                across,
                down,
                turns,
                face,
            } => {
                row.kind = 2;
                row.text = text.as_str().into();
                row.size = *size;
                row.bold = *bold;
                row.family = face.family.as_str().into();
                row.weight = match face.weight {
                    0 if *bold => 600,
                    0 => 400,
                    weight => i32::from(weight),
                };
                row.wrap = *wrap;
                row.across = align_number(*across);
                row.down = align_number(*down);
                row.turns = i32::from(*turns);
            }
            Shape::Icon(name) => {
                row.kind = 3;
                row.commands = icons::commands(name).into();
            }
            Shape::Image(path) => match self.picture(path) {
                Some(picture) => {
                    row.kind = 4;
                    row.picture = picture;
                }
                None => {
                    row.kind = 3;
                    row.commands = icons::commands("picture").into();
                    row.fill = Color::from_argb_u8(90, 255, 255, 255);
                }
            },
        }
        row
    }
}

fn beat_of(node: &Node) -> Option<bool> {
    let words = DateWords::of_the_region();
    node.times()
        .into_iter()
        .filter_map(|part| match part {
            Part::Time { format, .. } => Some(shows_seconds(format, words)),
            _ => None,
        })
        .max()
}

const MOST_MINUTES: f64 = 60.0;
const WHOLE_SWING: f32 = 1250.0;
const LIGHT_BACKGROUND: Colour = Colour::rgb(0xF5_F5F5);
const DARK_BACKGROUND: Colour = Colour::rgb(0x2C_3A49);
// i18n: where the name on an element comes from: its data source, or typed in here
const TITLES: [&str; 2] = [tr_later("Automatic"), tr_later("User defined")];
// i18n: the background of an element: the usual one, or a colour chosen here
const BACKGROUNDS: [&str; 2] = [tr_later("Default"), tr_later("User defined")];
// i18n: how many decimal places: as many as the value itself asks for
const DECIMALS: [&str; 7] = [tr_later("Auto"), "0", "1", "2", "3", "4", "5"];
const RING_DECIMALS: [&str; 5] = [DECIMALS[0], "0", "1", "2", "3"];
// i18n: where a text stands in the room it has
const ALIGNS: [&str; 3] = [tr_later("Left"), tr_later("Centre"), tr_later("Right")];
// i18n: where a text stands in the room it has, from top to bottom
const DOWNS: [&str; 3] = [tr_later("Top"), tr_later("Middle"), tr_later("Bottom")];
const WEIGHTS: [u16; 4] = [300, 400, 600, 700];

fn weight_names() -> [&'static str; 4] {
    [
        trc_static("font weight", "Light"),
        trc_static("font weight", "Normal"),
        trc_static("font weight", "Semibold"),
        trc_static("font weight", "Bold"),
    ]
}
const STATISTICS_PLACES: [&str; 2] = [
    // i18n: where the statistics of a value element are written
    tr_later("At the right"),
    // i18n: where the statistics of a value element are written
    tr_later("Below"),
];
const RANGES: [&str; 3] = [
    // i18n: how a chart finds the range of its value axis: as it is set
    tr_later("Fixed"),
    // i18n: how a chart finds the range of its value axis: from the values shown
    tr_later("Around the values"),
    // i18n: how a chart finds the range of its value axis: from the values shown,
    // i18n: but never narrower than a distance that is set
    tr_later("Around the values, at least"),
];

fn weight_choice(weight: u16) -> usize {
    WEIGHTS
        .iter()
        .enumerate()
        .min_by_key(|(_, offered)| offered.abs_diff(weight))
        .map_or(1, |(place, _)| place)
}
fn weight_row(key: &str, label: &str, weight: u16) -> PropRow {
    choice_row(key, label, &weight_names(), weight_choice(weight))
}

fn chosen_weight(choice: Option<usize>, current: u16) -> u16 {
    choice
        .and_then(|choice| WEIGHTS.get(choice))
        .copied()
        .unwrap_or(current)
}

const HANDLES: [&str; 4] = [
    // i18n: a kind of control on a page
    tr_later("Slider"),
    // i18n: a kind of control on a page
    tr_later("Button"),
    // i18n: a kind of control on a page: the thing that is on or off
    tr_later("Switch"),
    // i18n: a kind of control on a page: a field to type a number into
    tr_later("Field"),
];

fn decimals_choice(decimals: Option<u8>) -> usize {
    decimals.map_or(0, |decimals| usize::from(decimals.min(5)) + 1)
}

fn decimals_from(choice: usize) -> Option<u8> {
    choice.checked_sub(1).map(|decimals| decimals.min(5) as u8)
}

fn sole_text(node: &Node) -> Option<&drawing::Text> {
    match &node.kind {
        NodeKind::Text(text) => Some(text),
        _ => None,
    }
}

fn sole_text_mut(node: &mut Node) -> Option<&mut drawing::Text> {
    match &mut node.kind {
        NodeKind::Text(text) => Some(text),
        _ => None,
    }
}

fn offered_controls<'a>(controls: &'a [InputControl], used: &str) -> Vec<&'a InputControl> {
    controls
        .iter()
        .filter(|known| known.kind != ControlKind::Action || known.id == used)
        .collect()
}

fn solid(paint: &Option<Paint>) -> Colour {
    match paint {
        Some(Paint::Solid(colour)) => *colour,
        _ => Colour::TRANSPARENT,
    }
}

struct ElementSettings {
    index: usize,
    before: Element,
    draft: Option<Element>,
    code: CodeDraft,
}

const CODE: &str = "layout-code";

fn code_tab(rows: &mut Vec<PropRow>) {
    // i18n: a tab with the written description of a drawing
    rows.push(tab_row(&tr("XAML Code")));
    rows.push(PropRow {
        key: CODE.into(),
        ..heading_row("")
    });
}

fn style_drawing(style: Style) -> &'static str {
    match style {
        Style::Headline => "M2 12 H58 V24 H2 Z M7 18 H24 M42 18 H53",
        Style::Text => {
            "M2 2 H58 V34 H2 Z M2 9 H58 \
             M20 16 H27 V21.5 H20 V27 H27 M40 16 H33 V21.5 H40 V27 H33"
        }
        Style::Bar => {
            "M2 2 H58 V34 H2 Z M2 9 H58 M8 14 V29 H52 V14 \
             M8 17 H36 V26 H8 M8 20 H36 M8 23 H36"
        }
        Style::Chart => {
            "M2 2 H58 V34 H2 Z M2 9 H58 M8 13 V30 H54 \
             M10 26 L18 21 L26 24 L36 15 L44 21 L53 17"
        }
        Style::Gauge => {
            "M2 2 H58 V34 H2 Z M2 9 H58 M14 30 A16 16 0 0 1 46 30 \
             M30 30 L37 18 M14 30 H17 M46 30 H43 M30 14 V17 M19 19 L21 21"
        }
    }
}

struct OfferedInput {
    value: String,
    control: String,
    name: String,
}

fn properties(element: &Element, charts: &[String], inputs: &[OfferedInput]) -> Vec<PropRow> {
    let (add, remove) = looks::colour_buttons();
    let buttons = (add.as_str(), remove);
    let mut rows = vec![
        tab_row(&tr("Settings")),
        heading_row(&tr("Place")),
        number_row("x", &tr("Left"), f64::from(element.x), 1, 0, (0.0, 6000.0)),
        number_row("y", &tr("Top"), f64::from(element.y), 1, 0, (0.0, 6000.0)),
        number_row("w", &tr("Width"), f64::from(element.w), 1, 0, (5.0, 4000.0)),
        number_row(
            "h",
            &tr("Height"),
            f64::from(element.h),
            1,
            0,
            (5.0, 4000.0),
        ),
        with_slider(
            number_row(
                "opacity",
                &tr("Opacity (%)"),
                f64::from(element.opacity) * 100.0,
                1,
                0,
                (10.0, 100.0),
            ),
            100.0,
        ),
        switch_row("snap", &tr("Snap to the grid"), element.snap),
        number_row(
            "grid",
            &tr("Grid size"),
            f64::from(element.grid),
            1,
            0,
            (1.0, f64::from(MOST_GRID)),
        ),
    ];
    match &element.look {
        Look::Value(look) => {
            let style = Style::ALL
                .iter()
                .position(|style| *style == look.style)
                .unwrap_or(0);
            let names: Vec<&str> = Style::ALL.iter().map(|style| style.name()).collect();
            if look.style != Style::Headline {
                rows.push(heading_row(&tr("Font")));
                rows.push(weight_row("weight", &tr("Font weight"), look.weight));
                rows.push(number_row(
                    "size",
                    &tr("Font size"),
                    f64::from(look.size),
                    1,
                    0,
                    (6.0, 200.0),
                ));
                rows.push(colour_row("colour", &tr("Text colour"), look.colour));
            }
            rows.push(tab_row(&tr("Display")));
            rows.push(drawn_picker_row(
                "style",
                &tr("Style"),
                &names,
                &Style::ALL.map(style_drawing),
                style,
            ));
            rows.push(switch_row(
                "show-title",
                &tr("Show the name"),
                look.show_title,
            ));
            rows.push(choice_row(
                "title-from",
                &tr("Name"),
                &TITLES.map(tr_static),
                usize::from(look.title.is_some()),
            ));
            if let Some(title) = &look.title {
                rows.push(text_row("title", &tr("Own name"), title));
            }
            rows.push(choice_row(
                "decimals",
                &tr("Decimal places"),
                &DECIMALS.map(tr_static),
                decimals_choice(look.decimals),
            ));
            if look.style != Style::Headline {
                rows.push(with_slider(
                    number_row(
                        "minutes",
                        // i18n: how far back the chart and the statistics of an element look
                        &tr("Minutes shown"),
                        f64::from(look.minutes),
                        1,
                        0,
                        (0.0, MOST_MINUTES),
                    ),
                    MOST_MINUTES,
                ));
            }
            match look.style {
                Style::Chart => {
                    rows.push(tab_row(look.style.name()));
                    range_rows(look, &mut rows);
                    rows.push(colour_row("line", &tr("Line"), look.line));
                    rows.push(with_slider(
                        number_row(
                            "line-width",
                            &tr("Line width"),
                            f64::from(look.line_width),
                            10,
                            1,
                            (1.0, 8.0),
                        ),
                        8.0,
                    ));
                    // i18n: the line at the side of a chart that its values are read off
                    rows.push(switch_row("y-axis", &tr("Value axis"), look.y_axis));
                    if look.y_axis {
                        rows.push(switch_row(
                            "y-labels",
                            &tr("Numbers at the side"),
                            look.y_labels,
                        ));
                    }
                    // i18n: the line below a chart that its times are read off
                    rows.push(switch_row("x-axis", &tr("Time axis"), look.x_axis));
                    if look.x_axis {
                        rows.push(switch_row("x-labels", &tr("Times below"), look.x_labels));
                        if look.x_labels {
                            rows.push(switch_row(
                                "staggered",
                                // i18n: a switch: the times below a chart have seconds and stand in two rows
                                &tr("With seconds, in two rows"),
                                look.staggered,
                            ));
                        }
                    }
                    rows.push(colour_row("axis", &tr("Axes"), look.axis));
                    rows.push(number_row(
                        "axis-size",
                        &tr("Font size of the axes"),
                        f64::from(look.axis_size),
                        1,
                        0,
                        (6.0, 100.0),
                    ));
                    rows.push(weight_row(
                        "axis-weight",
                        &tr("Font weight of the axes"),
                        look.axis_weight.unwrap_or(look.weight),
                    ));
                    rows.push(colour_row(
                        "axis-text",
                        &tr("Text of the axes"),
                        look.axis_text.unwrap_or_else(|| look.colour.faded(0.85)),
                    ));
                    rows.push(colour_row("grid", &tr("Grid lines"), look.grid));
                    rows.push(tab_row(&tr("Colours")));
                    if look.stops.is_empty() {
                        rows.push(colour_row("area-low", &tr("Fill"), look.area[0]));
                        rows.push(switch_row(
                            "area-blend",
                            &tr("Blend the fill upwards"),
                            look.area_blend,
                        ));
                        if look.area_blend {
                            rows.push(colour_row(
                                "area-high",
                                &tr("Fill at the top"),
                                look.area[1],
                            ));
                        }
                    }
                    looks::stop_rows(&mut rows, "stop", &look.stops, standing, 0, buttons);
                }
                Style::Bar => {
                    rows.push(tab_row(look.style.name()));
                    range_rows(look, &mut rows);
                    rows.push(switch_row("upright", &tr("Standing"), look.upright));
                    rows.push(switch_row("steps", &tr("In steps"), look.steps));
                    rows.push(switch_row(
                        "bar-value",
                        &tr("Write the value"),
                        look.bar_value,
                    ));
                    rows.push(with_slider(
                        number_row(
                            "thickness",
                            &tr("Thickness"),
                            f64::from(look.thickness),
                            1,
                            0,
                            (3.0, f64::from(element.h).max(3.0)),
                        ),
                        f64::from(element.h).max(3.0),
                    ));
                    rows.push(colour_row("border", &tr("Outline"), look.border));
                    rows.push(with_slider(
                        number_row(
                            "border-width",
                            &tr("Outline width"),
                            f64::from(look.border_width),
                            1,
                            0,
                            (0.0, 25.0),
                        ),
                        25.0,
                    ));
                    rows.push(colour_row(
                        "bar-back",
                        // i18n: the colour of the part of a bar the value does not reach
                        &tr("Unlit part"),
                        look.bar_back,
                    ));
                    rows.push(tab_row(&tr("Colours")));
                    if look.stops.is_empty() {
                        rows.push(colour_row("line", &tr("Bar colour"), look.line));
                    }
                    looks::stop_rows(&mut rows, "stop", &look.stops, standing, 0, buttons);
                }
                Style::Gauge => {
                    rows.push(tab_row(look.style.name()));
                    range_rows(look, &mut rows);
                    rows.push(refusing(number_row(
                        "sweep",
                        &tr("Angle"),
                        f64::from(look.sweep),
                        1,
                        0,
                        (f64::from(DIAL_SWEEP.0), f64::from(DIAL_SWEEP.1)),
                    )));
                    rows.push(number_row(
                        "major",
                        &tr("Numbered every"),
                        f64::from(look.major),
                        100,
                        2,
                        (0.0, 1.0e6),
                    ));
                    rows.push(number_row(
                        "minor",
                        &tr("Marked every"),
                        f64::from(look.minor),
                        100,
                        2,
                        (0.0, 1.0e6),
                    ));
                    rows.push(colour_row("needle", &tr("Needle"), look.needle));
                    rows.push(number_row(
                        "band-width",
                        // i18n: how far the colours of a dial reach in from its scale
                        &tr("Width of the colours"),
                        f64::from(look.band_width),
                        1,
                        0,
                        (1.0, 100.0),
                    ));
                    rows.push(switch_row(
                        "marker",
                        // i18n: a switch: a dial marks the stretch between the lowest
                        // i18n: and the highest value of the time its statistics cover
                        &tr("Mark lowest to highest"),
                        look.marker,
                    ));
                    if look.marker {
                        rows.push(colour_row(
                            "marker-colour",
                            &tr("Marker colour"),
                            look.marker_colour,
                        ));
                        rows.push(number_row(
                            "marker-width",
                            &tr("Marker width"),
                            f64::from(look.marker_width),
                            1,
                            0,
                            (1.0, 50.0),
                        ));
                    }
                    rows.push(tab_row(&tr("Colours")));
                    looks::stop_rows(
                        &mut rows,
                        "band",
                        &stops_of(&look.bands),
                        reaching,
                        0,
                        buttons,
                    );
                }
                Style::Headline | Style::Text => {}
            }
            if look.style != Style::Headline {
                value_rows(look, &mut rows);
            }
        }
        Look::Ring(look) => looks::ring_rows(look, &mut rows),
        Look::Number(look) => {
            rows.push(heading_row(&tr("Font")));
            rows.push(number_row(
                "size",
                &tr("Font size"),
                f64::from(look.size),
                1,
                0,
                (6.0, 200.0),
            ));
            rows.push(weight_row("weight", &tr("Font weight"), look.weight));
            rows.push(colour_row("colour", &tr("Colour"), look.colour));
            rows.push(tab_row(&tr("Display")));
            rows.push(choice_row(
                "decimals",
                &tr("Decimal places"),
                &DECIMALS.map(tr_static),
                decimals_choice(look.decimals),
            ));
            rows.push(switch_row(
                "show-value",
                &tr("Write the value"),
                look.show_value,
            ));
            rows.push(switch_row("unit", &tr("Write the unit"), look.unit));
            rows.push(choice_row(
                "align",
                &tr("Placed"),
                &ALIGNS.map(tr_static),
                align_number(look.align) as usize,
            ));
            rows.push(choice_row(
                "down",
                &tr("Placed from top to bottom"),
                &DOWNS.map(tr_static),
                align_number(look.down) as usize,
            ));
        }
        Look::Name(look) => {
            rows.push(heading_row(&tr("Font")));
            rows.push(number_row(
                "size",
                &tr("Font size"),
                f64::from(look.size),
                1,
                0,
                (6.0, 200.0),
            ));
            rows.push(weight_row("weight", &tr("Font weight"), look.weight));
            rows.push(colour_row("colour", &tr("Colour"), look.colour));
            rows.push(tab_row(&tr("Display")));
            rows.push(choice_row(
                "align",
                &tr("Placed"),
                &ALIGNS.map(tr_static),
                align_number(look.across) as usize,
            ));
            rows.push(choice_row(
                "down",
                &tr("Placed from top to bottom"),
                &DOWNS.map(tr_static),
                align_number(look.down) as usize,
            ));
        }
        Look::Fan { colour } => {
            rows.push(tab_row(&tr("Display")));
            rows.push(colour_row("colour", &tr("Colour"), *colour));
        }
        Look::LogChart {
            chart,
            refresh,
            background,
        } => {
            rows.push(looks::log_chart_background(*background));
            rows.push(tab_row(&tr("Display")));
            looks::log_chart_rows(*refresh, &mut rows);
            if charts.is_empty() {
                rows.push(super::props::note_row(&tr(
                    "There are no saved charts yet. Make one on the \"Analyze data\" page and \
                     save it in its chart manager.",
                )));
            } else {
                let names: Vec<&str> = charts.iter().map(String::as_str).collect();
                let chosen = names
                    .iter()
                    .position(|name| name == chart)
                    .unwrap_or(usize::MAX);
                rows.push(picker_row("chart", &tr("Chart selection"), &names, chosen));
            }
        }
        Look::Control {
            handle,
            to,
            label,
            control,
            face,
        } => {
            let position = match handle {
                Handle::Slider => 0,
                Handle::Button => 1,
                Handle::Switch => 2,
                Handle::Field => 3,
            };
            looks::face_font_rows(face, &mut rows);
            rows.push(tab_row(&tr("Display")));
            if inputs.is_empty() {
                rows.push(super::props::note_row(&tr(
                    "There are no input values yet. Make one on the \"Input Values\" page.",
                )));
            } else {
                let names: Vec<&str> = inputs.iter().map(|input| input.name.as_str()).collect();
                let chosen = inputs
                    .iter()
                    .position(|input| input.value == element.value && input.control == *control)
                    .unwrap_or(usize::MAX);
                rows.push(picker_row(
                    "input",
                    // i18n: a list of the input values and their controls
                    &tr("Input value and control"),
                    &names,
                    chosen,
                ));
            }
            let used = inputs
                .iter()
                .any(|input| !input.control.is_empty() && input.control == *control);
            if !used {
                rows.push(choice_row(
                    "handle",
                    &tr("Kind"),
                    &HANDLES.map(tr_static),
                    position,
                ));
            }
            rows.push(text_row("label", &tr("Label"), label));
            if !used && *handle == Handle::Button {
                rows.push(number_row(
                    "to",
                    &tr("Sets the value to"),
                    *to,
                    100,
                    2,
                    (-1.0e6, 1.0e6),
                ));
            }
            looks::face_rows(face, &mut rows);
        }
        Look::Drawing { code: Some(_), .. } => code_tab(&mut rows),
        Look::Drawing { node, .. } => {
            rows.push(tab_row(&tr("Display")));
            match &node.kind {
                NodeKind::Text(text) => {
                    let words = match text.parts.first() {
                        Some(Part::Words(words)) => words.first().map_or("", String::as_str),
                        _ => "",
                    };
                    if text.parts.len() == 1 && matches!(text.parts[0], Part::Words(_)) {
                        rows.push(text_row("words", &tr("Text"), words));
                    }
                    rows.push(number_row(
                        "size",
                        &tr("Font size"),
                        f64::from(text.size),
                        1,
                        0,
                        (6.0, 300.0),
                    ));
                    rows.push(colour_row("colour", &tr("Colour"), solid(&text.colour)));
                    rows.push(switch_row("bold", &tr("Bold"), text.bold));
                    rows.push(choice_row(
                        "align",
                        &tr("Placed"),
                        &ALIGNS.map(tr_static),
                        align_number(node.across) as usize,
                    ));
                }
                NodeKind::Rectangle | NodeKind::Ellipse => {
                    rows.push(colour_row("fill", &tr("Fill"), solid(&node.fill)));
                    rows.push(colour_row("stroke", &tr("Outline"), solid(&node.stroke)));
                    rows.push(number_row(
                        "stroke-width",
                        &tr("Outline width"),
                        f64::from(node.stroke_width),
                        1,
                        0,
                        (0.0, 50.0),
                    ));
                    if node.kind == NodeKind::Rectangle {
                        rows.push(number_row(
                            "radius",
                            &tr("Rounded corners"),
                            f64::from(node.radius),
                            1,
                            0,
                            (0.0, 500.0),
                        ));
                    }
                }
                NodeKind::Image { path } => {
                    rows.push(text_row("path", &tr("Picture file"), path));
                    rows.push(button_row("choose-picture", &tr("Choose a Picture…")));
                }
                NodeKind::Icon { name } => {
                    let names: Vec<&str> = icons::names().collect();
                    let position = names.iter().position(|known| known == name).unwrap_or(0);
                    rows.push(text_row("icon", &tr("Icon"), names[position]));
                    rows.push(colour_row("fill", &tr("Colour"), solid(&node.fill)));
                }
                _ => {
                    if matches!(node.fill, Some(Paint::Solid(_))) {
                        rows.push(colour_row("fill", &tr("Background"), solid(&node.fill)));
                    }
                    for (index, child) in node.children.iter().enumerate() {
                        if let Some(text) = sole_text(child) {
                            rows.push(number_row(
                                &format!("child{index}-size"),
                                // i18n: {0} is the number of a text inside a drawing
                                &trf("Font size {0}", &[&(index + 1)]),
                                f64::from(text.size),
                                1,
                                0,
                                (6.0, 300.0),
                            ));
                        }
                    }
                }
            }
            if matches!(
                node.kind,
                NodeKind::Layer
                    | NodeKind::Grid { .. }
                    | NodeKind::Stack { .. }
                    | NodeKind::Wrap { .. }
            ) {
                code_tab(&mut rows);
            }
        }
    }
    rows
}

fn value_rows(look: &ValueLook, rows: &mut Vec<PropRow>) {
    rows.push(tab_row(&tr("Statistics")));
    rows.push(switch_row(
        "statistics",
        &tr("Highest, lowest, average"),
        look.statistics,
    ));
    if look.statistics {
        let place = match look.statistics_place {
            StatisticsPlace::Right => 0,
            StatisticsPlace::Bottom => 1,
        };
        rows.push(choice_row(
            "statistics-place",
            &tr("Placed"),
            &STATISTICS_PLACES.map(tr_static),
            place,
        ));
        rows.push(number_row(
            "statistics-size",
            &tr("Font size"),
            f64::from(look.statistics_size),
            1,
            0,
            (6.0, 200.0),
        ));
        rows.push(weight_row(
            "statistics-weight",
            &tr("Font weight"),
            look.statistics_weight.unwrap_or(look.weight),
        ));
        rows.push(colour_row(
            "statistics-colour",
            &tr("Colour"),
            look.statistics_colour.unwrap_or(look.colour),
        ));
    }
    rows.push(tab_row(&tr("Background")));
    rows.push(choice_row(
        "background-from",
        &tr("Background"),
        &BACKGROUNDS.map(tr_static),
        usize::from(look.background != CARD),
    ));
    rows.push(colour_row("background", &tr("Colour"), look.background));
    rows.push(with_slider(
        number_row(
            "background-opacity",
            &tr("Opacity (%)"),
            f64::from(look.background.alpha()) / 2.55,
            1,
            0,
            (0.0, 100.0),
        ),
        100.0,
    ));
}

fn range_rows(look: &ValueLook, rows: &mut Vec<PropRow>) {
    let fixed = look.style != Style::Chart || look.range == ChartRange::Manual;
    if look.style == Style::Chart {
        let range = match look.range {
            ChartRange::Manual => 0,
            ChartRange::Auto => 1,
            ChartRange::AtLeast => 2,
        };
        rows.push(picker_row(
            "range",
            &tr("Range"),
            &RANGES.map(tr_static),
            range,
        ));
        if look.range == ChartRange::AtLeast {
            rows.push(number_row(
                "smallest",
                // i18n: how far a chart's value axis reaches at least above and
                // i18n: below the middle of the values shown
                &tr("Reach at least ±"),
                look.smallest,
                100,
                2,
                (0.01, 1.0e6),
            ));
        }
    }
    if fixed {
        rows.push(number_row(
            "low",
            &tr("From"),
            look.low,
            100,
            2,
            (-1.0e6, 1.0e6),
        ));
        rows.push(number_row(
            "high",
            &tr("To"),
            look.high,
            100,
            2,
            (-1.0e6, 1.0e6),
        ));
    }
    if look.style == Style::Chart && look.range == ChartRange::Manual {
        rows.push(switch_row(
            "grow",
            &tr("Widen to fit the values"),
            look.grow,
        ));
    }
}

fn reaching(number: usize) -> String {
    // i18n: {0} numbers a colour of a dial; the row holds
    // i18n: the value that colour reaches up to
    trf("Colour {0} up to", &[&number])
}

fn standing(number: usize) -> String {
    // i18n: {0} numbers a colour of a chart's fill or of a bar; the row holds
    // i18n: the value that colour stands at
    trf("Colour {0} at", &[&number])
}

fn stops_of(bands: &[Band]) -> Vec<Stop> {
    bands
        .iter()
        .map(|band| Stop {
            at: f64::from(band.to),
            colour: band.colour,
        })
        .collect()
}

fn readable_ground(ink: Colour) -> Colour {
    let light = 0.2126 * f32::from(ink.red())
        + 0.7152 * f32::from(ink.green())
        + 0.0722 * f32::from(ink.blue());
    if light > 110.0 {
        DARK_BACKGROUND
    } else {
        LIGHT_BACKGROUND
    }
}

fn shown_range(text: &str) -> Option<(f64, f64)> {
    let (low, high) = text.split_once(' ')?;
    Some((low.parse().ok()?, high.parse().ok()?))
}

fn set_property(element: &mut Element, key: &str, text: &str) -> bool {
    let before = element.clone();
    let number = text.trim().parse::<f64>().ok();
    let on = text.trim() == "1";
    let colour = Colour::parse(text);
    let choice = text.trim().parse::<usize>().ok();
    let hundredths = number.map(|value| value / 100.0);
    let own_title = |text: &str| {
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.chars().take(60).collect::<String>())
    };
    match (key, number) {
        ("x", Some(value)) => element.x = element.snapped(value as f32).max(0.0),
        ("y", Some(value)) => element.y = element.snapped(value as f32).max(0.0),
        ("snap", _) => element.snap = on,
        ("grid", Some(value)) => element.grid = (value as f32).clamp(1.0, MOST_GRID),
        ("w", Some(value)) => element.w = (value as f32).max(element.least().0),
        ("h", Some(value)) => element.h = (value as f32).max(element.least().1),
        ("opacity", Some(value)) => element.opacity = (value as f32 / 100.0).clamp(0.1, 1.0),
        _ => match &mut element.look {
            Look::Value(look) => match key {
                "style" => {
                    if let Some(style) = choice.and_then(|choice| Style::ALL.get(choice)) {
                        look.style = *style;
                    }
                }
                "show-title" => look.show_title = on,
                "title-from" => {
                    look.title = (choice == Some(1)).then(|| look.title.take().unwrap_or_default());
                }
                "title" => look.title = Some(own_title(text).unwrap_or_default()),
                "decimals" => look.decimals = choice.and_then(decimals_from),
                "size" => {
                    look.size = number
                        .map_or(look.size, |size| size as f32)
                        .clamp(6.0, 200.0)
                }
                "colour" => look.colour = colour.unwrap_or(look.colour),
                "weight" => look.weight = chosen_weight(choice, look.weight),
                "statistics-weight" => {
                    let current = look.statistics_weight.unwrap_or(look.weight);
                    look.statistics_weight = Some(chosen_weight(choice, current));
                }
                "axis-weight" => {
                    let current = look.axis_weight.unwrap_or(look.weight);
                    look.axis_weight = Some(chosen_weight(choice, current));
                }
                "background" => look.background = colour.unwrap_or(look.background),
                "background-from" => {
                    if choice == Some(0) {
                        look.background = CARD;
                    } else if look.background == CARD {
                        look.background = readable_ground(look.colour);
                    }
                }
                "background-opacity" => {
                    if let Some(percent) = number {
                        let alpha = (percent.clamp(0.0, 100.0) * 2.55).round() as u32;
                        look.background = Colour(look.background.0 & 0x00FF_FFFF | alpha << 24);
                    }
                }
                "statistics" => look.statistics = on,
                "statistics-place" => {
                    look.statistics_place = match choice {
                        Some(1) => StatisticsPlace::Bottom,
                        _ => StatisticsPlace::Right,
                    }
                }
                "statistics-size" => {
                    look.statistics_size = number
                        .map_or(look.statistics_size, |size| size as f32)
                        .clamp(6.0, 200.0)
                }
                "statistics-colour" => {
                    look.statistics_colour = colour.or(look.statistics_colour);
                }
                "range" => {
                    look.range = match choice {
                        Some(1) => ChartRange::Auto,
                        Some(2) => ChartRange::AtLeast,
                        _ => ChartRange::Manual,
                    }
                }
                "smallest" => {
                    look.smallest = hundredths.map_or(look.smallest, |reach| reach.max(0.01));
                }
                "area-blend" => look.area_blend = on,
                "x-axis" => look.x_axis = on,
                "y-axis" => look.y_axis = on,
                "axis-size" => {
                    look.axis_size = number
                        .map_or(look.axis_size, |size| size as f32)
                        .clamp(6.0, 100.0)
                }
                "axis-text" => look.axis_text = colour.or(look.axis_text),
                "thickness" => {
                    look.thickness = number
                        .map_or(look.thickness, |size| size as f32)
                        .clamp(3.0, element.h.max(3.0))
                }
                "border" => look.border = colour.unwrap_or(look.border),
                "border-width" => {
                    look.border_width = number
                        .map_or(look.border_width, |width| width as f32)
                        .clamp(0.0, 25.0)
                }
                "bar-back" => look.bar_back = colour.unwrap_or(look.bar_back),
                "low" => look.low = hundredths.unwrap_or(look.low),
                "high" => look.high = hundredths.unwrap_or(look.high),
                "grow" => look.grow = on,
                "minutes" => {
                    look.minutes =
                        number.map_or(look.minutes, |m| m.clamp(0.0, MOST_MINUTES) as u16)
                }
                "line" => look.line = colour.unwrap_or(look.line),
                "line-width" => {
                    look.line_width =
                        number.map_or(look.line_width, |w| (w / 10.0).clamp(1.0, 8.0) as f32);
                }
                "area-low" => look.area[0] = colour.unwrap_or(look.area[0]),
                "area-high" => look.area[1] = colour.unwrap_or(look.area[1]),
                "x-labels" => look.x_labels = on,
                "staggered" => look.staggered = on,
                "y-labels" => look.y_labels = on,
                "axis" => look.axis = colour.unwrap_or(look.axis),
                "grid" => look.grid = colour.unwrap_or(look.grid),
                "upright" => look.upright = on,
                "steps" => look.steps = on,
                "bar-value" => look.bar_value = on,
                "needle" => look.needle = colour.unwrap_or(look.needle),
                "band-width" => {
                    look.band_width = number.map_or(look.band_width, |w| w.clamp(1.0, 100.0) as f32)
                }
                "marker" => look.marker = on,
                "marker-colour" => look.marker_colour = colour.unwrap_or(look.marker_colour),
                "marker-width" => {
                    look.marker_width =
                        number.map_or(look.marker_width, |w| w.clamp(1.0, 50.0) as f32)
                }
                "sweep" => {
                    look.sweep = number.map_or(look.sweep, |angle| {
                        whole_degrees(angle, DIAL_SWEEP, look.sweep)
                    })
                }
                "major" => look.major = hundredths.map_or(look.major, |step| step.max(0.0) as f32),
                "minor" => look.minor = hundredths.map_or(look.minor, |step| step.max(0.0) as f32),
                _ => {
                    let range = shown_range(text).unwrap_or((look.low, look.high));
                    let first = match look.style {
                        Style::Chart => look.area[0],
                        _ => look.line,
                    };
                    let mut bands = stops_of(&look.bands);
                    if looks::set_stop(&mut look.stops, "stop", key, text, range, first) {
                    } else if looks::set_stop(&mut bands, "band", key, text, range, first) {
                        look.bands = bands
                            .into_iter()
                            .map(|stop| Band {
                                to: stop.at as f32,
                                colour: stop.colour,
                            })
                            .collect();
                    }
                }
            },
            Look::Ring(look) => looks::set_ring(look, key, text),
            Look::Number(look) => match key {
                "decimals" => look.decimals = choice.and_then(decimals_from),
                "show-value" => look.show_value = on,
                "unit" => look.unit = on,
                "size" => {
                    look.size = number.map_or(look.size, |size| size.clamp(6.0, 200.0) as f32)
                }
                "weight" => look.weight = chosen_weight(choice, look.weight),
                "colour" => look.colour = colour.unwrap_or(look.colour),
                "align" => {
                    look.align =
                        [Align::Start, Align::Centre, Align::End][choice.unwrap_or(0).min(2)];
                }
                "down" => {
                    look.down =
                        [Align::Start, Align::Centre, Align::End][choice.unwrap_or(1).min(2)];
                }
                _ => {}
            },
            Look::Name(look) => match key {
                "size" => {
                    look.size = number.map_or(look.size, |size| size.clamp(6.0, 200.0) as f32)
                }
                "weight" => look.weight = chosen_weight(choice, look.weight),
                "colour" => look.colour = colour.unwrap_or(look.colour),
                "align" => {
                    look.across =
                        [Align::Start, Align::Centre, Align::End][choice.unwrap_or(0).min(2)];
                }
                "down" => {
                    look.down =
                        [Align::Start, Align::Centre, Align::End][choice.unwrap_or(0).min(2)];
                }
                _ => {}
            },
            Look::Fan { colour: fan_colour } => {
                if key == "colour" {
                    *fan_colour = colour.unwrap_or(*fan_colour);
                }
            }
            Look::LogChart {
                chart,
                refresh,
                background,
            } => {
                if key == "chart" {
                    *chart = text.trim().to_string();
                } else {
                    looks::set_log_chart(refresh, background, key, text);
                }
            }
            Look::Control {
                handle,
                to,
                label,
                control: _,
                face,
            } => match key {
                "handle" => {
                    *handle = [
                        Handle::Slider,
                        Handle::Button,
                        Handle::Switch,
                        Handle::Field,
                    ][choice.unwrap_or(0).min(3)];
                }
                "label" => *label = text.trim().chars().take(40).collect(),
                "to" => *to = hundredths.unwrap_or(*to),
                _ => {
                    looks::set_face(face, key, text);
                }
            },
            Look::Drawing { node, .. } => {
                let paint = |colour: Option<Colour>, current: &Option<Paint>| match colour {
                    Some(colour) if colour.alpha() == 0 => None,
                    Some(colour) => Some(Paint::Solid(colour)),
                    None => current.clone(),
                };
                match key {
                    "fill" => node.fill = paint(colour, &node.fill),
                    "stroke" => {
                        node.stroke = paint(colour, &node.stroke);
                        if node.stroke.is_some() && node.stroke_width <= 0.0 {
                            node.stroke_width = 2.0;
                        }
                    }
                    "stroke-width" => {
                        node.stroke_width =
                            number.map_or(node.stroke_width, |w| w.clamp(0.0, 50.0) as f32)
                    }
                    "radius" => {
                        node.radius = number.map_or(node.radius, |r| r.clamp(0.0, 500.0) as f32)
                    }
                    "align" => {
                        node.across =
                            [Align::Start, Align::Centre, Align::End][choice.unwrap_or(0).min(2)];
                    }
                    "path" => {
                        if let NodeKind::Image { path } = &mut node.kind {
                            *path = text.trim().to_string();
                        }
                    }
                    "icon" => {
                        if let NodeKind::Icon { name } = &mut node.kind
                            && icons::names().any(|known| known == text.trim())
                        {
                            *name = text.trim().to_string();
                        }
                    }
                    _ => {
                        let child = key
                            .strip_prefix("child")
                            .and_then(|rest| rest.split_once('-'))
                            .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)));
                        if let Some((index, "size")) = child
                            && let Some(text) = node.children.get_mut(index).and_then(sole_text_mut)
                        {
                            text.size =
                                number.map_or(text.size, |size| size.clamp(6.0, 300.0) as f32);
                        } else if let Some(node_text) = sole_text_mut(node) {
                            match key {
                                "words" => {
                                    node_text.parts = vec![Part::Words(vec![text.to_string()])]
                                }
                                "size" => {
                                    node_text.size = number
                                        .map_or(node_text.size, |s| s.clamp(6.0, 300.0) as f32);
                                }
                                "colour" => {
                                    node_text.colour =
                                        colour.map(Paint::Solid).or(node_text.colour.take());
                                }
                                "bold" => node_text.bold = on,
                                _ => {}
                            }
                        }
                    }
                }
            }
        },
    }
    if let Look::Value(look) = &mut element.look
        && look.high <= look.low
    {
        look.high = look.low + 1.0;
    }
    if let Look::Ring(look) = &mut element.look
        && look.high <= look.low
    {
        look.high = look.low + 1.0;
    }
    *element != before
}

fn new_element(kind: i32, value: &str, colour: Colour) -> Option<Element> {
    let (size, look) = match kind {
        0 => ((230.0, 230.0), Look::Ring(RingLook::coloured())),
        2 => ((250.0, 150.0), {
            Look::Value(ValueLook {
                line: colour,
                area: [colour.faded(0.45), colour.faded(0.45)],
                area_blend: false,
                range: ChartRange::AtLeast,
                decimals: Some(1),
                statistics: true,
                ..ValueLook::default()
            })
        }),
        3 => ((430.0, 210.0), Look::Fan { colour }),
        7 => (
            (150.0, 50.0),
            Look::Number(NumberLook {
                decimals: Some(1),
                size: 22.0,
                down: Align::Start,
                ..NumberLook::default()
            }),
        ),
        8 => ((150.0, 50.0), Look::Name(NameLook::default())),
        20 => (
            (200.0, 40.0),
            Look::Drawing {
                node: {
                    let mut node = Node::words(&tr("Text"), 22.0);
                    if let NodeKind::Text(text) = &mut node.kind {
                        text.colour = Some(Paint::Solid(Colour::WHITE));
                    }
                    node.down = Align::Centre;
                    node
                },
                code: None,
            },
        ),
        21 => (
            (200.0, 100.0),
            Look::Drawing {
                node: Node {
                    kind: NodeKind::Rectangle,
                    fill: Some(Paint::Solid(colour)),
                    ..Node::default()
                },
                code: None,
            },
        ),
        22 => (
            (100.0, 100.0),
            Look::Drawing {
                node: Node {
                    kind: NodeKind::Ellipse,
                    fill: Some(Paint::Solid(colour)),
                    ..Node::default()
                },
                code: None,
            },
        ),
        23 => (
            (200.0, 150.0),
            Look::Drawing {
                node: Node {
                    kind: NodeKind::Image {
                        path: String::new(),
                    },
                    ..Node::default()
                },
                code: None,
            },
        ),
        24 => (
            (250.0, 150.0),
            Look::Drawing {
                node: Node::panel(CARD),
                code: Some(LayoutCode {
                    text: layout_code::START.to_string(),
                    ..LayoutCode::default()
                }),
            },
        ),
        25 => (
            (400.0, 250.0),
            Look::LogChart {
                chart: String::new(),
                refresh: 300,
                background: true,
            },
        ),
        30 => (
            (300.0, 80.0),
            Look::Control {
                handle: Handle::Slider,
                to: 0.0,
                label: String::new(),
                control: String::new(),
                face: ControlFace::default(),
            },
        ),
        _ => return None,
    };
    Some(Element::new((0.0, 0.0, size.0, size.1), value, look))
}

impl Controller {
    fn device_title(&self, id: &str, label: Option<&str>) -> Option<String> {
        if let Some((chip, key)) = id
            .strip_prefix("host/hwmon/")
            .and_then(|s| s.split_once('/'))
            && let Some((model, code)) = coldplate_engine::host::chip_code(chip)
            && let Some((driver, _)) = model.split_once("@usb-")
            && matches!(driver, "highflownext" | "farbwerk360")
        {
            let name = match (label, driver, key) {
                (Some(name), _, _) => name.to_owned(),
                (_, "highflownext", "flow1") => tr("Flow"),
                (_, "highflownext", "temp1") => tr("Coolant Temperature"),
                (_, "highflownext", "temp2") => tr("External Temperature"),
                (_, "highflownext", "quality2") => tr("Water Quality"),
                (_, "highflownext", "conductivity3") => tr("Conductivity"),
                (_, "highflownext", "power1") => tr("Dissipated Power"),
                (_, "farbwerk360", "temp1" | "temp2" | "temp3" | "temp4") => {
                    let number = &key[4..];
                    // i18n: the number of a temperature input on a farbwerk 360
                    trf("Temperature {0}", &[&number])
                }
                _ => return None,
            };
            return Some(format!("{name} · {code}"));
        }
        let (family, device, key) = device_value(id)?;
        if family == "aquaero-usb" {
            let title = if let Some(number) = key.strip_prefix("temp")
                && AQUAERO_ROWS.into_iter().any(|row| row.contains(&key))
            {
                // i18n: the number of a temperature input on an aquaero
                self.own_reading(id, trf("Input {0}", &[&number]))
            } else if let Some(label) = label {
                label.to_owned()
            } else {
                self.own_reading(id, coldplate_engine::aquaero::label(key)?)
            };
            return Some(format!("{title} · {}", &device[..6]));
        }
        let label = match (label, family, key) {
            (Some(name), _, _) => name,
            (None, "ampinel", _) => &usb_readings::label::<ampinel::Status>(key)?,
            (None, "farbwerk360", _) => &usb_readings::label::<farbwerk360::Status>(key)?,
            (None, "highflow-next", _) => &usb_readings::label::<highflow::Status>(key)?,
            (None, "aquastreamxt", "pump/max-speed") => &tr("Maximum pump speed"),
            (None, "aquastreamxt", "fan/output") => &tr("Fan output"),
            _ => key,
        };
        let Some(code) = self.device_code(family, device) else {
            return Some(label.to_owned());
        };
        Some(format!("{label} · {code}"))
    }

    fn device_code<'a>(&'a self, family: &str, device: &'a str) -> Option<&'a str> {
        if matches!(family, "quadro" | "aquaero-usb") {
            return Some(&device[..6]);
        }
        self.pages
            .device_codes
            .get(&format!("{family}/{device}/"))
            .map(String::as_str)
    }

    pub(super) fn reading_code<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        let (family, device, _) = device_value(id)?;
        self.device_code(family, device)
    }

    pub(super) fn missing_aquaero_title(&self, id: &str) -> Option<String> {
        id.strip_prefix("host/aquaero-usb/")?;
        self.device_title(id, None)
    }

    fn value_info(&self, id: &str) -> Option<&ValueInfo> {
        self.catalogue
            .iter()
            .chain(&self.unlisted)
            .find(|info| info.id == id)
    }

    pub fn set_starter_blocks(&mut self, blocks: usize) {
        self.pages.starter_blocks = blocks.max(1);
    }

    fn pages_global(&self) -> Option<crate::AppWindow> {
        self.window.upgrade()
    }

    pub(super) fn current_page(&self) -> usize {
        let current = self
            .window
            .upgrade()
            .map_or(0, |window| window.global::<Pages>().get_current());
        usize::try_from(current).unwrap_or(usize::MAX)
    }

    fn save_pages(&mut self) {
        if let Err(error) = self.pages.save() {
            self.problem(&trf("Cannot save the overview pages: {0}", &[&error]));
        }
        self.send_page_values();
    }

    pub(super) fn service_takes_page_values(&mut self, takes: bool) {
        self.pages.service_takes_values = takes;
        self.pages.values_sent = None;
        self.send_page_values();
    }

    fn send_page_values(&mut self) {
        if !self.pages.service_takes_values {
            return;
        }
        let values: Vec<PageValues> = self
            .pages
            .pages
            .iter()
            .map(|page| {
                let found = std::cell::RefCell::new(std::collections::BTreeSet::new());
                if let Ok(mut page) = serde_json::to_value(page) {
                    coldplate_engine::host::rename_in_json(&mut page, &|text| {
                        if text.starts_with("host/") {
                            found.borrow_mut().insert(text.to_string());
                        }
                        None
                    });
                }
                PageValues {
                    name: page.name.clone(),
                    values: found.into_inner().into_iter().collect(),
                }
            })
            .collect();
        if self.pages.values_sent.as_ref() != Some(&values) {
            self.send(
                Request::SetPageValues {
                    pages: values.clone(),
                },
                Awaiting::Other,
            );
            self.pages.values_sent = Some(values);
        }
    }

    pub(super) fn tell_newer_pages(&mut self) {
        if let Some(notice) = self.pages.newer_notice.take() {
            self.problem(&notice);
        }
    }

    pub(super) fn make_starter_page(&mut self) {
        if !self.pages.starter_pending || self.device.is_none() {
            return;
        }
        self.pages.starter_pending = false;
        if self.pages.current_on_disk() {
            let select = self.pages.pages.len() == 1 && self.pages.pages[0].elements.is_empty();
            self.push_starter_page(select);
        }
    }

    pub fn open_device_overview(&mut self, place: usize) {
        self.pages.requested_overview = Some(OverviewRequest::Place(place));
    }

    pub(super) fn resolve_device_overview(&mut self) -> bool {
        let mut coded = false;
        for device in &self.seen {
            if let Some(starter) = self.starter_source(device)
                && !matches!(starter.kind, DeviceKind::Quadro | DeviceKind::Aquaero)
            {
                let code = format!("{:08x}", coldplate_ipc::short_hash(&device.serial));
                coded |= self
                    .pages
                    .device_codes
                    .insert(starter.prefix, code)
                    .is_none();
            }
        }
        if let Some(OverviewRequest::Place(place)) = self.pages.requested_overview
            && let Some(device) = self.seen.iter().filter(|d| !d.supported).nth(place)
        {
            self.pages.requested_overview = Some(OverviewRequest::Device(
                device.product,
                super::settings::device_key(device),
            ));
        }
        coded
    }

    pub(super) fn overview_inventory_changed(&mut self) {
        self.pages.check_starters = true;
    }

    fn starter_source(&self, device: &coldplate_ipc::SeenDevice) -> Option<Starter> {
        if device.serial.is_empty()
            || self
                .seen
                .iter()
                .filter(|d| d.product == device.product && d.serial == device.serial)
                .count()
                != 1
        {
            return None;
        }
        let serial = &device.serial;
        let kind = match device.product {
            aquaero::USB_PRODUCT_ID => DeviceKind::Aquaero,
            quadro::USB_PRODUCT_ID => DeviceKind::Quadro,
            aquastream::USB_PRODUCT_ID => DeviceKind::Aquastream,
            aquastream_xt::USB_PRODUCT_ID => DeviceKind::AquastreamXt,
            farbwerk_usb::USB_PRODUCT_ID => DeviceKind::FarbwerkUsb,
            farbwerk360::USB_PRODUCT_ID => DeviceKind::Farbwerk360Usb,
            highflow::USB_PRODUCT_ID => DeviceKind::HighFlowNextUsb,
            highflow_usb::USB_PRODUCT_ID if highflow_usb::is_flow_meter(&device.name) => {
                DeviceKind::FlowMeter
            }
            aquaero4::USB_PRODUCT_ID if device.aquaero4.is_some() => DeviceKind::Aquaero4,
            poweradjust3::USB_PRODUCT_ID => DeviceKind::Poweradjust3,
            d5next::USB_PRODUCT_ID => DeviceKind::D5Next,
            leakshield::USB_PRODUCT_ID => DeviceKind::Leakshield,
            ampinel::USB_PRODUCT_ID => DeviceKind::Ampinel,
            _ => return None,
        };
        let model = device
            .aquaero
            .or(device.aquaero_monitor)
            .filter(|_| device.product == aquaero::USB_PRODUCT_ID)
            .and_then(|status| aquaero::Model::from_hardware(status.hardware));
        let source = match model {
            Some(model) => DeviceSource::aquaero_usb(serial, model.name()),
            None => DeviceSource::of_device(device.product, serial)?,
        };
        Some(Starter {
            name: source.name,
            prefix: source.prefix,
            other_prefix: self.linux_prefix(device),
            kind,
        })
    }

    fn linux_prefix(&self, device: &SeenDevice) -> Option<String> {
        let (driver, _) = linux_overview(device.product)?;
        if let Some((chip, _)) = self.linux_chip(device) {
            return Some(format!("{chip}/"));
        }
        let prefix = format!("{}/", linux_chip_id(device, driver)?);
        Some(
            self.pages
                .device_starters
                .iter()
                .find(|saved| saved.eq_ignore_ascii_case(&prefix))
                .cloned()
                .unwrap_or(prefix),
        )
    }

    fn available_starter(&self, device: &SeenDevice) -> Option<Starter> {
        let starter = self.starter_source(device)?;
        if device.unreachable || !device.reading_problem().is_empty() {
            return None;
        }
        if matches!(starter.kind, DeviceKind::Aquaero) {
            let status = device.aquaero.or(device.aquaero_monitor)?;
            return (self.play.service.monitor.aquaero
                && status.structure == aquaero::STRUCTURE_VERSION
                && aquaero::Model::from_hardware(status.hardware).is_some()
                && self
                    .host_sensors
                    .iter()
                    .any(|sensor| sensor.id.starts_with(&starter.prefix)))
            .then_some(starter);
        }
        if !matches!(starter.kind, DeviceKind::Quadro)
            && (!self.play.service.monitor.boards
                || device
                    .hwmon
                    .as_ref()
                    .is_some_and(|s| !s.usb_problem.is_empty()))
        {
            return None;
        }
        Some(starter)
    }

    fn automatic_starter(&self, device: &SeenDevice) -> Option<Starter> {
        if linux_overview(device.product).is_some()
            && let Some(linux) = self.linux_starter(device)
        {
            if self.starter_live(&linux) {
                return Some(linux);
            }
            return self.available_starter(device).or(Some(linux));
        }
        self.available_starter(device)
    }

    fn starter_live(&self, starter: &Starter) -> bool {
        let raw = |key: &str| self.reading_raw(&format!("host/{}{key}", starter.prefix));
        match starter.kind {
            DeviceKind::Aquaero => AQUAERO_ROWS
                .into_iter()
                .flatten()
                .any(|key| raw(key).is_some()),
            DeviceKind::Quadro
            | DeviceKind::D5Next
            | DeviceKind::Aquastream
            | DeviceKind::FarbwerkUsb
            | DeviceKind::Farbwerk360Usb
            | DeviceKind::FlowMeter
            | DeviceKind::HighFlowNextUsb
            | DeviceKind::Poweradjust3
            | DeviceKind::AquastreamXt => raw("firmware").is_some_and(|v| v > 0.0),
            DeviceKind::Aquaero4 => raw("set-power/fan1").is_some(),
            DeviceKind::Farbwerk360Linux => (1..=4).any(|n| raw(&format!("temp{n}")).is_some()),
            DeviceKind::HighFlowNextLinux(ref values) => ["flow1", "temp1", "temp2"]
                .iter()
                .chain(values)
                .any(|key| raw(key).is_some()),
            DeviceKind::LinuxMeter => true,
            DeviceKind::Leakshield => ["pressure", "target", "minimum", "maximum"]
                .iter()
                .all(|key| raw(key).is_some()),
            DeviceKind::Ampinel => ["power", "current", "voltage"]
                .iter()
                .all(|key| raw(key).is_some()),
        }
    }

    fn append_device_page(&mut self, starter: &Starter) {
        let prefix = format!("host/{}", starter.prefix);
        let elements = match starter.kind {
            DeviceKind::Aquaero => starter_aquaero(&prefix),
            DeviceKind::Quadro => starter_quadro(&prefix),
            DeviceKind::D5Next => starter_pump(
                &prefix,
                "flow",
                &["supply12", "supply5", "starts", "alarms"],
            ),
            DeviceKind::Aquastream => {
                starter_pump(&prefix, "flow", &["external", "pressure", "firmware"])
            }
            DeviceKind::AquastreamXt => {
                let keys: &[&str] = if self.info(&format!("{prefix}pump/max-speed")).is_some() {
                    &["controller", "pump/max-speed", "firmware"]
                } else {
                    &["controller", "firmware"]
                };
                starter_pump(&prefix, "external", keys)
            }
            DeviceKind::Farbwerk360Usb => starter_farbwerk360(&prefix, false),
            DeviceKind::Farbwerk360Linux => starter_farbwerk360(&prefix, true),
            DeviceKind::HighFlowNextLinux(ref values) => starter_high_flow_next(&prefix, values),
            DeviceKind::HighFlowNextUsb => starter_high_flow_next_usb(&prefix),
            DeviceKind::LinuxMeter => starter_flow_meter(&prefix, true),
            DeviceKind::FarbwerkUsb => starter_farbwerk_usb(&prefix),
            DeviceKind::FlowMeter => starter_flow_meter(&prefix, false),
            DeviceKind::Poweradjust3 => starter_poweradjust3(&prefix),
            DeviceKind::Aquaero4 => {
                let connected: Vec<_> = (1..=6)
                    .map(|n| format!("temp{n}"))
                    .filter(|key| self.info(&format!("{prefix}{key}")).is_some())
                    .collect();
                starter_aquaero4(&prefix, &connected)
            }
            DeviceKind::Leakshield => starter_leakshield(&prefix),
            DeviceKind::Ampinel => starter_ampinel(&prefix),
        };
        let name = starter
            .name
            .strip_prefix("aquastream ")
            .unwrap_or(&starter.name);
        self.append_starter(name, elements);
        if !matches!(starter.kind, DeviceKind::LinuxMeter) {
            self.pages
                .device_starters
                .extend(starter.prefixes().cloned());
        }
    }

    fn device_page(&self, source: &str) -> Option<usize> {
        let prefix = format!("host/{source}");
        self.pages
            .pages
            .iter()
            .enumerate()
            .rev()
            .map(|(index, page)| {
                let count = page
                    .elements
                    .iter()
                    .filter(|e| e.value.starts_with(&prefix))
                    .count();
                (index, count)
            })
            .max_by_key(|&(_, count)| count)
            .filter(|&(_, count)| count > 0)
            .map(|(index, _)| index)
    }

    pub(super) fn check_device_pages(&mut self) {
        if !std::mem::take(&mut self.pages.check_starters) || !self.pages.auto_starters {
            return;
        }
        let mut added = false;
        for index in 0..self.seen.len() {
            let device = &self.seen[index];
            if device.serial.is_empty() {
                continue;
            }
            let Some(starter) = self.automatic_starter(device) else {
                continue;
            };
            if !starter
                .prefixes()
                .any(|prefix| self.pages.device_starters.contains(prefix))
            {
                if !self.starter_live(&starter) {
                    self.pages.check_starters = true;
                    continue;
                }
                if !added && !self.pages.current_on_disk() {
                    return;
                }
                if self.pages.pages.iter().any(|page| starter.already_on(page)) {
                    self.pages
                        .device_starters
                        .extend(starter.prefixes().cloned());
                } else {
                    self.append_device_page(&starter);
                }
                added = true;
            }
        }
        if added {
            self.save_pages();
            self.refresh_pages();
        }
        if let Some(OverviewRequest::Device(product, ref identity)) = self.pages.requested_overview
        {
            let mut matching = self
                .seen
                .iter()
                .filter(|d| d.product == product && super::settings::device_key(d) == *identity);
            let Some(device) = matching.next().filter(|_| matching.next().is_none()) else {
                self.pages.requested_overview = None;
                return;
            };
            if !self
                .window
                .upgrade()
                .is_some_and(|window| window.get_page() == crate::Page::Overview)
            {
                self.pages.requested_overview = None;
                return;
            }
            let linux = linux_overview(device.product)
                .and_then(|_| self.linux_chip(device))
                .map(|(chip, _)| format!("{chip}/"));
            let usb = self.starter_source(device);
            let prefixes = || linux.iter().chain(usb.iter().flat_map(Starter::prefixes));
            if let Some(index) = prefixes().find_map(|prefix| self.device_page(prefix)) {
                self.show_page(index as i32);
            } else if prefixes().any(|prefix| self.pages.device_starters.contains(prefix)) {
                self.pages.requested_overview = None;
            }
        }
    }

    fn linux_chip<'a>(&self, device: &'a SeenDevice) -> Option<(&'a str, &'static str)> {
        let linux = device.hwmon.as_ref()?;
        let (driver, name) = match device.product {
            highflow_usb::USB_PRODUCT_ID
                if !linux.usb_problem.is_empty()
                    && (highflow_usb::is_generic_mps(&device.name)
                        || (device.serial.is_empty()
                            && highflow_usb::is_flow_meter(&device.name))) =>
            {
                ("highflow", "MPS Linux")
            }
            _ => linux_overview(device.product)?,
        };
        let chip = &linux.chip;
        let expected = linux_chip_id(device, driver)?;
        if !chip.eq_ignore_ascii_case(&expected)
            || self
                .seen
                .iter()
                .filter(|d| {
                    d.product == device.product
                        && ((!device.serial.is_empty() && d.serial == device.serial)
                            || d.hwmon
                                .as_ref()
                                .is_some_and(|s| s.chip.eq_ignore_ascii_case(chip)))
                })
                .count()
                != 1
        {
            return None;
        }
        Some((chip, name))
    }

    fn linux_starter(&self, device: &SeenDevice) -> Option<Starter> {
        if !self.play.service.monitor.boards {
            return None;
        }
        let (chip, name) = self.linux_chip(device)?;
        let (_, code) = coldplate_engine::host::chip_code(chip)?;
        let channel = |key: &str, unit: Unit| {
            let id = format!("{chip}/{key}");
            let mut found = self.host_sensors.iter().filter(|sensor| sensor.id == id);
            match found.next() {
                None => Some(false),
                Some(sensor) if sensor.unit == unit && found.next().is_none() => Some(true),
                _ => None,
            }
        };
        let kind = if device.product == farbwerk360::USB_PRODUCT_ID {
            let mut physical = false;
            for n in 1..=4 {
                physical |= channel(&format!("temp{n}"), Unit::Celsius)?;
            }
            if !physical {
                return None;
            }
            DeviceKind::Farbwerk360Linux
        } else {
            if !channel("flow1", Unit::LitrePerHour)? || !channel("temp1", Unit::Celsius)? {
                return None;
            }
            let external = channel("temp2", Unit::Celsius)?;
            if device.product == highflow_usb::USB_PRODUCT_ID {
                external.then_some(DeviceKind::LinuxMeter)?
            } else {
                let extras = [
                    ("quality2", Unit::Percent),
                    ("conductivity3", Unit::Rational),
                    ("power1", Unit::Watt),
                ]
                .into_iter()
                .filter_map(|(key, unit)| channel(key, unit).unwrap_or(false).then_some(key))
                .collect();
                DeviceKind::HighFlowNextLinux(extras)
            }
        };
        Some(Starter {
            name: format!("{name} {code}"),
            prefix: format!("{chip}/"),
            other_prefix: self.starter_source(device).map(|usb| usb.prefix),
            kind,
        })
    }

    pub(super) fn can_add_aquaero_page(&self, device: &SeenDevice) -> bool {
        device.product == aquaero::USB_PRODUCT_ID
            && self
                .available_starter(device)
                .is_some_and(|s| self.starter_live(&s))
    }

    pub(super) fn can_add_linux_page(&self, device: &SeenDevice) -> bool {
        self.linux_starter(device)
            .is_some_and(|s| self.starter_live(&s))
    }

    pub(super) fn add_linux_page(&mut self, identity: &str, prefix: &str) {
        self.add_selected_page(identity, |this, d| {
            this.linux_starter(d)
                .filter(|s| format!("host/{}", s.prefix) == prefix)
        });
    }

    pub(super) fn add_device_page(&mut self, identity: &str, serial: &str, usb_id: &str) {
        self.add_selected_page(identity, |this, d| {
            this.available_starter(d)
                .filter(|_| d.serial == serial && format!("0c70:{:04x}", d.product) == usb_id)
        });
    }

    fn add_selected_page(
        &mut self,
        identity: &str,
        source: impl FnOnce(&Self, &SeenDevice) -> Option<Starter>,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        if !app.get_service_connected()
            || app.get_saving_setup()
            || !app.get_setup_review().is_empty()
        {
            return;
        }
        let Some(starter) = self
            .seen
            .iter()
            .filter(|d| !d.supported)
            .nth(app.get_other_selected() as usize)
            .filter(|d| super::settings::device_key(d) == identity)
            .and_then(|device| source(self, device))
            .filter(|starter| self.starter_live(starter))
        else {
            self.problem(&tr(
                "Wait for readings from this device before adding an overview page.",
            ));
            return;
        };
        self.append_device_page(&starter);
        self.save_pages();
        window.set_page(crate::Page::Overview);
        self.show_page(self.pages.pages.len() as i32 - 1);
    }

    fn push_starter_page(&mut self, select: bool) {
        let mut elements = Vec::new();
        for block in 0..self.pages.starter_blocks {
            let (column, row) = ((block % 2) as f32, (block / 2) as f32);
            elements.extend(starter_octo(1670.0 * column, 890.0 * row));
        }
        self.append_starter(&self.device_name(), elements);
        if select {
            let index = self.pages.pages.len() - 1;
            if let Some(window) = self.window.upgrade() {
                window.global::<Pages>().set_current(index as i32);
            }
            self.apply_lock();
            self.clear_selection();
        }
        self.save_pages();
    }

    fn append_starter(&mut self, device: &str, elements: Vec<Element>) {
        let name = (1..)
            .map(|number| {
                if number == 1 {
                    device.to_owned()
                } else {
                    format!("{device} {number}")
                }
            })
            .find(|name| self.pages.pages.iter().all(|page| &page.name != name))
            .expect("there is always an unused number");
        self.pages.pages.push(PageDef::new(&name, elements));
    }

    pub(super) fn add_starter_page(&mut self) {
        if self.device.is_none() && self.play.ui.known_device.is_empty() {
            self.problem(&tr(
                "Connect an OCTO first. For another device, choose Add Overview Page on its System page.",
            ));
            return;
        }
        self.pages.requested_overview = None;
        self.push_starter_page(true);
        self.refresh_pages();
        if let Some(window) = self.window.upgrade() {
            window.set_page(crate::Page::Overview);
        }
    }

    fn clear_selection(&mut self) {
        self.pages.place_next = None;
        self.pages.selection.clear();
        self.close_settings();
    }

    pub(super) fn show_page(&mut self, index: i32) {
        self.page_name_settled();
        self.pages.requested_overview = None;
        if let Some(window) = self.window.upgrade() {
            let pages = window.global::<Pages>();
            if pages.get_current() != index {
                self.pages.invalidate_imports();
                pages.set_current(index);
            }
        }
        self.apply_lock();
        self.clear_selection();
        self.refresh_pages();
    }

    pub(super) fn add_page(&mut self) {
        self.page_name_settled();
        // i18n: the name a new overview page starts out with
        let mut page = PageDef::new(&tr("Page"), Vec::new());
        page.unlocked = true;
        self.pages.requested_overview = None;
        self.pages.pages.push(page);
        if let Some(window) = self.window.upgrade() {
            let pages = window.global::<Pages>();
            pages.set_current(self.pages.pages.len() as i32 - 1);
        }
        self.apply_lock();
        self.clear_selection();
        self.save_pages();
        self.refresh_pages();
    }

    pub(super) fn delete_page(&mut self) {
        self.pages.renaming = None;
        let current = self.current_page();
        if current >= self.pages.pages.len() {
            return;
        }
        let on_desktop = self.page_on_desktop();
        self.pages.requested_overview = None;
        self.pages.invalidate_imports();
        self.pages.pages.remove(current);
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_current(-1);
        }
        self.apply_lock();
        self.clear_selection();
        self.save_pages();
        self.refresh_pages();
        self.follow_desktop_page(on_desktop, |index| {
            (index != current).then(|| index - usize::from(index > current))
        });
    }

    pub(super) fn rename_page(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let current = self.current_page();
        let on_desktop = self.page_on_desktop();
        let renaming = self.pages.renaming.as_ref();
        if renaming.is_none_or(|renaming| renaming.index != current) {
            self.page_name_settled();
            let was = self.pages.pages[current].name.clone();
            self.pages.renaming = Some(Renaming {
                index: current,
                alone: self.only_page_called(current, &was),
                was,
            });
        }
        self.pages.pages[current].name = name.chars().take(40).collect();
        self.save_pages();
        self.refresh_pages();
        self.follow_desktop_page(on_desktop, Some);
    }

    fn only_page_called(&self, index: usize, name: &str) -> bool {
        let pages = self.pages.pages.iter().map(|page| page.name.as_str());
        let mut both = pages.zip(self.page_labels()).enumerate();
        both.all(|(at, (own, label))| {
            if at == index {
                label == name
            } else {
                own != name && label != name
            }
        })
    }

    pub(super) fn page_name_settled(&mut self) {
        let Some(renaming) = self.pages.renaming.take() else {
            return;
        };
        let Some(now) = self.pages.pages.get(renaming.index) else {
            return;
        };
        let now = now.name.clone();
        if renaming.was == now
            || !renaming.alone
            || !self.only_page_called(renaming.index, &now)
            || !self.settings_arrived
            || self.protocol < coldplate_ipc::PAGE_RENAME_SINCE
        {
            return;
        }
        if let Err(error) = self.pages.save() {
            self.problem(&trf("Cannot save the overview pages: {0}", &[&error]));
            self.pages.renaming = Some(renaming);
            return;
        }
        self.pages.rename_refused = false;
        self.send(
            Request::RenameOverviewPage {
                from: renaming.was,
                to: now,
            },
            Awaiting::PageRename,
        );
    }

    pub(super) fn page_rename_answered(&mut self, refused: bool) {
        self.pages.rename_refused |= refused;
    }

    pub fn page_rename_waits(&self) -> bool {
        let rename = |awaiting: &Awaiting| matches!(awaiting, Awaiting::PageRename);
        self.awaiting.iter().any(rename)
    }

    pub fn page_rename_refused(&mut self) -> bool {
        std::mem::take(&mut self.pages.rename_refused)
    }

    pub(super) fn move_page(&mut self, index: i32, by: i32) {
        self.page_name_settled();
        self.pages.renaming = None;
        let count = self.pages.pages.len();
        let Some(from) = usize::try_from(index).ok().filter(|from| *from < count) else {
            return;
        };
        let Some(to) = from
            .checked_add_signed(by as isize)
            .filter(|to| *to < count)
        else {
            return;
        };
        let on_desktop = self.page_on_desktop();
        self.pages.requested_overview = None;
        self.pages.pages.swap(from, to);
        let follows = |index: usize| {
            if index == from {
                to
            } else if index == to {
                from
            } else {
                index
            }
        };
        if let Some(window) = self.window.upgrade() {
            let pages = window.global::<Pages>();
            if let Ok(current) = usize::try_from(pages.get_current()) {
                pages.set_current(follows(current) as i32);
            }
        }
        self.save_pages();
        self.refresh_pages();
        self.follow_desktop_page(on_desktop, |index| Some(follows(index)));
    }

    pub(super) fn fan_source(&self, value: &str) -> bool {
        match Source::parse(value, &self.host_sensors, &self.host_sources) {
            Some(Source::Fan(_, FanValue::Speed)) => true,
            Some(Source::Host(index)) => {
                device_speed(value).is_some()
                    && self.host_sensors[index].unit == coldplate_ipc::Unit::Rpm
            }
            _ => false,
        }
    }

    pub(super) fn add_element(&mut self, kind: i32, value: &str) {
        const COLOURS: [Colour; 8] = crate::pages::model::SERIES;
        let current = self.current_page();
        let elements = &self.pages.pages[current].elements;
        let colour = COLOURS[elements.len() % COLOURS.len()];
        let Some(mut element) = new_element(kind, value, colour) else {
            return;
        };
        if matches!(element.look, Look::Fan { .. }) && !self.fan_source(value) {
            self.problem(&tr(
                "Choose a fan speed from an OCTO, QUADRO or poweradjust 3, or a pump or fan speed from a D5 NEXT, aquastream or aquaero. For aquaero, choose a folder with a device code.",
            ));
            return;
        }
        if let Look::LogChart { chart, .. } = &mut element.look {
            *chart = self
                .data
                .chart_names()
                .into_iter()
                .next()
                .unwrap_or_default();
        }
        if let Some(info) = self.catalogue.iter().find(|info| info.id == value) {
            match &mut element.look {
                Look::Value(look) => {
                    look.high = info.scale;
                    let numbered = render::axis_values(look.low, look.high, 5);
                    if let [first, second, ..] = numbered[..] {
                        look.major = (second - first) as f32;
                        look.minor = look.major / 2.0;
                    }
                }
                Look::Ring(look) => {
                    let stretch = info.scale / look.high;
                    for stop in look.stops.iter_mut().chain(look.track_stops.iter_mut()) {
                        stop.at *= stretch;
                    }
                    look.high = info.scale;
                }
                _ => {}
            }
        }
        let Some(window) = self.pages_global() else {
            return;
        };
        let pages = window.global::<Pages>();
        (element.x, element.y) = self.pages.place_next.take().unwrap_or_default();
        element.grid = self.pages.pages[current].grid;
        self.pages.pages[current].elements.push(element.clone());
        let index = self.pages.pages[current].elements.len() - 1;
        self.pages.selection = vec![index];
        self.pages.settings = Some(ElementSettings {
            index,
            code: CodeDraft::of(&element),
            before: element.clone(),
            draft: Some(element),
        });
        self.start_code();
        pages.set_settings_tab(0);
        self.save_pages();
        self.refresh_elements();
        pages.set_settings_open(true);
        pages.set_added(pages.get_added().wrapping_add(1));
    }

    pub(super) fn open_settings(&mut self) {
        let current = self.current_page();
        let [index] = self.pages.selection[..] else {
            return;
        };
        let Some(element) = self.pages.pages[current].elements.get(index) else {
            return;
        };
        self.pages.settings = Some(ElementSettings {
            index,
            code: CodeDraft::of(element),
            before: element.clone(),
            draft: None,
        });
        self.start_code();
        self.show_settings_tab(0);
        if let Some(window) = self.pages_global() {
            let pages = window.global::<Pages>();
            pages.set_settings_open(true);
        }
    }

    pub(super) fn finish_settings(&mut self, keep: bool) {
        if keep {
            self.take_code();
        }
        let settings = self.pages.settings.take();
        self.close_settings();
        let Some(settings) = settings else {
            return;
        };
        let element = match (keep, settings.draft) {
            (true, Some(draft)) => Some(draft),
            (false, None) => Some(settings.before),
            _ => None,
        };
        let current = self.current_page();
        if let Some(element) = element
            && let Some(place) = self.pages.pages[current].elements.get_mut(settings.index)
            && *place != element
        {
            *place = element;
            self.pages.unsaved = true;
            self.refresh_elements();
        }
        self.edit_finished();
    }

    fn close_settings(&mut self) {
        self.pages.settings = None;
        if let Some(window) = self.pages_global() {
            window.global::<Pages>().set_settings_open(false);
        }
    }

    fn edited_element(&self) -> Option<&Element> {
        if let Some(draft) = self
            .pages
            .settings
            .as_ref()
            .and_then(|it| it.draft.as_ref())
        {
            return Some(draft);
        }
        let index = self.pages.selection.last()?;
        self.pages.pages[self.current_page()].elements.get(*index)
    }

    fn store_edited(&mut self, element: Element) {
        if let Some(draft) = self
            .pages
            .settings
            .as_mut()
            .and_then(|it| it.draft.as_mut())
        {
            *draft = element;
            self.refresh_properties();
            return;
        }
        let current = self.current_page();
        let Some(place) = self
            .pages
            .selection
            .last()
            .and_then(|index| self.pages.pages[current].elements.get_mut(*index))
        else {
            return;
        };
        let bound = place.value != element.value;
        *place = element;
        if self.pages.settings.is_some() {
            self.pages.unsaved = true;
            if bound {
                self.send_page_values();
            }
        } else {
            self.save_pages();
        }
        self.refresh_elements();
    }

    pub(super) fn show_settings_tab(&mut self, tab: i32) {
        if let Some(window) = self.pages_global() {
            window.global::<Pages>().set_settings_tab(tab);
        }
        self.refresh_properties();
    }

    pub(super) fn select(&mut self, index: i32, extend: bool) {
        self.pages.place_next = None;
        let count = self.pages.pages[self.current_page()].elements.len();
        let index = usize::try_from(index).ok().filter(|index| *index < count);
        let selection = &mut self.pages.selection;
        match (index, extend) {
            (None, _) => selection.clear(),
            (Some(index), false) => *selection = vec![index],
            (Some(index), true) => {
                if let Some(position) = selection.iter().position(|selected| *selected == index) {
                    selection.remove(position);
                } else {
                    selection.push(index);
                }
            }
        }
        self.refresh_elements();
    }

    pub(super) fn move_selected(&mut self, dx: f32, dy: f32) {
        let current = self.current_page();
        let Some(&lead) = self.pages.selection.last() else {
            return;
        };
        let elements = &mut self.pages.pages[current].elements;
        let Some(leading) = elements.get(lead) else {
            return;
        };
        let shift = (
            leading.snapped(leading.x + dx) - leading.x,
            leading.snapped(leading.y + dy) - leading.y,
        );
        self.shift_selected(shift);
    }

    fn shift_selected(&mut self, mut shift: (f32, f32)) {
        let current = self.current_page();
        let elements = &mut self.pages.pages[current].elements;
        for &index in &self.pages.selection {
            if let Some(element) = elements.get(index) {
                shift.0 = shift.0.max(-element.x);
                shift.1 = shift.1.max(-element.y);
            }
        }
        if shift == (0.0, 0.0) {
            return;
        }
        self.pages.unsaved = true;
        for &index in &self.pages.selection {
            let Some(element) = elements.get_mut(index) else {
                continue;
            };
            element.x += shift.0;
            element.y += shift.1;
            if let Some(mut drawn) = self.pages.element_model.row_data(index) {
                drawn.x = element.x;
                drawn.y = element.y;
                self.pages.element_model.set_row_data(index, drawn);
            }
        }
        self.refresh_properties();
    }

    pub(super) fn resize_element(&mut self, index: i32, w: f32, h: f32) {
        let current = self.current_page();
        let Some(element) = usize::try_from(index)
            .ok()
            .and_then(|index| self.pages.pages[current].elements.get_mut(index))
        else {
            return;
        };
        let (least_w, least_h) = element.least();
        let (w, h) = (
            element.snapped(w).max(least_w),
            element.snapped(h).max(least_h),
        );
        if (element.w, element.h) == (w, h) {
            return;
        }
        (element.w, element.h) = (w, h);
        self.pages.unsaved = true;
        self.refresh_elements();
    }

    fn selected_sorted(&self) -> Vec<usize> {
        let mut selected = self.pages.selection.clone();
        selected.sort_unstable();
        selected.dedup();
        selected
    }

    pub(super) fn delete_selected(&mut self) {
        let current = self.current_page();
        let selected = self.selected_sorted();
        let elements = &mut self.pages.pages[current].elements;
        for index in selected.into_iter().rev() {
            if index < elements.len() {
                elements.remove(index);
            }
        }
        self.clear_selection();
        self.save_pages();
        self.refresh_elements();
    }

    pub(super) fn duplicate_selected(&mut self) {
        let current = self.current_page();
        let selected = self.selected_sorted();
        let elements = &mut self.pages.pages[current].elements;
        let mut copies = Vec::new();
        for index in selected {
            if let Some(element) = elements.get(index) {
                let mut copy = element.clone();
                copy.x += copy.grid;
                copy.y += copy.grid;
                copies.push(copy);
            }
        }
        let first = elements.len();
        elements.extend(copies);
        self.pages.selection = (first..elements.len()).collect();
        self.save_pages();
        self.refresh_elements();
    }

    pub(super) fn restack_selected(&mut self, to_front: bool) {
        let current = self.current_page();
        let selected = self.selected_sorted();
        if selected.is_empty() {
            return;
        }
        let elements = std::mem::take(&mut self.pages.pages[current].elements);
        let (mut chosen, mut rest) = (Vec::new(), Vec::new());
        for (index, element) in elements.into_iter().enumerate() {
            if selected.binary_search(&index).is_ok() {
                chosen.push(element);
            } else {
                rest.push(element);
            }
        }
        let count = chosen.len();
        let page = &mut self.pages.pages[current].elements;
        if to_front {
            let first = rest.len();
            *page = rest;
            page.extend(chosen);
            self.pages.selection = (first..first + count).collect();
        } else {
            *page = chosen;
            page.extend(rest);
            self.pages.selection = (0..count).collect();
        }
        self.save_pages();
        self.refresh_elements();
    }

    pub(super) fn set_element_property(&mut self, key: &str, text: &str) {
        let Some(element) = self.edited_element().cloned() else {
            return;
        };
        let chosen = text.trim().parse::<usize>().ok();
        let text = match key {
            "input" => {
                let offered = self.offered_inputs(&element);
                let Some(input) = chosen.and_then(|at| offered.into_iter().nth(at)) else {
                    return;
                };
                let mut element = element;
                if let Look::Control { control, .. } = &mut element.look {
                    *control = input.control;
                }
                self.bind(element, &input.value);
                return;
            }
            "stop-add" => self
                .chart_range_shown(&element)
                .map_or_else(String::new, |(low, high)| format!("{low} {high}")),
            "chart" => {
                match chosen.and_then(|place| self.data.chart_names().into_iter().nth(place)) {
                    Some(name) => name,
                    None => return,
                }
            }
            _ => text.to_string(),
        };
        let conversion = self.conversion_of(&element);
        let mut edited = match conversion {
            Some(conversion) => element.in_shown_units(conversion),
            None => element.clone(),
        };
        if key == "decimals" && edited.device_units == DeviceUnits::All {
            edited.device_units = DeviceUnits::Limits;
        }
        if set_property(&mut edited, key, &text) || edited.device_units != element.device_units {
            if key == "path" {
                self.pages.pictures.remove(text.trim());
            }
            self.store_edited(match conversion {
                Some(conversion) => edited.into_device_units(conversion),
                None => edited,
            });
        }
    }

    pub fn set_picture(&mut self, path: &str) {
        self.pages.pictures.remove(path);
        self.set_element_property("path", path);
    }

    fn chart_range_shown(&self, element: &Element) -> Option<(f64, f64)> {
        let shown = self.shown_element(element);
        let Look::Value(look) = &shown.look else {
            return None;
        };
        if look.style != Style::Chart {
            return None;
        }
        let history = self.readings(&element.value);
        let visible = (usize::from(look.minutes) * 60).max(1);
        let window = &history[history.len().saturating_sub(visible)..];
        Some(render::chart_range(look, window))
    }

    pub(super) fn bind_selected(&mut self, id: &str) {
        if let Some(element) = self.edited_element().cloned() {
            self.bind(element, id);
        }
    }

    fn bind(&mut self, mut element: Element, id: &str) {
        if matches!(element.look, Look::Fan { .. }) && !self.fan_source(id) {
            self.problem(&tr(
                "Choose a fan speed from an OCTO, QUADRO or poweradjust 3, or a pump or fan speed from a D5 NEXT, aquastream or aquaero. For aquaero, choose a folder with a device code.",
            ));
            return;
        }
        let (before, after) = (
            self.conversion_of(&element),
            self.conversions.get(id).copied(),
        );
        if element.device_units != DeviceUnits::None && before != after {
            if let Some(before) = before {
                element = element.in_shown_units(before).with_plain_limits();
            }
            if let Some(after) = after {
                element = element.into_device_units(after);
            }
        }
        element.value = id.to_string();
        self.store_edited(element);
    }

    pub fn page_export(&self, selected_only: bool) -> Option<(String, String)> {
        let page = &self.pages.pages[self.current_page()];
        let elements: Vec<Element> = if selected_only {
            self.selected_sorted()
                .into_iter()
                .filter_map(|index| page.elements.get(index).cloned())
                .collect()
        } else {
            page.elements.clone()
        };
        if elements.is_empty() && selected_only {
            return None;
        }
        let name_of = |id: &str| self.value_info(id).map(|info| info.title.clone());
        let text = crate::pages::page_file::write(page, &elements, &name_of);
        let name: String = page
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Some((format!("{name}.page"), text))
    }

    pub fn page_import_session(&self) -> u64 {
        self.pages.import_session
    }

    pub fn import_page_file(
        &mut self,
        session: u64,
        text: &str,
        replace: bool,
    ) -> Result<(), String> {
        if session != self.pages.import_session
            || self.pages.unsaved
            || !self.pages.current_on_disk()
        {
            return Err(tr(
                "The overview pages changed. Select the page you want and import the file again.",
            ));
        }
        self.import_page_text(text, replace)
    }

    pub fn import_page_text(&mut self, text: &str, replace: bool) -> Result<(), String> {
        self.page_name_settled();
        self.pages.renaming = None;
        let trimmed = text.trim_start_matches('\u{feff}').trim_start();
        let mut grid = None;
        let (name, elements, remarks) = if trimmed.starts_with('{') {
            let exchange: Exchange = serde_json::from_str(trimmed)
                .map_err(|error| trf("The file is not an Coldplate page: {0}", &[&error]))?;
            if exchange.format != Exchange::FORMAT {
                return Err(tr("The file is not an Coldplate page."));
            }
            let mut elements = exchange.elements;
            let mut cut = 0;
            for element in &mut elements {
                element.upgrade_unversioned();
                cut += usize::from(element.settle());
            }
            (exchange.name, elements, page_import::exchange_remarks(cut))
        } else {
            let known = page_import::Known {
                inputs: &self.play.inputs,
                sensors: &self.play.sensors,
            };
            let imported = page_import::import(trimmed, known)?;
            let sizes =
                tr("Places and sizes are taken from the file as they are: one unit to one pixel.");
            let remarks = match imported.remarks() {
                Some(remarks) => format!("{remarks} {sizes}"),
                None => sizes,
            };
            grid = Some(imported.page.grid);
            (imported.page.name, imported.page.elements, Some(remarks))
        };
        if elements.is_empty() && !replace {
            return Err(tr("The file has no elements in it."));
        }
        let on_desktop = self.page_on_desktop();
        let current = self.current_page();
        let page = &mut self.pages.pages[current];
        if replace {
            page.elements = elements;
            if !name.is_empty() {
                page.name = name.chars().take(40).collect();
            }
            if let Some(grid) = grid {
                page.grid = grid;
            }
            self.pages.selection.clear();
        } else {
            let first = page.elements.len();
            page.elements.extend(elements);
            self.pages.selection = (first..page.elements.len()).collect();
        }
        self.pages.pictures.clear();
        if let Some(window) = self.pages_global() {
            window
                .global::<Pages>()
                .set_notice(remarks.unwrap_or_default().into());
        }
        self.save_pages();
        self.refresh_pages();
        self.follow_desktop_page(on_desktop, Some);
        Ok(())
    }

    pub(super) fn dismiss_notice(&mut self) {
        if let Some(window) = self.pages_global() {
            window.global::<Pages>().set_notice(SharedString::new());
        }
    }

    pub fn edit_finished(&mut self) {
        self.page_name_settled();
        if self.pages.unsaved {
            self.save_pages();
        }
    }

    pub(super) fn refresh_pages(&mut self) {
        let pages = self
            .pages
            .pages
            .iter()
            .map(|page| PageInfo {
                name: page.name.as_str().into(),
                unlocked: page.unlocked,
            })
            .collect();
        sync(&self.pages.page_model, pages);
        self.refresh_desktop_mark();
        self.refresh_elements();
    }

    pub fn page_name(&self, index: i32) -> Option<String> {
        let index = usize::try_from(index).ok()?;
        self.page_labels().into_iter().nth(index)
    }

    pub(super) fn page_labels(&self) -> Vec<String> {
        self.pages.pages.labels()
    }

    pub fn show_page_named(&mut self, name: &str) -> bool {
        let found = self.page_labels().iter().position(|label| label == name);
        if let Some(index) = found {
            self.show_page(index as i32);
        }
        found.is_some()
    }

    pub fn reload_pages(&mut self) {
        let Some(path) = self.pages.path.clone() else {
            return;
        };
        let written = fs::metadata(&path).and_then(|file| file.modified()).ok();
        if written == self.pages.read_at {
            return;
        }
        self.pages.invalidate_imports();
        self.pages.read_at = written;
        let Some(stored) = fs::read_to_string(&path)
            .ok()
            .and_then(|text| PagesFile::parse(&text).ok())
        else {
            return;
        };
        let current = self.current_page();
        let looked_at = self.page_labels().into_iter().nth(current);
        self.pages.pages = stored.pages.into();
        self.pages.device_starters = stored.device_starters;
        self.close_settings();
        self.pages.selection.clear();
        let index = looked_at
            .and_then(|name| self.page_labels().iter().position(|label| *label == name))
            .or_else(|| (current < self.pages.pages.len()).then_some(current));
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Pages>()
                .set_current(index.map_or(-1, |index| index as i32));
        }
        self.apply_lock();
        self.refresh_pages();
        self.send_page_values();
    }

    fn draw_row(&mut self, index: usize, now: &chrono::DateTime<chrono::Local>) -> PageElement {
        let current = self.current_page();
        let drawn = self.draw_element(&self.pages.pages[current].elements[index], now);
        let coded = matches!(
            self.pages.pages[current].elements[index].look,
            Look::Drawing { code: Some(_), .. }
        );
        let mut prims: Vec<Prim> = Vec::with_capacity(drawn.prims.len());
        for prim in &drawn.prims {
            match &prim.shape {
                Shape::Image(path) if coded && self.pages.picture(path).is_none() => {
                    let placeholder = drawing::unshown_picture(prim);
                    prims.extend(placeholder.iter().map(|prim| self.pages.prim_row(prim)));
                }
                _ => prims.push(self.pages.prim_row(prim)),
            }
        }
        let nested = &mut self.pages.nested[index];
        let look = &self.pages.pages[current].elements[index].look;
        if matches!(look, Look::Value(_) | Look::Fan { .. }) {
            if nested.prims.iter().ne(prims.iter().cloned()) {
                nested.prims = Rc::new(VecModel::from(prims));
            }
        } else {
            sync(&nested.prims, prims);
        }
        sync(&nested.y_ticks, drawn.y_ticks);
        sync(&nested.x_ticks, drawn.x_ticks);
        sync(&nested.ring, drawn.ring);
        sync(&nested.track, drawn.track);
        let mut row = drawn.row;
        row.selected = self.pages.selection.contains(&index);
        row.ring.stretches = ModelRc::from(nested.ring.clone());
        row.ring.track = ModelRc::from(nested.track.clone());
        row.prims = ModelRc::from(nested.prims.clone());
        row.y_ticks = ModelRc::from(nested.y_ticks.clone());
        row.x_ticks = ModelRc::from(nested.x_ticks.clone());
        row
    }

    pub(super) fn refresh_elements_of(&mut self, value: &str) {
        let now = chrono::Local::now();
        let current = self.current_page();
        for index in 0..self.pages.element_model.row_count() {
            let elements = &self.pages.pages[current].elements;
            if elements.get(index).is_some_and(|of| of.value == value) {
                let row = self.draw_row(index, &now);
                self.pages.element_model.set_row_data(index, row);
            }
        }
    }

    pub fn refresh_clocks(&mut self, seconds: bool) {
        let now = chrono::Local::now();
        let current = self.current_page();
        for index in 0..self.pages.element_model.row_count() {
            let elements = self.pages.pages.get(current).map(|page| &page.elements);
            let Some(element) = elements.and_then(|elements| elements.get(index)) else {
                return;
            };
            let beat = match &self.shown_element(element).look {
                Look::Drawing { node, .. } => beat_of(node),
                _ => None,
            };
            if beat == Some(seconds) {
                let row = self.draw_row(index, &now);
                self.pages.element_model.set_row_data(index, row);
            }
        }
    }

    pub(super) fn refresh_elements(&mut self) {
        let current = self.current_page();
        let count = self.pages.pages[current].elements.len();
        self.pages.selection.retain(|index| *index < count);
        self.pages.nested.resize_with(count, Nested::new);
        let now = chrono::Local::now();
        let rows = (0..count).map(|index| self.draw_row(index, &now)).collect();
        sync(&self.pages.element_model, rows);
        self.refresh_properties();
        let charts: Vec<(String, u32)> = self.pages.pages[current]
            .elements
            .iter()
            .filter_map(|element| match &element.look {
                Look::LogChart { chart, refresh, .. } if !chart.is_empty() => {
                    Some((chart.clone(), *refresh))
                }
                _ => None,
            })
            .collect();
        if !charts.is_empty() {
            self.refresh_page_charts(&charts);
        }
    }

    fn refresh_properties(&mut self) {
        self.refresh_page_settings();
        let Some(window) = self.pages_global() else {
            return;
        };
        let pages = window.global::<Pages>();
        let current = self.current_page();
        let elements = &self.pages.pages[current].elements;
        pages.set_right_edge(elements.iter().map(|e| e.x + e.w).fold(0.0, f32::max));
        pages.set_bottom_edge(elements.iter().map(|e| e.y + e.h).fold(0.0, f32::max));
        let lead = self.pages.selection.last().copied();
        let element = lead.and_then(|index| elements.get(index));
        pages.set_selected(lead.map_or(-1, |index| index as i32));
        pages.set_selected_count(self.pages.selection.len() as i32);
        let Some(element) = element else {
            self.pages.property_model.set_vec(Vec::new());
            self.close_settings();
            return;
        };
        let bound = !matches!(&element.look, Look::Drawing { node, .. } if !node.uses_value())
            && !matches!(element.look, Look::LogChart { .. });
        pages.set_selected_bound(bound);
        pages.set_selected_source(
            match element.look {
                Look::Name(_) => "name",
                Look::Fan { .. } => "fan",
                Look::Control { .. } => "input",
                _ => "page",
            }
            .into(),
        );
        if self.pages.settings.is_none() {
            return;
        }
        let edited = self.edited_element().unwrap_or(element);
        pages.set_selected_kind(edited.description().into());
        let mut tabs = tabs(properties(
            &self.shown_element(edited),
            &self.data.chart_names(),
            &self.offered_inputs(edited),
        ));
        let tab = usize::try_from(pages.get_settings_tab())
            .unwrap_or(0)
            .min(tabs.len() - 1);
        pages.set_settings_tab(tab as i32);
        let names: Vec<SharedString> = tabs.iter().map(|(name, _)| name.clone()).collect();
        if pages.get_settings_tabs().iter().ne(names.iter().cloned()) {
            pages.set_settings_tabs(ModelRc::new(VecModel::from(names)));
        }
        let is_code = |rows: &[PropRow]| rows.first().is_some_and(|row| row.key == CODE);
        pages.set_has_code(tabs.iter().any(|(_, rows)| is_code(rows)));
        pages.set_code_shown(is_code(&tabs[tab].1));
        self.show_code();
        sync_props(&self.pages.property_model, tabs.swap_remove(tab).1);
    }

    fn time_labels(
        now: &chrono::DateTime<chrono::Local>,
        visible: usize,
        width: f32,
        size: f32,
        staggered: bool,
    ) -> Vec<(f32, String)> {
        use chrono::Timelike as _;
        if visible < 2 || width < 120.0 {
            return Vec::new();
        }
        let halves = day_halves();
        let half = halves.iter().flatten().map(|name| name.chars().count() + 1);
        let half = half.max().unwrap_or(0);
        let extra = likely_width(half, size);
        let room = size * 7.5 + extra;
        let most = (width / room).floor().max(1.0) as usize;
        let step = [60, 120, 180, 300, 600, 900]
            .into_iter()
            .find(|step| visible / step <= most)
            .unwrap_or(900);
        let fine = [10, 15, 20, 30]
            .into_iter()
            .find(|step| visible / step <= (width / (size * 6.0 + extra)).floor() as usize)
            .filter(|_| visible / 60 < 3);
        let step = if staggered {
            let step = super::history_step(visible - 1);
            let label = likely_width(8 + half, size) + 4.0 + size * 0.5;
            let fits = |step: &usize| 2.0 * *step as f32 / (visible - 1) as f32 * width >= label;
            [step, 60, 120, 180, 300, 600, 900]
                .into_iter()
                .filter(|wider| *wider >= step)
                .find(fits)
                .unwrap_or(900)
        } else {
            fine.unwrap_or(step)
        };
        let clock = if staggered || step < 60 {
            clock_text
        } else {
            short_clock_text
        };
        let seconds_now = now.num_seconds_from_midnight() as usize;
        let mut labels = Vec::new();
        let mut age = seconds_now % step;
        while age < visible {
            let time = *now - chrono::Duration::seconds(age as i64);
            labels.push((
                1.0 - age as f32 / (visible - 1) as f32,
                clock(time.num_seconds_from_midnight(), halves.as_ref()),
            ));
            age += step;
        }
        labels.reverse();
        labels
    }

    fn conversion_of(&self, element: &Element) -> Option<(f64, f64)> {
        self.conversions
            .get(&element.value)
            .copied()
            .filter(|_| element.device_units != DeviceUnits::None)
    }

    fn shown_element<'a>(&self, element: &'a Element) -> Cow<'a, Element> {
        if element.device_units == DeviceUnits::None {
            return Cow::Borrowed(element);
        }
        let shown = match self.conversion_of(element) {
            Some(conversion) => element
                .in_shown_units(conversion)
                .with_shown_decimals(conversion.0),
            None => element.clone(),
        };
        Cow::Owned(shown.with_plain_limits())
    }

    fn draw_element(&self, element: &Element, now: &chrono::DateTime<chrono::Local>) -> Drawn {
        let element = &*self.shown_element(element);
        let info = self.value_info(&element.value);
        let reading = self.reading(&element.value);
        let mut drawn = Drawn {
            row: PageElement {
                kind: 8,
                x: element.x,
                y: element.y,
                w: element.w,
                h: element.h,
                opacity: element.opacity,
                missing: reading.is_none(),
                ..PageElement::default()
            },
            prims: Vec::new(),
            y_ticks: Vec::new(),
            x_ticks: Vec::new(),
            ring: Vec::new(),
            track: Vec::new(),
        };
        let short = if matches!(element.look, Look::Value(_)) {
            self.device_title(&element.value, info.map(|info| info.name.as_str()))
        } else if info.is_none() {
            self.missing_aquaero_title(&element.value)
        } else {
            None
        };
        let name = short
            .as_deref()
            .unwrap_or_else(|| info.map_or(element.value.as_str(), |info| info.title.as_str()));
        let unit = info.map_or("", |info| info.unit);
        let number = |decimals: Option<u8>| match (reading, info) {
            (Some(value), Some(info)) => {
                let decimals = decimals.map_or(info.decimals, usize::from);
                format!("{value:.decimals$}")
            }
            _ => NO_VALUE.to_string(),
        };
        let with_unit = |number: &str| {
            if unit.is_empty() {
                number.to_string()
            } else {
                format!("{number} {unit}")
            }
        };
        let (w, h) = (element.w, element.h);

        match &element.look {
            Look::Ring(look) => {
                let inside = |offset: f32, size: f32| {
                    let reach = (h / 2.0 - size * 0.65).max(0.0);
                    offset.clamp(-reach, reach)
                };
                let span = (look.high - look.low).max(f64::MIN_POSITIVE);
                let value = look.fixed.or(reading);
                let row = &mut drawn.row;
                row.kind = 0;
                row.title = if look.show_title {
                    look.title.as_deref().unwrap_or(name).into()
                } else {
                    SharedString::new()
                };
                row.value = match (look.show_value, look.fixed) {
                    (false, _) => SharedString::new(),
                    (true, Some(fixed)) => {
                        let decimals = look
                            .decimals
                            .map_or(info.map_or(1, |info| info.decimals), usize::from);
                        format!("{fixed:.decimals$}").into()
                    }
                    (true, None) => number(look.decimals).into(),
                };
                row.unit = if look.show_unit {
                    look.unit.as_deref().unwrap_or(unit).into()
                } else {
                    SharedString::new()
                };
                row.thickness = look.thickness;
                row.start = look.start;
                row.sweep = look.sweep;
                row.show_range = look.show_range;
                row.low = format!("{}", look.low).into();
                row.high = format!("{}", look.high).into();
                row.size = look.value_size;
                row.title_size = look.title_size;
                row.fraction = value.map_or(0.0, |value| ((value - look.low) / span) as f32);
                row.ring = RingFace {
                    cap: match look.cap {
                        Cap::Round => 0,
                        Cap::Flat => 1,
                        Cap::Triangle => 2,
                    },
                    reading_of: if look.fixed.is_none() && reading.is_some() {
                        let page = self.current_page();
                        format!("{page} {} {} {}", element.value, look.low, look.high).into()
                    } else {
                        SharedString::new()
                    },
                    animate: look.animate,
                    glide: ((6.0 - look.speed.clamp(1.0, 5.0)) * WHOLE_SWING) as i64,
                    value_weight: i32::from(look.value_weight),
                    unit_weight: i32::from(look.unit_weight),
                    title_weight: i32::from(look.title_weight),
                    range_weight: i32::from(look.range_weight),
                    value_colour: color(look.value_colour),
                    value_offset: inside(look.value_offset, look.value_size),
                    unit_size: look.unit_size,
                    unit_colour: color(look.unit_colour),
                    unit_below: look.unit_below,
                    unit_gap: look.unit_gap,
                    title_colour: color(look.title_colour),
                    title_offset: inside(look.title_offset, look.title_size),
                    range_size: look.range_size,
                    range_colour: color(look.range_colour),
                    range_offset: inside(look.range_offset, look.range_size),
                    range_gap: look
                        .range_gap
                        .min(
                            w - render::likely_width(
                                row.low.chars().count() + row.high.chars().count(),
                                look.range_size,
                            ) - 4.0,
                        )
                        .max(0.0),
                    ..RingFace::default()
                };
                let range = (look.low, look.high);
                let at = value.unwrap_or(look.low);
                drawn.ring = ring_stretches(ring::stretches(
                    &look.foreground(),
                    look.blend,
                    range,
                    look.sweep,
                    at,
                ));
                drawn.track = ring_stretches(ring::stretches(
                    &look.background(),
                    look.blend,
                    range,
                    look.sweep,
                    at,
                ));
            }
            Look::Value(look) => {
                let title = look.title.as_deref().unwrap_or(name);
                let text = number(look.decimals);
                let visible = (usize::from(look.minutes) * 60).clamp(1, super::LONGEST_HISTORY);
                let marked = look.style == Style::Gauge && look.marker;
                let needs_history = look.style == Style::Chart || look.statistics || marked;
                let history = if needs_history {
                    self.readings(&element.value)
                } else {
                    Vec::new()
                };
                let visible = if history.is_empty() {
                    visible
                } else {
                    visible.min(history.len()).max(2)
                };
                let window = &history[history.len().saturating_sub(visible)..];
                let shown = Shown {
                    title,
                    number: &text,
                    unit,
                    statistics: if look.statistics || marked {
                        render::statistics(window)
                    } else {
                        None
                    },
                    decimals: look
                        .decimals
                        .map_or(info.map_or(1, |info| info.decimals), usize::from),
                };
                let span = (look.high - look.low).max(f64::MIN_POSITIVE);
                let fraction = reading.map(|value| ((value - look.low) / span) as f32);
                match look.style {
                    Style::Headline => drawn.prims = render::headline(look, w, h, &shown),
                    Style::Text => drawn.prims = render::text_box(look, w, h, &shown),
                    Style::Gauge => drawn.prims = render::dial(look, w, h, &shown, fraction),
                    Style::Bar => {
                        let fraction = fraction.unwrap_or(0.0).clamp(0.0, 1.0);
                        let plan = render::bar(look, w, h, &shown, fraction);
                        drawn.prims = plan.prims;
                        let row = &mut drawn.row;
                        row.kind = 5;
                        row.title = if look.show_title {
                            title.into()
                        } else {
                            SharedString::new()
                        };
                        row.text = with_unit(&text).into();
                        row.fraction = fraction;
                        row.upright = look.upright;
                        row.steps = look.steps;
                        (row.plot_x, row.plot_y, row.plot_w, row.plot_h) = plan.bar;
                        row.line = plan.lit.into();
                        row.area = plan.unlit.into();
                        row.line_colour = color(render::bar_colour(look, reading));
                        row.track = color(look.bar_back);
                        row.background = slint::Brush::SolidColor(color(look.background));
                    }
                    Style::Chart => {
                        let draft = render::chart(look, w, h, &shown, window, &[]);
                        let labels = if look.x_axis && look.x_labels {
                            Self::time_labels(
                                now,
                                visible,
                                draft.plot.2,
                                look.axis_size,
                                look.staggered,
                            )
                        } else {
                            Vec::new()
                        };
                        let plan = render::chart(look, w, h, &shown, window, &labels);
                        let (plot_x, plot_y, plot_w, plot_h) = plan.plot;
                        let range = (plan.high - plan.low) as f32;
                        let line = chart::history(
                            history
                                .iter()
                                .map(|value| value.map(|value| value - plan.low as f32)),
                            range,
                            plot_w,
                            plot_h,
                            visible,
                        );
                        drawn.y_ticks = plan
                            .y_ticks
                            .iter()
                            .map(|position| AxisTick {
                                position: *position,
                                text: SharedString::new(),
                            })
                            .collect();
                        drawn.x_ticks = labels
                            .iter()
                            .map(|(position, _)| AxisTick {
                                position: *position,
                                text: SharedString::new(),
                            })
                            .collect();
                        drawn.prims = plan.prims;
                        let row = &mut drawn.row;
                        row.kind = 1;
                        row.colour = if look.background.alpha() == 0 {
                            color(look.line)
                        } else {
                            MISSING
                        };
                        row.area = line.area.into();
                        row.line = line.line.into();
                        row.pan_max = line.pan_max;
                        row.plot_x = plot_x;
                        row.plot_y = plot_y;
                        row.plot_w = plot_w;
                        row.plot_h = plot_h;
                        row.line_colour = color(look.line);
                        row.line_width = look.line_width;
                        row.area_fill = upwards(&render::chart_fill(look, (plan.low, plan.high)));
                        row.axis_colour = color(look.axis);
                        row.x_axis = look.x_axis;
                        row.y_axis = look.y_axis;
                        row.grid_colour = color(look.grid);
                        row.background = slint::Brush::SolidColor(color(look.background));
                    }
                }
            }
            Look::Number(look) => {
                let text = number(look.decimals);
                let shown = Shown {
                    title: name,
                    number: &text,
                    unit,
                    statistics: None,
                    decimals: 0,
                };
                drawn.prims = render::number(look, w, h, &shown);
            }
            Look::Name(look) => {
                let shown = match info {
                    Some(info) => info.title.as_str(),
                    None => look.fallback.as_str(),
                };
                drawn.prims = render::name(look, w, h, shown);
            }
            Look::Fan { colour } => self.draw_fan(element, *colour, info, &mut drawn),
            Look::LogChart {
                chart, background, ..
            } => {
                drawn.row.kind = 9;
                drawn.prims = self.log_chart_prims(chart, w, h, *background);
            }
            Look::Drawing { node, .. } => {
                let words = DateWords::of_the_region();
                let mut times = Vec::new();
                for time in node.times() {
                    if let Part::Time { utc, format } = time {
                        let shown = if *utc {
                            date_text(format, &now.to_utc(), true, words)
                        } else {
                            date_text(format, now, false, words)
                        };
                        times.push((time, shown));
                    }
                }
                drawn.row.clock = match beat_of(node) {
                    Some(true) => 2,
                    Some(false) => 1,
                    None => 0,
                };
                let bound = Bound {
                    times: &times,
                    roomy: false,
                    name,
                    value: reading,
                    unit,
                    decimals: info.map_or(0, |info| info.decimals),
                    language: usize::from(i18n::language().starts_with("de")),
                };
                drawn.prims = drawing::lay_out(node, w, h, &bound);
            }
            Look::Control {
                handle,
                to,
                label,
                control,
                face,
            } => {
                let controls = self.controls_of(&element.value);
                let used = controls.iter().find(|known| &known.id == control);
                let row = &mut drawn.row;
                row.kind = match (used.map(|used| used.kind), handle) {
                    (Some(ControlKind::Slider), _) => 10,
                    (Some(ControlKind::Button | ControlKind::Action), _) => 11,
                    (Some(ControlKind::Dial), _) => 13,
                    (Some(ControlKind::Number), _) | (None, Handle::Field) => 14,
                    (None, Handle::Slider) => 10,
                    (None, Handle::Button) => 11,
                    (None, Handle::Switch) => 12,
                };
                row.title = match (face.show_name, label.is_empty(), used) {
                    // i18n: stands on a control of an overview page until an input value is chosen for it
                    _ if element.value.is_empty() => tr("No input value chosen").into(),
                    (false, _, _) => SharedString::new(),
                    (true, false, _) => label.as_str().into(),
                    (true, true, Some(used)) if used.kind.presses() => used.name.as_str().into(),
                    (true, true, _) => name.into(),
                };
                row.text = if face.show_value {
                    with_unit(&number(None)).into()
                } else {
                    SharedString::new()
                };
                let icon = used
                    .map(|used| used.icon.as_str())
                    .filter(|icon| !icon.is_empty())
                    .unwrap_or_else(|| self.input_icon(&element.value));
                row.icon = if face.show_icon {
                    super::play::outline(icon).into()
                } else {
                    SharedString::new()
                };
                row.icon_size = face.icon_size;
                row.colour = color(face.colour);
                row.size = face.size;
                row.weight = i32::from(face.weight);
                row.background = slint::Brush::SolidColor(color(crate::pages::model::TILE));
                let (low, high, step) = self.input_range(&element.value);
                row.control_low = (low * 100.0).round() as i32;
                row.control_high = if used.is_none() && *handle == Handle::Button {
                    (to * 100.0).round() as i32
                } else {
                    (high * 100.0).round() as i32
                };
                row.control_step = (step * 100.0).round().max(1.0) as i32;
                row.control_value = self
                    .reading_raw(&element.value)
                    .map_or(row.control_low, |value| (value * 100.0).round() as i32);
            }
        }
        drawn
    }

    fn draw_fan(
        &self,
        element: &Element,
        colour: Colour,
        info: Option<&ValueInfo>,
        drawn: &mut Drawn,
    ) {
        let row = &mut drawn.row;
        let source = Source::parse(&element.value, &self.host_sensors, &self.host_sources);
        let reading = self.reading(&element.value);
        row.kind = 3;
        let label = device_speed(&element.value)
            .map(|channel| self.own_reading(&element.value, channel))
            .and_then(|channel| self.device_title(&element.value, Some(&channel)));
        let title = label
            .as_deref()
            .unwrap_or_else(|| info.map_or(element.value.as_str(), |info| info.title.as_str()));
        let value = info.map_or_else(|| NO_VALUE.to_string(), |info| info.text(reading));
        row.title = title.into();
        row.colour = color(colour);
        row.area_low = color(colour.faded(0.2));
        row.area_high = color(colour.faded(0.4));
        let readings = self.last_readings(&element.value, FAN_SECONDS);
        let statistics = render::statistics(&readings);
        let scale = render::fan_scale(statistics);
        let (plot_w, plot_h) = (element.w - FAN_MARGINS.0, element.h - FAN_MARGINS.1);
        if plot_w >= 2.0 && plot_h >= 2.0 {
            let visible = readings.len();
            let chart = chart::history(readings, scale, plot_w, plot_h, visible);
            row.area = chart.area.into();
            row.line = (chart.line + &chart.lone).into();
            (row.plot_x, row.plot_y) = FAN_PLOT;
            row.plot_w = plot_w;
            row.plot_h = plot_h;
            row.pan_max = chart.pan_max;
        }
        let mut sides = [String::new(), String::new(), String::new()];
        let prefix = match source {
            Some(Source::Fan(fan, _)) => Some(format!("octo/fan{}", fan.number())),
            _ if label.is_some() => element.value.strip_suffix("/speed").map(str::to_owned),
            _ => None,
        };
        let mut output = None;
        if let Some(prefix) = prefix {
            for (side, key) in sides.iter_mut().zip(["current", "voltage", "power"]) {
                let id = format!("{prefix}/{key}");
                if let Some(info) = self.catalogue.iter().find(|info| info.id == id) {
                    let reading = self.reading(&id);
                    *side = match reading.filter(|_| info.unit == "A") {
                        Some(current) => format!("{current:.2} {}", info.unit),
                        None => info.text(reading),
                    };
                } else if label.is_some() {
                    *side = NO_VALUE.to_owned();
                }
            }
            output = self.reading(&format!("{prefix}/output"));
            row.fraction = output.map_or(0.0, |percent| (percent / 100.0) as f32);
        }
        let percent = if output.is_none() && label.is_some() {
            NO_VALUE.to_owned()
        } else {
            format!("{:.0} %", row.fraction * 100.0)
        };
        drawn.prims = render::fan_words(
            (element.w, element.h),
            &FanCard {
                title,
                value: &value,
                scale,
                sides: [&sides[0], &sides[1], &sides[2]],
                percent: &percent,
                fraction: row.fraction,
                statistics,
                colour,
            },
        );
    }

    pub(super) fn longest_look_back(&self) -> usize {
        let minutes = self.pages.pages.iter().flat_map(|page| &page.elements);
        minutes
            .chain(self.pages.settings.iter().map(|settings| &settings.before))
            .filter_map(|element| match &element.look {
                Look::Value(look) => Some(usize::from(look.minutes) * 60),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    fn offered_inputs(&self, element: &Element) -> Vec<OfferedInput> {
        let used = match &element.look {
            Look::Control { control, .. } => control.as_str(),
            _ => return Vec::new(),
        };
        let mut offered = Vec::new();
        for input in &self.play.inputs {
            let value = format!("host/input/{}", input.id);
            offered.push(OfferedInput {
                value: value.clone(),
                control: String::new(),
                // i18n: an input value on an overview page with a control chosen there; {0} is its name
                name: trf("{0} - a control of its own", &[&input.name]),
            });
            for control in offered_controls(&input.controls, used) {
                offered.push(OfferedInput {
                    value: value.clone(),
                    control: control.id.clone(),
                    name: format!("{} - {}", input.name, control.name),
                });
            }
        }
        offered
    }

    fn controls_of(&self, value: &str) -> Vec<InputControl> {
        value
            .strip_prefix("host/input/")
            .and_then(|id| self.play.inputs.iter().find(|input| input.id == id))
            .map_or_else(Vec::new, |input| input.controls.clone())
    }

    fn input_icon(&self, value: &str) -> &str {
        value
            .strip_prefix("host/input/")
            .and_then(|id| self.play.inputs.iter().find(|input| input.id == id))
            .map_or("", |input| input.icon.as_str())
    }

    pub(super) fn control_used(&mut self, index: i32, hundredths: i32) {
        let current = self.current_page();
        let Some(element) = usize::try_from(index)
            .ok()
            .and_then(|index| self.pages.pages[current].elements.get(index))
        else {
            return;
        };
        let id = element.value.clone();
        let pressed = match &element.look {
            Look::Control { control, .. } => self
                .controls_of(&id)
                .into_iter()
                .find(|known| &known.id == control && known.kind.presses()),
            _ => None,
        };
        match (pressed, id.strip_prefix("host/input/")) {
            (Some(control), Some(input)) => {
                let input = input.to_string();
                self.press_control(&input, &control.id);
            }
            _ => self.set_input_value(&id, f64::from(hundredths) / 100.0),
        }
    }
}
