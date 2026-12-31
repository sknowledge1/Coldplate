use futures_lite::StreamExt as _;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use zbus::block_on;
use zbus::{Connection, MessageStream};
use zbus::{MatchRule, message};
use zbus::{OwnedVariant, Variant};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");
const GTK_THEME: (&str, &str) = ("org.gnome.desktop.interface", "gtk-theme");
const ANIMATION_SPEED: (&str, &str) = ("org.kde.kdeglobals.KDE", "AnimationDurationFactor");
const KDE_FONT: (&str, &str) = ("org.kde.kdeglobals.General", "font");
const GNOME_FONT: (&str, &str) = ("org.gnome.desktop.interface", "font-name");
const GNOME_SCALING: (&str, &str) = ("org.gnome.desktop.interface", "text-scaling-factor");
const PATIENCE: Duration = Duration::from_millis(400);
pub const PLASMA_POINTS: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preference {
    #[default]
    Light,
    Dark,
}

impl Preference {
    fn of_theme(name: &str) -> Option<Self> {
        if name.is_empty() {
            return None;
        }
        Some(if name.to_ascii_lowercase().contains("dark") {
            Self::Dark
        } else {
            Self::Light
        })
    }
}

pub fn follow(changed: impl Fn(Preference) + Send + 'static) -> Option<Preference> {
    let (first, now) = mpsc::channel();
    let started = thread::Builder::new()
        .name("appearance".into())
        .spawn(move || {
            if let Err(error) = watch(&first, &changed) {
                eprintln!("coldplate: the desktop's settings portal cannot be asked: {error}");
                let _ = first.send(without_portal());
            }
        });
    started.ok()?;
    now.recv_timeout(PATIENCE).ok()
}

// Subscribe before reading so a change during the initial reads is replayed.
fn settings(capacity: usize) -> zbus::Result<(Connection, MessageStream)> {
    block_on(async {
        let connection = Connection::session().await?;
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .interface(SETTINGS)
            .member("SettingChanged")
            .path(PORTAL_PATH)
            .build()?;
        let signals =
            MessageStream::for_match_rule(rule, &connection, std::num::NonZeroUsize::new(capacity))
                .await?;
        Ok((connection, signals))
    })
}

fn watch(first: &mpsc::Sender<Preference>, changed: &dyn Fn(Preference)) -> zbus::Result<()> {
    let (connection, mut signals) = settings(16)?;
    let now = preference(&connection);
    let _ = first.send(now);
    changed(now);
    while let Some(Ok(signal)) = block_on(signals.next()) {
        let Ok((namespace, key, _)) = signal
            .body()
            .deserialize::<(String, String, OwnedVariant)>()
        else {
            continue;
        };
        if [APPEARANCE, GTK_THEME].contains(&(namespace.as_str(), key.as_str())) {
            changed(preference(&connection));
        }
    }
    Ok(())
}

pub fn follow_text(changed: impl Fn(f32) + Send + 'static) -> Option<f32> {
    let (first, now) = mpsc::channel();
    let started = thread::Builder::new()
        .name("text size".into())
        .spawn(move || {
            if watch_text(&first, &changed).is_err() {
                let _ = first.send(PLASMA_POINTS);
            }
        });
    started.ok()?;
    now.recv_timeout(PATIENCE).ok()
}

fn watch_text(first: &mpsc::Sender<f32>, changed: &dyn Fn(f32)) -> zbus::Result<()> {
    let (connection, mut signals) = settings(16)?;
    let _ = first.send(points(&connection));
    while let Some(Ok(signal)) = block_on(signals.next()) {
        let Ok((namespace, key, _)) = signal
            .body()
            .deserialize::<(String, String, OwnedVariant)>()
        else {
            continue;
        };
        if [KDE_FONT, GNOME_FONT, GNOME_SCALING].contains(&(namespace.as_str(), key.as_str())) {
            changed(points(&connection));
        }
    }
    Ok(())
}

