use std::sync::Arc;

use coldplate_ipc::i18n::{tr, trf};
use ksni::blocking::TrayMethods as _;
use ksni::menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};

use crate::icon::Finish;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Slider,
    Dial,
    Number,
    Press,
}

impl Look {
    fn parts(self) -> u32 {
        match self {
            Self::Slider => 10,
            Self::Dial => 6,
            Self::Number => 4,
            Self::Press => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Control {
    pub input: String,
    pub control: String,
    pub name: String,
    pub look: Look,
    pub value: Option<f64>,
    pub minimum: f64,
    pub maximum: f64,
    pub step: f64,
    pub decimals: usize,
    pub unit: String,
    pub icon: String,
}

impl Control {
    fn text(&self, value: f64) -> String {
        format!("{value:.*} {}", self.decimals, self.unit)
            .trim_end()
            .to_string()
    }

    fn marks(&self) -> Vec<f64> {
        let step = if self.step > 0.0 { self.step } else { 1.0 };
        let parts = self.look.parts();
        if parts == 0 {
            return Vec::new();
        }
        let mut values: Vec<f64> = (0..=parts)
            .map(|part| {
                let value = self.minimum
                    + (self.maximum - self.minimum) * f64::from(part) / f64::from(parts);
                ((value / step).round() * step).clamp(self.minimum, self.maximum)
            })
            .collect();
        values.dedup_by(|a, b| (*a - *b).abs() < step / 2.0);
        values
    }

    fn stepped(&self, by: f64) -> Option<f64> {
        let value = self.value?;
        Some((value + by).clamp(self.minimum, self.maximum))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub language: &'static str,
    pub finish: Finish,
    pub profiles: Vec<(String, u32, String)>,
    pub active: u8,
    pub automatic: bool,
    pub controls: Vec<Control>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    Window,
    Profile(u8),
    Automatic(bool),
    Input { id: String, value: f64 },
    Press { input: String, control: String },
    Quit,
}

pub type Ask = Arc<dyn Fn(Wish) + Send + Sync>;

struct Icon {
    shown: Shown,
    ask: Ask,
}

fn picture(finish: Finish, dot: Option<u32>) -> Vec<ksni::Icon> {
    let Some((width, height, mut pixels)) = finish.pixels() else {
        return Vec::new();
    };
    if let Some(colour) = dot {
        let [_, red, green, blue] = colour.to_be_bytes();
        let side = width.min(height) as f32;
        let radius = side * 0.2;
        let ring = side * 0.04;
        let centre = side - radius - ring - 0.5;
        for y in 0..height {
            for x in 0..width {
                let away = (x as f32 - centre).hypot(y as f32 - centre);
                let inside = (radius + 0.5 - away).clamp(0.0, 1.0);
                let outside = (radius + ring + 0.5 - away).clamp(0.0, 1.0);
                if outside <= 0.0 {
                    continue;
                }
                let place = ((y * width + x) * 4) as usize;
                let pixel = &mut pixels[place..place + 4];
                let mix = |under: u8, over: u8, cover: f32| {
                    (f32::from(under) * (1.0 - cover) + f32::from(over) * cover).round() as u8
                };
                for (channel, light) in pixel[..3].iter_mut().zip([255, 255, 255]) {
                    *channel = mix(*channel, light, outside);
                }
                for (channel, own) in pixel[..3].iter_mut().zip([red, green, blue]) {
                    *channel = mix(*channel, own, inside);
                }
                pixel[3] = pixel[3].max((outside * 255.0).round() as u8);
            }
        }
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    vec![ksni::Icon {
        width: width as i32,
        height: height as i32,
        data: pixels,
    }]
}

const SIDE: u32 = 32;

const ICON_GREY: u32 = 0x8A_9099;

fn disc(colour: u32) -> Vec<u8> {
    let [_, red, green, blue] = colour.to_be_bytes();
    let centre = (SIDE as f32 - 1.0) / 2.0;
    let radius = SIDE as f32 / 2.0 - 3.0;
    let mut pixels = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let away = (x as f32 - centre).hypot(y as f32 - centre);
            let cover = (radius + 0.5 - away).clamp(0.0, 1.0);
            pixels.extend([red, green, blue, (cover * 255.0).round() as u8]);
        }
    }
    png_file(&pixels)
}

fn icon_picture(name: &str, colour: u32) -> Vec<u8> {
    if name.is_empty() {
        return Vec::new();
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{SIDE}\" height=\"{SIDE}\" \
         viewBox=\"0 0 24 24\"><path fill=\"#{colour:06x}\" fill-rule=\"evenodd\" d=\"{}\"/></svg>",
        crate::pages::icons::commands(name)
    );
    let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()) else {
        return Vec::new();
    };
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(SIDE, SIDE) else {
        return Vec::new();
    };
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let pixels: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let whole = pixel.demultiply();
            [whole.red(), whole.green(), whole.blue(), whole.alpha()]
        })
        .collect();
    png_file(&pixels)
}

fn png_file(pixels: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(pixels));
    if written.is_err() {
        file.clear();
    }
    file
}

fn heading<T>(label: String) -> MenuItem<T> {
    StandardItem {
        label: label.replace('_', "__"),
        enabled: false,
        ..StandardItem::default()
    }
    .into()
}

