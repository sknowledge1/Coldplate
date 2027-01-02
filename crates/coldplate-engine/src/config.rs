use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use coldplate_ipc::folders::Folders;
use coldplate_ipc::graph::{Block, Graph, Input, Kind};
use coldplate_ipc::pumps::Worked;
use coldplate_ipc::settings::{self, Locked};
use coldplate_ipc::{
    Accounts, Action, AudioFilter, ExportSet, FanOverride, GlobalProfiles, Hotkey, InputValue,
    LogSet, OutputAction, ScreenArea, SensorScaling, ServiceSettings, SoundSource, Unit,
    VirtualSensor,
};
use coldplate_proto::octo::{LedController, SoftwareSensor};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedInputs")]
pub struct SoundInputs(pub [SoundSource; 4]);

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedInputs {
    One(SoundSource),
    Four([SoundSource; 4]),
}

impl From<SavedInputs> for SoundInputs {
    fn from(saved: SavedInputs) -> Self {
        match saved {
            SavedInputs::One(first) => Self([
                first,
                SoundSource::None,
                SoundSource::None,
                SoundSource::None,
            ]),
            SavedInputs::Four(inputs) => Self(inputs),
        }
    }
}

impl Default for SoundInputs {
    fn default() -> Self {
        Self::from(SavedInputs::One(SoundSource::Both))
    }
}

fn read_controllers<T>(
    file: BTreeMap<String, BTreeMap<String, T>>,
    valid: impl Fn(&T) -> bool,
) -> BTreeMap<String, BTreeMap<u8, T>> {
    file.into_iter()
        .map(|(serial, values)| {
            let entries = values
                .into_iter()
                .filter_map(|(key, value)| {
                    let led: u8 = key.strip_prefix("led")?.parse().ok()?;
                    (valid(&value) && (1..=LedController::COUNT as u8).contains(&led))
                        .then_some((led, value))
                })
                .collect();
            (serial, entries)
        })
        .collect()
}

fn write_controllers<T: Copy>(
    values: &BTreeMap<String, BTreeMap<u8, T>>,
) -> BTreeMap<String, BTreeMap<String, T>> {
    values
        .iter()
        .filter(|(_, entries)| !entries.is_empty())
        .map(|(serial, entries)| {
            let entries = entries
                .iter()
                .map(|(led, value)| (format!("led{led}"), *value))
                .collect();
            (serial.clone(), entries)
        })
        .collect()
}