fn points(connection: &Connection) -> f32 {
    let kde = read(connection, KDE_FONT)
        .ok()
        .and_then(|value| text(&value)?.split(',').nth(1)?.trim().parse::<f32>().ok());
    if let Some(points) = kde.filter(|points| *points > 0.0) {
        return points;
    }
    let gnome = read(connection, GNOME_FONT)
        .ok()
        .and_then(|value| text(&value)?.split_whitespace().last()?.parse::<f32>().ok());
    let scaling = read(connection, GNOME_SCALING)
        .ok()
        .and_then(|value| number(&value))
        .filter(|scaling| *scaling > 0.0)
        .unwrap_or(1.0);
    gnome
        .filter(|points| *points > 0.0)
        .unwrap_or(PLASMA_POINTS)
        * scaling as f32
}

fn number(value: &OwnedVariant) -> Option<f64> {
    fn of(value: &Variant<'_>) -> Option<f64> {
        match value {
            Variant::F64(number) => Some(*number),
            Variant::Variant(inner) => of(inner),
            _ => None,
        }
    }
    of(value)
}

pub type Rgb = (u8, u8, u8);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scheme {
    pub window: Rgb,
    pub window_alt: Rgb,
    pub view: Rgb,
    pub header: Rgb,
    pub button: Rgb,
    pub text: Rgb,
    pub text_dim: Rgb,
    pub selection: Rgb,
    pub selection_text: Rgb,
    pub focus: Rgb,
    pub negative: Rgb,
    pub neutral: Rgb,
    pub positive: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    pub scheme: Option<Scheme>,
    pub accent: Option<Rgb>,
    pub high_contrast: bool,
    pub still: bool,
}

type Groups = HashMap<String, HashMap<String, OwnedVariant>>;

pub fn follow_look(changed: impl Fn(Look) + Send + 'static) -> Option<Look> {
    let (first, now) = mpsc::channel();
    let started = thread::Builder::new().name("look".into()).spawn(move || {
        if watch_look(&first, &changed).is_err() {
            let _ = first.send(Look::default());
        }
    });
    started.ok()?;
    now.recv_timeout(PATIENCE).ok()
}

fn watch_look(first: &mpsc::Sender<Look>, changed: &dyn Fn(Look)) -> zbus::Result<()> {
    let (connection, mut signals) = settings(64)?;
    let mut factor = None;
    let mut last = look(&connection, factor.as_ref());
    let _ = first.send(last);
    while let Some(Ok(signal)) = block_on(signals.next()) {
        let Ok((namespace, key, value)) = signal
            .body()
            .deserialize::<(String, String, OwnedVariant)>()
        else {
            continue;
        };
        if (namespace.as_str(), key.as_str()) == ANIMATION_SPEED {
            factor = Some(value);
        }
        if namespace.starts_with("org.kde.kdeglobals") || namespace == APPEARANCE.0 {
            let now = look(&connection, factor.as_ref());
            if now != last {
                last = now;
                changed(now);
            }
        }
    }
    Ok(())
}