impl Icon {
    fn active_colour(&self) -> Option<u32> {
        usize::from(self.shown.active)
            .checked_sub(1)
            .and_then(|index| self.shown.profiles.get(index))
            .map(|(_, colour, _)| *colour)
    }

    fn profile_entries(&self) -> Vec<MenuItem<Self>> {
        let automatic = self.shown.automatic;
        vec![
            heading(tr("Global profiles")),
            CheckmarkItem {
                label: tr("Let the rules switch profiles"),
                checked: automatic,
                activate: Box::new(move |icon: &mut Self| {
                    (icon.ask)(Wish::Automatic(!automatic));
                }),
                ..CheckmarkItem::default()
            }
            .into(),
            RadioGroup {
                selected: usize::from(self.shown.active)
                    .checked_sub(1)
                    .unwrap_or(usize::MAX),
                select: Box::new(|icon: &mut Self, index| {
                    if !icon.shown.automatic {
                        (icon.ask)(Wish::Profile(index as u8 + 1));
                    }
                }),
                options: self
                    .shown
                    .profiles
                    .iter()
                    .map(|(name, colour, icon)| RadioItem {
                        label: name.replace('_', "__"),
                        enabled: !automatic,
                        icon_data: if icon.is_empty() {
                            disc(*colour)
                        } else {
                            icon_picture(icon, *colour)
                        },
                        ..RadioItem::default()
                    })
                    .collect(),
            }
            .into(),
        ]
    }

    fn control_entry(control: &Control) -> MenuItem<Self> {
        let now = control
            .value
            .map_or_else(|| "- - -".to_string(), |value| control.text(value));
        // i18n: in the tray's menu: {0} names a control of an input value, {1} is the value now
        let label = trf("{0}: {1}", &[&control.name, &now]).replace('_', "__");
        let icon_data = icon_picture(&control.icon, ICON_GREY);
        let (input, id) = (control.input.clone(), control.control.clone());
        if control.look == Look::Press {
            return StandardItem {
                label,
                icon_data,
                activate: Box::new(move |icon: &mut Self| {
                    (icon.ask)(Wish::Press {
                        input: input.clone(),
                        control: id.clone(),
                    });
                }),
                ..StandardItem::default()
            }
            .into();
        }
        let set = |label: String, value: Option<f64>| -> MenuItem<Self> {
            let input = control.input.clone();
            StandardItem {
                label,
                enabled: value.is_some(),
                activate: Box::new(move |icon: &mut Self| {
                    if let Some(value) = value {
                        (icon.ask)(Wish::Input {
                            id: input.clone(),
                            value,
                        });
                    }
                }),
                ..StandardItem::default()
            }
            .into()
        };
        let mut entries = vec![
            set("+1".to_string(), control.stepped(1.0)),
            set("\u{2212}1".to_string(), control.stepped(-1.0)),
            MenuItem::Separator,
        ];
        entries.extend(
            control
                .marks()
                .into_iter()
                .map(|value| set(control.text(value), Some(value))),
        );
        SubMenu {
            label,
            icon_data,
            submenu: entries,
            ..SubMenu::default()
        }
        .into()
    }
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        crate::APP_ID.to_string()
    }

    fn title(&self) -> String {
        "Coldplate".to_string()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        picture(self.shown.finish, self.active_colour())
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let profile = usize::from(self.shown.active)
            .checked_sub(1)
            .and_then(|index| self.shown.profiles.get(index));
        ksni::ToolTip {
            title: "Coldplate".to_string(),
            // i18n: shown with the icon in the tray: {0} is the name of the active profile
            description: profile
                .map_or_else(String::new, |(name, _, _)| trf("Profile: {0}", &[name])),
            ..ksni::ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        (self.ask)(Wish::Window);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut menu = vec![
            StandardItem {
                label: tr("Show or hide Coldplate"),
                activate: Box::new(|icon: &mut Self| (icon.ask)(Wish::Window)),
                ..StandardItem::default()
            }
            .into(),
        ];
        if !self.shown.profiles.is_empty() {
            menu.push(MenuItem::Separator);
            menu.extend(self.profile_entries());
        }
        if !self.shown.controls.is_empty() {
            menu.push(MenuItem::Separator);
            menu.push(heading(tr("Input values")));
            menu.extend(self.shown.controls.iter().map(Self::control_entry));
        }
        menu.push(MenuItem::Separator);
        menu.push(
            StandardItem {
                label: tr("Quit Coldplate"),
                icon_name: "application-exit".into(),
                activate: Box::new(|icon: &mut Self| (icon.ask)(Wish::Quit)),
                ..StandardItem::default()
            }
            .into(),
        );
        menu
    }
}

pub struct Tray {
    handle: ksni::blocking::Handle<Icon>,
}

impl Tray {
    pub fn start(ask: Ask) -> Option<Self> {
        let icon = Icon {
            shown: Shown::default(),
            ask,
        };
        let sandboxed = std::env::var_os("FLATPAK_ID").is_some();
        match icon.disable_dbus_name(sandboxed).spawn() {
            Ok(handle) => Some(Self { handle }),
            Err(error) => {
                eprintln!("coldplate: no icon in the system tray: {error}");
                None
            }
        }
    }

    pub fn show(&self, shown: Shown) {
        self.handle.update(move |icon| icon.shown = shown);
    }
}