fn one_or_many<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either<T> {
        Many(Vec<T>),
        One(T),
    }
    Ok(match Either::deserialize(deserializer)? {
        Either::Many(many) => many,
        Either::One(one) => vec![one],
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct OldVirtual {
    id: String,
    name: String,
    function: String,
    #[serde(default)]
    inputs: Vec<String>,
    #[serde(default = "one")]
    scale: f64,
    #[serde(default)]
    offset: f64,
    #[serde(default)]
    unit: Unit,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct OldRule {
    name: String,
    enabled: bool,
    value: String,
    above: bool,
    threshold: f64,
    seconds: u32,
    action: Action,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
enum SoftwareSource {
    Plain(String),
    Scaled {
        source: String,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        offset: f64,
    },
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
struct SavedService {
    #[serde(default)]
    start_delay_reset: bool,
    #[serde(flatten)]
    settings: ServiceSettings,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    software_sensors: BTreeMap<String, SoftwareSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    quadro_feeds: Vec<coldplate_ipc::quadro::Feeds>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    quadro_wide_feeds: Vec<coldplate_ipc::quadro::WideFeeds>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aquaero_feeds: Vec<coldplate_ipc::aquaero::Feeds>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    device_descriptions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    aquaero_names: BTreeMap<String, coldplate_ipc::aquaero::Names>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pump_outputs: BTreeMap<String, BTreeMap<String, bool>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    led_screen: BTreeMap<String, BTreeMap<String, ScreenArea>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    led_sound: BTreeMap<String, BTreeMap<String, SoundInputs>>,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    log: Vec<LogSet>,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    export: Vec<ExportSet>,
    #[serde(default)]
    service: SavedService,
    #[serde(default, rename = "virtual", skip_serializing)]
    old_virtual: Vec<OldVirtual>,
    #[serde(default, rename = "rule", skip_serializing)]
    old_rules: Vec<OldRule>,
}

const SETTINGS_VERSION: u32 = 14;
/// Written while nothing newer is used, so an older version keeps reading the file as its own.
const PLAIN_VERSION: u32 = 13;

const NEWER_COPY: &str = "newer-settings";

impl File {
    const KEYS: [&str; 14] = [
        "quadro_feeds",
        "quadro_wide_feeds",
        "aquaero_feeds",
        "software_sensors",
        "device_descriptions",
        "aquaero_names",
        "pump_outputs",
        "led_sound",
        "led_screen",
        "log",
        "export",
        "service",
        "virtual",
        "rule",
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Automation {
    #[serde(default)]
    pub version: u32,
    pub inputs: Vec<InputValue>,
    pub sensors: Vec<VirtualSensor>,
    pub actions: Vec<OutputAction>,
    pub profiles: GlobalProfiles,
    pub hotkeys: Vec<Hotkey>,
    pub overrides: Vec<FanOverride>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quadro_overrides: Vec<coldplate_ipc::quadro::Overrides>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub quadro_feeds: Vec<coldplate_ipc::quadro::Feeds>,
    pub quadro_wide_feeds: Vec<coldplate_ipc::quadro::WideFeeds>,
    pub aquaero_feeds: Vec<coldplate_ipc::aquaero::Feeds>,
    pub software_sensors: [Option<String>; SoftwareSensor::COUNT],
    pub software_scaling: [SensorScaling; SoftwareSensor::COUNT],
    pub descriptions: BTreeMap<String, String>,
    pub aquaero_names: BTreeMap<String, coldplate_ipc::aquaero::Names>,
    pub pump_marks: BTreeMap<String, BTreeMap<u8, bool>>,
    pub screen_areas: BTreeMap<String, BTreeMap<u8, ScreenArea>>,
    pub sound_sources: BTreeMap<String, BTreeMap<u8, SoundInputs>>,
    pub logs: Vec<LogSet>,
    pub exports: Vec<ExportSet>,
    pub service: ServiceSettings,
    pub play: Automation,
    pub accounts: Accounts,
}

#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        error: io::Error,
    },
    Syntax {
        path: PathBuf,
        error: toml::de::Error,
    },
    Json {
        path: PathBuf,
        error: serde_json::Error,
    },
    UnknownSoftwareSensor {
        path: PathBuf,
        key: String,
    },
    QuadroFeeds(PathBuf),
    AquaeroFeeds(PathBuf),
    NotFinite {
        path: PathBuf,
        key: String,
        field: &'static str,
    },
    Newer {
        version: u32,
        error: Box<ConfigError>,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, error } => write!(f, "cannot read {}: {error}", path.display()),
            Self::Syntax { path, error } => write!(f, "{} is damaged: {error}", path.display()),
            Self::Json { path, error } => write!(f, "{} is damaged: {error}", path.display()),
            Self::UnknownSoftwareSensor { path, key } => write!(
                f,
                "{}: {key:?} is not a software sensor; use soft1 to soft{}",
                path.display(),
                SoftwareSensor::COUNT
            ),
            Self::NotFinite { path, key, field } => write!(
                f,
                "{}: {key:?}: {field} has to be a finite number",
                path.display()
            ),
            Self::QuadroFeeds(path) => write!(
                f,
                "{}: invalid or duplicate QUADRO software sensors",
                path.display()
            ),
            Self::AquaeroFeeds(path) => write!(
                f,
                "{}: invalid or duplicate aquaero software sensors",
                path.display()
            ),
            Self::Newer { version, error } => write!(
                f,
                "{error}; these settings come from a newer Coldplate \
                 (settings version {version}, this one knows up to {SETTINGS_VERSION})"
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

fn old_graph(function: &str, inputs: &[String], scale: f64, offset: f64) -> Graph {
    let mut blocks = vec![Block::new(1, Kind::Out, 760.0, 60.0)];
    let mut next_id = 2;
    let mut add = |blocks: &mut Vec<Block>, kind: Kind, x: f32, y: f32, inputs: &[Input]| {
        let id = next_id;
        next_id += 1;
        let mut block = Block::new(id, kind, x, y);
        for (index, input) in inputs.iter().enumerate() {
            block.set_input(index, *input);
        }
        blocks.push(block);
        id
    };
    let sources: Vec<u32> = inputs
        .iter()
        .enumerate()
        .map(|(index, value)| {
            add(
                &mut blocks,
                Kind::source(value.clone()),
                40.0,
                40.0 + 80.0 * index as f32,
                &[],
            )
        })
        .collect();
    let pair = match function {
        "minimum" => Kind::Smaller,
        "maximum" => Kind::Larger,
        "difference" => Kind::Subtract,
        _ => Kind::Add,
    };
    let mut rest = sources.iter().copied();
    let mut result = rest.next();
    for (step, source) in rest.enumerate() {
        let Some(so_far) = result else { break };
        result = Some(add(
            &mut blocks,
            pair.clone(),
            280.0,
            60.0 + 90.0 * step as f32,
            &[Input::From { from: so_far }, Input::From { from: source }],
        ));
    }
    let mut column = 500.0;
    let mut then = |blocks: &mut Vec<Block>, kind: Kind, with: f64, result: &mut Option<u32>| {
        if let Some(so_far) = *result {
            *result = Some(add(
                blocks,
                kind,
                column,
                60.0,
                &[Input::From { from: so_far }, Input::Fixed(with)],
            ));
            column += 90.0;
        }
    };
    if function == "average" && sources.len() > 1 {
        then(&mut blocks, Kind::Divide, sources.len() as f64, &mut result);
    }
    if (scale - 1.0).abs() > f64::EPSILON {
        then(&mut blocks, Kind::Multiply, scale, &mut result);
    }
    if offset.abs() > f64::EPSILON {
        then(&mut blocks, Kind::Add, offset, &mut result);
    }
    if let Some(result) = result {
        blocks[0].set_input(0, Input::From { from: result });
    }
    Graph { blocks }
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            inputs: Vec::new(),
            sensors: Vec::new(),
            actions: Vec::new(),
            profiles: GlobalProfiles::default(),
            hotkeys: Vec::new(),
            overrides: Vec::new(),
            quadro_overrides: Vec::new(),
        }
    }
}

fn left_as_it_came(profile: &coldplate_ipc::GlobalProfile, number: usize) -> bool {
    let made = [coldplate_ipc::Deed::DeviceProfile {
        profile: u8::try_from(number).unwrap_or(0),
        serial: String::new(),
    }];
    let named = |pattern: &str| pattern.replace("{0}", &number.to_string()) == profile.name;
    profile.actions == made
        && profile.colour.is_none()
        && profile.icon.is_empty()
        && (named("Profile {0}")
            || coldplate_ipc::i18n::languages()
                .iter()
                .filter_map(|language| coldplate_ipc::i18n::catalogue(language.code))
                .any(|catalogue| named(catalogue.get("Profile {0}"))))
}

fn made_for_an_override(id: &str) -> bool {
    id.strip_prefix("fan")
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(fan, part)| {
            matches!(fan, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8")
                && matches!(part, "input-offset" | "output-offset" | "output-scale")
        })
}

impl Automation {
    pub(crate) fn worked(&self) -> Worked<'_> {
        Worked {
            sensors: &self.sensors,
            actions: &self.actions,
        }
    }

    /// Of everything with a reading that is worked out from other values.
    pub(crate) fn graphs(&self) -> impl Iterator<Item = &Graph> {
        let sensors = self.sensors.iter().map(|sensor| &sensor.graph);
        sensors.chain(self.actions.iter().map(|action| &action.graph))
    }

    fn bring_up_to_date(&mut self, file: &str) {
        if self.version < 1 {
            let linked: Vec<&str> = self
                .overrides
                .iter()
                .flat_map(|over| [&over.input_source, &over.output_source, &over.scale_source])
                .filter_map(|source| source.strip_prefix("host/input/"))
                .collect();
            for input in &mut self.inputs {
                if made_for_an_override(&input.id) && linked.contains(&input.id.as_str()) {
                    input.restore = false;
                }
            }
        }
        if self.version < 2 {
            for (place, profile) in self.profiles.profiles.iter_mut().enumerate() {
                if left_as_it_came(profile, place + 1) {
                    profile.actions.clear();
                }
            }
        }
        if self.version < 2 && self.profiles.default_profile == 0 {
            self.profiles.default_profile = 1;
        }
        self.profiles.default_profile = self.profiles.default_or_first();
        if self.version < 3 {
            for rule in &mut self.profiles.rules {
                for condition in &mut rule.conditions {
                    if let coldplate_ipc::RuleCondition::Time { from, to, days } = condition {
                        if from == to {
                            *days = 0;
                        }
                        *from = from
                            .saturating_mul(60)
                            .min(coldplate_ipc::RuleCondition::DAY - 1);
                        *to = to.saturating_mul(60).min(coldplate_ipc::RuleCondition::DAY);
                    }
                }
            }
        }
        crate::hotkeys::pin_ids(&mut self.hotkeys);
        crate::reading_ids::pin_all(&mut self.actions, &mut self.hotkeys, file);
        self.version = SETTINGS_VERSION;
    }

    fn take_old(&mut self, sensors: Vec<OldVirtual>, rules: Vec<OldRule>) {
        for old in sensors {
            let taken = self.inputs.iter().any(|input| input.id == old.id)
                || self.sensors.iter().any(|sensor| sensor.id == old.id);
            if taken {
                continue;
            }
            if old.function == "constant" {
                self.inputs.push(InputValue {
                    id: old.id,
                    name: old.name,
                    active: true,
                    unit: old.unit,
                    decimals: 1,
                    minimum: old.offset.min(0.0),
                    maximum: old.offset.max(100.0),
                    startup: old.offset,
                    restore: true,
                    controls: vec![coldplate_ipc::InputControl::slider()],
                    icon: String::new(),
                });
            } else {
                self.sensors.push(VirtualSensor {
                    id: old.id,
                    name: old.name,
                    active: true,
                    unit: old.unit,
                    keep: false,
                    graph: old_graph(&old.function, &old.inputs, old.scale, old.offset),
                });
            }
        }
        for old in rules {
            if self.actions.iter().any(|action| action.name == old.name) {
                continue;
            }
            let mut compare = Block::new(
                3,
                if old.above { Kind::Greater } else { Kind::Less },
                280.0,
                60.0,
            );
            compare.set_input(0, Input::From { from: 2 });
            compare.set_input(1, Input::Fixed(old.threshold));
            let mut out = Block::new(1, Kind::Out, 520.0, 60.0);
            out.set_input(0, Input::From { from: 3 });
            self.actions.push(OutputAction {
                id: String::new(),
                name: old.name,
                active: old.enabled,
                graph: Graph {
                    blocks: vec![
                        out,
                        Block::new(2, Kind::source(old.value), 40.0, 60.0),
                        compare,
                    ],
                },
                action: old.action,
                message: String::new(),
                category: Default::default(),
                delay: old.seconds,
                limit: 0,
                repeat: 0,
                log: false,
            });
        }
    }
}

fn read_json<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| ConfigError::Json {
            path: path.to_path_buf(),
            error,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(ConfigError::Read {
            path: path.to_path_buf(),
            error,
        }),
    }
}

/// Differs after each save of the file.
fn saved_as(path: &Path) -> Option<String> {
    let changed = fs::metadata(path).ok()?.modified().ok()?;
    let text = fs::read_to_string(path).ok()?;
    Some(format!("{changed:?}:{text}"))
}

fn keep_copy(locked: &mut Locked, paths: &[PathBuf]) -> io::Result<()> {
    let mut copies = Vec::new();
    for file in paths {
        let bytes = match fs::read(file) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        copies.push((file.clone(), bytes));
    }
    locked.publish(true, &copies)
}

fn read_error(path: &Path) -> impl FnOnce(io::Error) -> ConfigError + '_ {
    |error| ConfigError::Read {
        path: path.to_path_buf(),
        error,
    }
}

impl Config {
    /// The sources of the software sensors of every QUADRO, from both lists.
    pub fn quadro_sources(&self) -> Vec<coldplate_ipc::quadro::Sources> {
        coldplate_ipc::quadro::sources(&self.quadro_feeds, &self.quadro_wide_feeds)
    }

    fn from_text(
        path: &Path,
        text: &str,
        newer: bool,
    ) -> Result<(Self, Vec<OldVirtual>, Vec<OldRule>), ConfigError> {
        let damaged = |error| ConfigError::Syntax {
            path: path.to_path_buf(),
            error,
        };
        let mut file: File = if newer {
            let mut table: toml::Table = toml::from_str(text).map_err(damaged)?;
            table.retain(|key, _| File::KEYS.contains(&key));
            toml::Value::Table(table).try_into().map_err(damaged)?
        } else {
            toml::from_str(text).map_err(damaged)?
        };
        if !file.service.start_delay_reset {
            file.service.settings.start_delay = 0;
        }
        let mut targets = std::collections::HashSet::new();
        for feeds in &file.quadro_feeds {
            if !feeds.valid() || !targets.insert(&feeds.target.serial) {
                return Err(ConfigError::QuadroFeeds(path.to_owned()));
            }
        }
        let mut targets = std::collections::HashSet::new();
        for feeds in &file.quadro_wide_feeds {
            if !feeds.valid() || !targets.insert(&feeds.target.serial) {
                return Err(ConfigError::QuadroFeeds(path.to_owned()));
            }
        }
        let mut serials = std::collections::HashSet::new();
        for feeds in &file.aquaero_feeds {
            if !feeds.valid() || !serials.insert(&feeds.serial) {
                return Err(ConfigError::AquaeroFeeds(path.to_owned()));
            }
        }
        let mut config = Self {
            quadro_feeds: file.quadro_feeds,
            quadro_wide_feeds: file.quadro_wide_feeds,
            aquaero_feeds: file.aquaero_feeds,
            logs: file.log,
            exports: file
                .export
                .into_iter()
                .filter(|export| !export.path.trim().is_empty() || !export.values.is_empty())
                .collect(),
            service: file.service.settings,
            descriptions: file.device_descriptions,
            aquaero_names: file
                .aquaero_names
                .into_iter()
                .map(|(serial, names)| (serial, names.tidied()))
                .filter(|(_, names)| !names.is_empty())
                .collect(),
            pump_marks: file
                .pump_outputs
                .into_iter()
                .map(|(serial, marks)| {
                    let marks = marks
                        .into_iter()
                        .filter_map(|(key, pump)| {
                            let fan: u8 = key.strip_prefix("fan")?.parse().ok()?;
                            (1..=8).contains(&fan).then_some((fan, pump))
                        })
                        .collect();
                    (serial, marks)
                })
                .collect(),
            screen_areas: read_controllers(file.led_screen, ScreenArea::valid),
            sound_sources: read_controllers(file.led_sound, |_| true),
            ..Self::default()
        };
        for (key, source) in file.software_sensors {
            let sensor = key
                .strip_prefix("soft")
                .and_then(|number| number.parse().ok())
                .and_then(SoftwareSensor::from_number)
                .ok_or_else(|| ConfigError::UnknownSoftwareSensor {
                    path: path.to_path_buf(),
                    key: key.clone(),
                })?;
            let (source, scaling) = match source {
                SoftwareSource::Plain(source) => (source, SensorScaling::NONE),
                SoftwareSource::Scaled {
                    source,
                    scale,
                    offset,
                } if scale.is_finite() && offset.is_finite() => {
                    (source, SensorScaling { scale, offset })
                }
                SoftwareSource::Scaled { scale, .. } => {
                    let field = if scale.is_finite() { "offset" } else { "scale" };
                    return Err(ConfigError::NotFinite {
                        path: path.to_path_buf(),
                        key,
                        field,
                    });
                }
            };
            config.software_sensors[sensor.index()] = Some(source);
            config.software_scaling[sensor.index()] = scaling;
        }
        for old in &file.old_virtual {
            for (field, number) in [("scale", old.scale), ("offset", old.offset)] {
                if !number.is_finite() {
                    let key = old.id.clone();
                    return Err(ConfigError::NotFinite {
                        path: path.to_path_buf(),
                        key,
                        field,
                    });
                }
            }
        }
        if let Some(old) = file.old_rules.iter().find(|old| !old.threshold.is_finite()) {
            let key = old.name.clone();
            return Err(ConfigError::NotFinite {
                path: path.to_path_buf(),
                key,
                field: "threshold",
            });
        }
        config
            .service
            .audio
            .filters
            .iter_mut()
            .for_each(AudioFilter::tidy);
        Ok((config, file.old_virtual, file.old_rules))
    }

    fn automation_path(path: &Path) -> PathBuf {
        path.with_file_name("automation.json")
    }

    fn accounts_path(path: &Path) -> PathBuf {
        path.with_file_name("accounts.json")
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let _guard = settings::read(settings::parent(path))
            .map_err(read_error(path))?
            .ok_or_else(|| read_error(path)(io::ErrorKind::NotFound.into()))?;
        let text = fs::read_to_string(path).map_err(read_error(path))?;
        Self::load_from(path, &text)
    }

    fn version_in(file: &Path) -> Option<u32> {
        #[derive(Deserialize)]
        struct Stamp {
            #[serde(default)]
            version: u32,
        }
        let text = fs::read_to_string(file).ok()?;
        let stamp: Stamp = serde_json::from_str(&text).ok()?;
        Some(stamp.version)
    }

    fn newer_version(path: &Path) -> Option<u32> {
        Self::version_in(&Self::automation_path(path)).filter(|version| *version > SETTINGS_VERSION)
    }

    pub fn from_newer(path: &Path) -> bool {
        let Ok(Some(_guard)) = settings::read(settings::parent(path)) else {
            return false;
        };
        Self::newer_version(path).is_some()
    }

    pub fn offers_back(path: &Path) -> bool {
        let Ok(Some(_guard)) = settings::read(settings::parent(path)) else {
            return false;
        };
        let now = Self::automation_path(path);
        let kept = now
            .file_name()
            .map(|name| Self::newer_copy(path).join(name));
        match (
            kept.as_deref().and_then(Self::version_in),
            Self::version_in(&now),
        ) {
            (Some(kept), Some(now)) => now < kept && kept <= SETTINGS_VERSION,
            _ => false,
        }
    }

    fn load_from(path: &Path, text: &str) -> Result<Self, ConfigError> {
        let newer = Self::newer_version(path);
        Self::read_all(path, text, newer.is_some()).map_err(|error| match newer {
            Some(version) => ConfigError::Newer {
                version,
                error: Box::new(error),
            },
            None => error,
        })
    }

    fn read_all(path: &Path, text: &str, newer: bool) -> Result<Self, ConfigError> {
        let (mut config, sensors, rules) = Self::from_text(path, text, newer)?;
        let automation = Self::automation_path(path);
        config.play = read_json(&automation)?;
        config.play.take_old(sensors, rules);
        let file = saved_as(&automation)
            .or_else(|| saved_as(path))
            .unwrap_or_default();
        config.play.bring_up_to_date(&file);
        config.accounts = read_json(&Self::accounts_path(path))?;
        config.service.start_delay = config
            .service
            .start_delay
            .min(coldplate_ipc::MOST_START_DELAY);
        config.service.wake_hold = config.service.wake_hold.min(coldplate_ipc::MOST_WAKE_HOLD);
        Ok(config)
    }

    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        let _guard = Locked::open(settings::parent(path)).map_err(read_error(path))?;
        match fs::read_to_string(path) {
            Ok(text) => Self::load_from(path, &text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::load_from(path, ""),
            Err(error) => Err(ConfigError::Read {
                path: path.to_path_buf(),
                error,
            }),
        }
    }

    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        let software_sensors = self
            .software_sensors
            .iter()
            .enumerate()
            .filter_map(|(index, source)| {
                let source = source.clone()?;
                let scaling = self.software_scaling[index];
                let source = if scaling.is_none() {
                    SoftwareSource::Plain(source)
                } else {
                    SoftwareSource::Scaled {
                        source,
                        scale: scaling.scale,
                        offset: scaling.offset,
                    }
                };
                Some((format!("soft{}", index + 1), source))
            })
            .collect();
        let file = File {
            quadro_feeds: self.quadro_feeds.clone(),
            quadro_wide_feeds: self.quadro_wide_feeds.clone(),
            aquaero_feeds: self.aquaero_feeds.clone(),
            software_sensors,
            device_descriptions: self
                .descriptions
                .iter()
                .filter(|(_, text)| !text.is_empty())
                .map(|(serial, text)| (serial.clone(), text.clone()))
                .collect(),
            aquaero_names: self.aquaero_names.clone(),
            pump_outputs: self
                .pump_marks
                .iter()
                .filter(|(_, marks)| !marks.is_empty())
                .map(|(serial, marks)| {
                    let marks = marks
                        .iter()
                        .map(|(fan, pump)| (format!("fan{fan}"), *pump))
                        .collect();
                    (serial.clone(), marks)
                })
                .collect(),
            led_screen: write_controllers(&self.screen_areas),
            led_sound: write_controllers(&self.sound_sources),
            log: self.logs.clone(),
            export: self.exports.clone(),
            service: SavedService {
                start_delay_reset: true,
                settings: self.service.clone(),
            },
            old_virtual: Vec::new(),
            old_rules: Vec::new(),
        };
        toml::to_string(&file)
    }

    pub fn newer_copy(path: &Path) -> PathBuf {
        path.with_file_name(NEWER_COPY)
    }

    pub fn keep_newer(path: &Path) -> io::Result<Option<PathBuf>> {
        let mut locked = Locked::open(settings::parent(path))?;
        Self::keep_newer_locked(path, &mut locked)
    }

    fn keep_newer_locked(path: &Path, locked: &mut Locked) -> io::Result<Option<PathBuf>> {
        if Self::newer_version(path).is_none() {
            return Ok(None);
        }
        keep_copy(
            locked,
            &[
                Self::automation_path(path),
                path.to_path_buf(),
                Self::accounts_path(path),
            ],
        )?;
        Ok(Some(Self::newer_copy(path)))
    }

    pub fn keep_newer_file(path: &Path) -> io::Result<PathBuf> {
        let mut locked = Locked::open(settings::parent(path))?;
        keep_copy(&mut locked, &[path.to_path_buf()])?;
        Ok(Self::newer_copy(path))
    }

    pub(crate) fn save_octo(path: &Path, previous: Option<&str>, serial: &str) -> io::Result<()> {
        Self::save_choice(path, "octo", previous, serial, || {
            coldplate_ipc::i18n::tr(
                "The saved OCTO choice changed. Restart the service and check it again.",
            )
        })
    }

    pub(crate) fn save_aquaero(
        path: &Path,
        previous: Option<&str>,
        serial: &str,
    ) -> io::Result<()> {
        Self::save_choice(path, "aquaero", previous, serial, || {
            coldplate_ipc::i18n::tr(
                "The saved aquaero choice changed. Check the System page and choose again.",
            )
        })
    }

    fn save_choice(
        path: &Path,
        key: &str,
        previous: Option<&str>,
        serial: &str,
        message: fn() -> String,
    ) -> io::Result<()> {
        let mut locked = Locked::open(settings::parent(path))?;
        let mut table = match fs::read_to_string(path) {
            Ok(text) => toml::from_str::<toml::Table>(&text).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => toml::Table::new(),
            Err(error) => return Err(error),
        };
        let changed = || io::Error::other(message());
        let service = table
            .entry("service")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
            .ok_or_else(changed)?;
        let saved = service
            .get(key)
            .map(|v| v.as_str().ok_or_else(changed))
            .transpose()?;
        if saved == Some(serial) {
            return Ok(());
        }
        if saved != previous {
            return Err(changed());
        }
        service.insert(key.into(), toml::Value::String(serial.to_owned()));
        let bytes = toml::to_string(&table)
            .map_err(io::Error::other)?
            .into_bytes();
        Self::keep_newer_locked(path, &mut locked)?;
        locked.publish(false, &[(path.to_path_buf(), Some(bytes))])
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let settings = self.to_toml().map_err(io::Error::other)?;
        let plain = self.play.quadro_overrides.is_empty() && self.quadro_wide_feeds.is_empty();
        let play = Automation {
            version: if plain {
                PLAIN_VERSION
            } else {
                SETTINGS_VERSION
            },
            ..self.play.clone()
        };
        let automation = serde_json::to_vec_pretty(&play)?;
        let accounts = serde_json::to_vec_pretty(&self.accounts)?;
        Self::from_text(path, &settings, false).map_err(io::Error::other)?;
        serde_json::from_slice::<Automation>(&automation)?;
        serde_json::from_slice::<Accounts>(&accounts)?;

        let mut locked = Locked::open(settings::parent(path))?;
        Self::keep_newer_locked(path, &mut locked)?;
        locked.publish(
            false,
            &[
                (Self::automation_path(path), Some(automation)),
                (path.to_path_buf(), Some(settings.into_bytes())),
                (Self::accounts_path(path), Some(accounts)),
            ],
        )
    }

    pub fn default_path() -> Option<PathBuf> {
        Some(Folders::current()?.engine_file())
    }
}

#[cfg(test)]
mod saved;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_a_newer_coldplate_and_their_pump_marks_are_never_lost() {
        let _no_program_starts = crate::PROGRAM_STARTS.read().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("engine.toml");
        let engine = "later = 1\n\n[pump_outputs.TEST0001]\nfan1 = true\n";
        let newer = r#"{"version": 99, "later": [40]}"#;
        fs::write(&path, engine).unwrap();
        fs::write(Config::automation_path(&path), newer).unwrap();
        let config = Config::load_or_default(&path).unwrap();
        assert_eq!(config.pump_marks["TEST0001"].get(&1), Some(&true));

        let kept = Config::newer_copy(&path);
        fs::write(&kept, "").unwrap();
        assert!(config.save(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), engine);
        assert_eq!(
            fs::read_to_string(Config::automation_path(&path)).unwrap(),
            newer
        );

        fs::remove_file(&kept).unwrap();
        config.save(&path).unwrap();
        assert_eq!(
            fs::read_to_string(kept.join("engine.toml")).unwrap(),
            engine
        );
        assert_eq!(
            fs::read_to_string(kept.join("automation.json")).unwrap(),
            newer
        );
        let saved = Config::load_or_default(&path).unwrap();
        assert_eq!(saved.pump_marks, config.pump_marks);

        let engine = "[pump_outputs.TEST0001]\nfan2 = true\n";
        let later = r#"{"version": 100}"#;
        fs::write(&path, engine).unwrap();
        fs::write(Config::automation_path(&path), later).unwrap();
        config.save(&path).unwrap();
        assert_eq!(
            fs::read_to_string(kept.join("engine.toml")).unwrap(),
            engine
        );
    }
}