fn look(connection: &Connection, factor: Option<&OwnedVariant>) -> Look {
    let groups: Groups = block_on(connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(SETTINGS),
        "ReadAll",
        &(vec![
            "org.kde.kdeglobals.Colors:*",
            ANIMATION_SPEED.0,
            APPEARANCE.0,
        ],),
    ))
    .and_then(|reply| reply.body().deserialize())
    .unwrap_or_default();
    let value = |group: &str, key: &str| groups.get(group)?.get(key);
    let colour = |group: &str, key: &str| {
        let text = text(value(&format!("org.kde.kdeglobals.Colors:{group}"), key)?)?;
        let mut parts = text.split(',').map(|part| part.trim().parse::<u8>().ok());
        Some((parts.next()??, parts.next()??, parts.next()??))
    };
    let scheme = (|| {
        Some(Scheme {
            window: colour("Window", "BackgroundNormal")?,
            window_alt: colour("Window", "BackgroundAlternate")?,
            view: colour("View", "BackgroundNormal")?,
            header: colour("Header", "BackgroundNormal")
                .or(colour("Window", "BackgroundNormal"))?,
            button: colour("Button", "BackgroundNormal")?,
            text: colour("View", "ForegroundNormal")?,
            text_dim: colour("View", "ForegroundInactive")?,
            selection: colour("Selection", "BackgroundNormal")?,
            selection_text: colour("Selection", "ForegroundNormal")?,
            focus: colour("View", "DecorationFocus")?,
            negative: colour("View", "ForegroundNegative")?,
            neutral: colour("View", "ForegroundNeutral")?,
            positive: colour("View", "ForegroundPositive")?,
        })
    })();
    let appearance = |key: &str| value(APPEARANCE.0, key);
    let flag = |key: &str| {
        appearance(key)
            .and_then(|value| u32::try_from(value).ok())
            .is_some_and(|on| on == 1)
    };
    let accent = appearance("accent-color").and_then(|value| {
        let (red, green, blue) = <(f64, f64, f64)>::try_from(value.try_clone().ok()?).ok()?;
        let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
        ((0.0..=1.0).contains(&red)).then(|| (byte(red), byte(green), byte(blue)))
    });
    let animations_off = factor
        .or(value(ANIMATION_SPEED.0, ANIMATION_SPEED.1))
        .and_then(text)
        .and_then(|factor| factor.trim().parse::<f64>().ok())
        .is_some_and(|factor| factor <= 0.0);
    let reduced_motion = appearance("reduced-motion").and_then(|value| u32::try_from(value).ok());
    Look {
        scheme,
        accent,
        high_contrast: flag("contrast"),
        still: reduced_motion.map_or(animations_off, |on| on == 1),
    }
}

fn preference(connection: &Connection) -> Preference {
    match read(connection, APPEARANCE).as_ref().map(scheme) {
        Ok(Some(preference)) => preference,
        _ => {
            let theme = read(connection, GTK_THEME).ok();
            match theme.as_ref().and_then(text).and_then(Preference::of_theme) {
                Some(Preference::Dark) => Preference::Dark,
                _ => without_portal(),
            }
        }
    }
}

fn scheme(value: &OwnedVariant) -> Option<Preference> {
    fn of(value: &Variant<'_>) -> Option<Preference> {
        match value {
            Variant::U32(1) => Some(Preference::Dark),
            Variant::U32(2) => Some(Preference::Light),
            Variant::Variant(inner) => of(inner),
            _ => None,
        }
    }
    of(value)
}

fn text(value: &OwnedVariant) -> Option<&str> {
    fn of<'a>(value: &'a Variant<'_>) -> Option<&'a str> {
        match value {
            Variant::Str(text) => Some(text.as_str()),
            Variant::Variant(inner) => of(inner),
            _ => None,
        }
    }
    of(value)
}

fn without_portal() -> Preference {
    if let Some(preference) = std::env::var("GTK_THEME")
        .ok()
        .and_then(|theme| Preference::of_theme(&theme))
    {
        return preference;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    let Some(config) = config else {
        return Preference::Light;
    };
    for version in ["gtk-4.0", "gtk-3.0"] {
        let Ok(settings) = std::fs::read_to_string(config.join(version).join("settings.ini"))
        else {
            continue;
        };
        let setting = |name: &str| {
            settings.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == name).then(|| value.trim().to_string())
            })
        };
        if setting("gtk-application-prefer-dark-theme").is_some_and(|on| on == "1" || on == "true")
        {
            return Preference::Dark;
        }
        if let Some(preference) =
            setting("gtk-theme-name").and_then(|theme| Preference::of_theme(&theme))
        {
            return preference;
        }
    }
    Preference::Light
}

fn read(connection: &Connection, (namespace, key): (&str, &str)) -> zbus::Result<OwnedVariant> {
    let asked = block_on(connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(SETTINGS),
        "ReadOne",
        &(namespace, key),
    ));
    let reply = match asked {
        Ok(reply) => reply,
        Err(_) => block_on(connection.call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(SETTINGS),
            "Read",
            &(namespace, key),
        ))?,
    };
    reply.body().deserialize()
}
