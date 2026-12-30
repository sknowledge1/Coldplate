use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use coldplate_ipc::graph::{
    Block, Graph, Input, Kind, LONGEST_DELAY, LONGEST_SPAN, MOST_BLOCKS, Missing, Rounding,
};
use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::values::held_unit;
use coldplate_ipc::{Unit, VirtualSensor};
use roxmltree::{Document, Node as Xml};

use super::page_import::{Automation, Known, automation_value, child, id_key, text, value_id};

#[derive(Debug, Clone, PartialEq)]
pub struct ImportedSensor {
    pub sensor: VirtualSensor,
    pub left_out: usize,
    pub sources_to_choose: usize,
    pub differing: usize,
    pub wires_dropped: usize,
    pub unreadable: usize,
    pub unit_written: Option<Unit>,
}

#[derive(Clone, Copy)]
enum Pin {
    LeftOut,
    Output(usize),
    Input(usize, usize),
    Other,
}

const UNITS: [(u32, Unit); 46] = [
    (0, Unit::Number),
    (1, Unit::Rational),
    (24, Unit::Rpm),
    (25, Unit::Percent),
    (26, Unit::FramesPerSecond),
    (27, Unit::Milliampere),
    (28, Unit::Ampere),
    (29, Unit::Millivolt),
    (30, Unit::Volt),
    (31, Unit::Celsius),
    (32, Unit::Fahrenheit),
    (33, Unit::LitrePerHour),
    (34, Unit::LitrePerMinute),
    (35, Unit::GallonPerHour),
    (36, Unit::GallonPerMinute),
    (37, Unit::Hertz),
    (38, Unit::Kilohertz),
    (39, Unit::Megahertz),
    (40, Unit::Gigahertz),
    (41, Unit::Milliwatt),
    (42, Unit::Watt),
    (43, Unit::Kilowatt),
    (44, Unit::Millisecond),
    (45, Unit::Second),
    (46, Unit::Minute),
    (47, Unit::Hour),
    (48, Unit::Day),
    (53, Unit::Millibar),
    (54, Unit::Bar),
    (55, Unit::Times),
    (56, Unit::MegabyteDecimal),
    (57, Unit::GigabyteDecimal),
    (58, Unit::Terabyte),
    (64, Unit::MegabytePerSecond),
    (65, Unit::KilobytePerSecond),
    (66, Unit::Kelvin),
    (76, Unit::RelativeHumidity),
    (77, Unit::Litre),
    (78, Unit::Ohm),
    (79, Unit::Kilohm),
    (80, Unit::Megohm),
    (81, Unit::Millimetre),
    (82, Unit::Centimetre),
    (83, Unit::Metre),
    (84, Unit::Kilometre),
    (85, Unit::MicrosiemensPerCentimetre),
];

const CLOCK: [(&str, &str); 18] = [
    ("sec", "second"),
    ("min", "minute"),
    ("hour", "hour"),
    ("day", "day"),
    ("dayofweek", "day-of-week"),
    ("dayofyear", "day-of-year"),
    ("month", "month"),
    ("year", "year"),
    ("timestamp", "unix"),
    ("sysuptime", "uptime"),
    ("utc/sec", "utc/second"),
    ("utc/min", "utc/minutes"),
    ("utc/hour", "utc/hours"),
    ("utc/day", "utc/day"),
    ("utc/dayofweek", "utc/day-of-week"),
    ("utc/dayofyear", "utc/day-of-year"),
    ("utc/month", "utc/month"),
    ("utc/year", "utc/year"),
];

const CLOCK_FOLDER: &str = "data\\sensor\\systemtime/";

const PINS: [(&str, &str); 4] = [
    ("Enable", "EN"),
    ("Reset", "RES"),
    ("Time", "T"),
    ("Count", "CNT"),
];

impl ImportedSensor {
    pub fn remarks(&self) -> Option<String> {
        let mut remarks = Vec::new();
        if self.left_out > 0 {
            remarks.push(trn(
                "{n} block is of a kind or setting Coldplate does not have and was left out; \
                 inputs wired to it get no value",
                "{n} blocks are of a kind or setting Coldplate does not have and were left out; \
                 inputs wired to them get no value",
                self.left_out,
                &[],
            ));
        }
        if self.sources_to_choose > 0 {
            remarks.push(trn(
                "{n} data source reads a value this computer does not have; choose one in its \
                 settings",
                "{n} data sources read values this computer does not have; choose them in their \
                 settings",
                self.sources_to_choose,
                &[],
            ));
        }
        if self.differing > 0 {
            remarks.push(trn(
                "{n} block, a low pass over 2 s or less or a trend over exactly 2 s, is kept, \
                 but Coldplate works out its result differently from the Windows software",
                "{n} blocks, low passes over 2 s or less or trends over exactly 2 s, are kept, \
                 but Coldplate works out their results differently from the Windows software",
                self.differing,
                &[],
            ));
        }
        if self.wires_dropped > 0 {
            remarks.push(trn(
                "{n} wire joins pins Coldplate cannot place and was left out; the input it led \
                 to keeps its preset",
                "{n} wires join pins Coldplate cannot place and were left out; the inputs they \
                 led to keep their preset",
                self.wires_dropped,
                &[],
            ));
        }
        if self.unreadable > 0 {
            remarks.push(trn(
                "{n} setting cannot be read and takes its preset",
                "{n} settings cannot be read and take their presets",
                self.unreadable,
                &[],
            ));
        }
        if let Some(written) = self.unit_written {
            // i18n: {0} and {1} are units, such as "°F" and "°C"
            remarks.push(trf(
                "{0} is shown as {1}, so the number goes on unchanged",
                &[&written.symbol(), &self.sensor.unit.symbol()],
            ));
        }
        // i18n: also after a virtual sensor file was read
        (!remarks.is_empty()).then(|| trf("Imported. {0}.", &[&remarks.join("; ")]))
    }
}

struct Parameters<'a> {
    found: HashMap<&'a str, (Option<Option<f64>>, &'a str)>,
    unreadable: Cell<usize>,
}

impl<'a> Parameters<'a> {
    fn of(node: Xml<'a, 'a>) -> Self {
        let mut found = HashMap::new();
        if let Some(list) = child(node, "Parameters") {
            for parameter in list.children().filter(Xml::is_element) {
                let Some(name) = text(parameter, "Name") else {
                    continue;
                };
                let value = text(parameter, "Value")
                    .filter(|value| !value.is_empty())
                    .map(|value| value.parse::<f64>().ok().filter(|value| value.is_finite()));
                let words = child(parameter, "Text")
                    .and_then(|words| words.text())
                    .unwrap_or("");
                found.insert(name, (value, words));
            }
        }
        Self {
            found,
            unreadable: Cell::new(0),
        }
    }

    fn number(&self, name: &str, otherwise: f64) -> f64 {
        match self.found.get(name).and_then(|(value, _)| *value) {
            Some(Some(value)) => value,
            Some(None) => {
                self.unreadable.set(self.unreadable.get() + 1);
                otherwise
            }
            None => otherwise,
        }
    }

    fn whole(&self, name: &str, otherwise: f64, from: f64, to: f64) -> u32 {
        self.number(name, otherwise).round().clamp(from, to) as u32
    }

    fn words(&self, name: &str) -> &'a str {
        self.found.get(name).map_or("", |(_, words)| words)
    }
}

pub fn cut(text: &str, chars: usize, bytes: usize) -> String {
    let mut end = 0;
    for (at, letter) in text.char_indices().take(chars) {
        if at + letter.len_utf8() > bytes {
            break;
        }
        end = at + letter.len_utf8();
    }
    text[..end].to_string()
}

fn table(settings: &str) -> Option<Kind> {
    let read: serde_json::Value = serde_json::from_str(settings).ok()?;
    let steps = match read.get("Mode").and_then(serde_json::Value::as_i64) {
        None | Some(0) => false,
        Some(1) => true,
        Some(_) => return None,
    };
    let mut points = Vec::new();
    for item in read.get("Items")?.as_array()? {
        let input = item.get("InputValue")?.as_f64()?;
        let output = item.get("OutputValue")?.as_f64()?;
        points.push((input, output));
    }
    if points.is_empty() || points.len() > 64 {
        return None;
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(Kind::Table { points, steps })
}

fn kind_of(element: &str, parameters: &Parameters) -> Option<(Kind, bool)> {
    let seconds = |name: &str, otherwise: f64| {
        parameters.whole(name, otherwise, 1.0, f64::from(LONGEST_SPAN))
    };
    let kind = match element {
        "Output" => Kind::Out,
        "Source" => Kind::Source {
            value: String::new(),
            fallback_seconds: seconds("fallbacktime", 10.0),
            fallback: parameters.number("fallback", 100.0),
            test_value: parameters.number("test_data_value", 100.0),
            test_seconds: seconds("test_data_time", 2.0),
            missing: Missing::Fallback,
        },
        "Constant" => Kind::Constant {
            value: parameters.number("value", 0.0),
        },
        "ProcessInput" if parameters.number("mode", 0.0) == 0.0 => Kind::Process {
            name: cut(parameters.words("process").trim(), 100, 200),
        },
        "Random" => Kind::Random {
            minimum: parameters.number("min", 0.0),
            maximum: parameters.number("max", 100.0),
        },
        "GeneratorLinear" => Kind::Ramp,
        "GeneratorTriangle" => Kind::Triangle,
        "GeneratorRectangle" => Kind::Square,
        "GeneratorSawtooth" => Kind::Sawtooth,
        "GeneratorSine" => Kind::Sine,
        "GeneratorCount" => Kind::Counter,
        "Comment" => Kind::Comment {
            text: cut(parameters.words("comment"), 1000, 2000),
            width: parameters.number("width", 180.0).clamp(50.0, 2000.0) as f32,
            height: parameters.number("height", 60.0).clamp(30.0, 1000.0) as f32,
        },
        "Sum" => Kind::Add,
        "Subtract" => Kind::Subtract,
        "Multiply" => Kind::Multiply,
        "Divide" => Kind::Divide,
        "Min" => Kind::Smaller,
        "Max" => Kind::Larger,
        "Average" => Kind::Mean,
        "RoundNumber" => Kind::Round {
            digits: parameters.whole("digits", 0.0, 0.0, 6.0) as u8,
            mode: match parameters.number("mode", 0.0) {
                0.0 => Rounding::Nearest,
                1.0 => Rounding::Down,
                2.0 => Rounding::Up,
                _ => return None,
            },
        },
        "CurveMatch" => table(parameters.words("settings"))?,
        "Log" => Kind::Logarithm,
        "Pow" => Kind::Power,
        "Sin" => Kind::Sin,
        "Cos" => Kind::Cos,
        "Tan" => Kind::Tan,
        "Sqrt" => Kind::SquareRoot,
        "FilterPeakHold" => Kind::Peak {
            seconds: seconds("time", 10.0),
        },
        "FilterMinHold" => Kind::Lowest {
            seconds: seconds("time", 10.0),
        },
        "FilterLowPassMovingAverage" => Kind::Average {
            seconds: seconds("time", 10.0),
        },
        "FilterLowPassDynamic" => {
            let seconds = seconds("time", 10.0);
            let kind = Kind::LowPass {
                seconds,
                damping: parameters.number("damping", 25.0).clamp(0.0, 100.0),
            };
            return Some((kind, seconds <= 2));
        }
        "Trend" => {
            let seconds = seconds("time", 10.0);
            return Some((Kind::Trend { seconds }, seconds == 2));
        }
        "Limiter" => Kind::Limit {
            minimum: parameters.number("min", -100.0),
            maximum: parameters.number("max", 100.0),
        },
        "CompareLess" => Kind::Less,
        "CompareLessOrEqual" => Kind::LessOrEqual,
        "CompareEqual" => Kind::Equal,
        "CompareBiggerOrEqual" => Kind::GreaterOrEqual,
        "CompareBigger" => Kind::Greater,
        "CompareNotEqual" => Kind::NotEqual,
        "LogicAnd" => Kind::And,
        "LogicOr" => Kind::Or,
        "LogicNot" => Kind::Not,
        "Switch" => Kind::Switch,
        "SampleHold" => Kind::Memory,
        "Memory" => Kind::Storage,
        "Trigger" => Kind::Trigger,
        "DelayOn" => Kind::OnDelay {
            seconds: parameters.whole("delay", 1.0, 0.0, f64::from(LONGEST_DELAY)),
        },
        "DelayOff" => Kind::OffDelay {
            seconds: parameters.whole("delay", 1.0, 0.0, f64::from(LONGEST_DELAY)),
        },
        _ => return None,
    };
    Some((kind, false))
}

fn clock(path: &str) -> Option<String> {
    let part = path.strip_prefix(CLOCK_FOLDER)?;
    CLOCK
        .iter()
        .find(|(written, _)| *written == part)
        .map(|(_, id)| format!("host/time/{id}"))
}

fn source_value(
    parameters: &Parameters,
    known: Known,
    values: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let device = parameters.words("device").trim();
    let serial = parameters.words("serial").trim();
    let path = parameters.words("path").trim();
    let name = parameters.words("name").trim();
    let names: Vec<String> = (!name.is_empty())
        .then(|| name.to_string())
        .into_iter()
        .collect();
    let connection = format!("{device}:{serial}:{path}");
    value_id(&connection)
        .and_then(|value| known.own(&value, &names))
        .or_else(|| {
            let (kind, id) = automation_value(&connection)?;
            match kind {
                Automation::Input => known.input_by_id(&id).or_else(|| known.value(kind, &names)),
                Automation::Virtual => known.value(kind, &names),
            }
        })
        .or_else(|| clock(path))
        .or_else(|| (!name.is_empty()).then(|| values(name)).flatten())
}

fn pins<'a>(node: Xml<'a, 'a>) -> impl Iterator<Item = (String, &'a str, bool)> {
    child(node, "IoNodes")
        .into_iter()
        .flat_map(|list| list.children())
        .filter(Xml::is_element)
        .filter_map(|pin| {
            let id = text(pin, "Id").map(id_key).filter(|id| !id.is_empty())?;
            let output = text(pin, "Dir") == Some("Output");
            Some((id, text(pin, "Name").unwrap_or(""), output))
        })
}

pub fn import(
    file: &str,
    known: Known,
    values: &dyn Fn(&str) -> Option<String>,
) -> Result<ImportedSensor, String> {
    let wrong = || tr("The file is not a virtual sensor file.");
    let document =
        Document::parse(file.trim_start_matches('\u{feff}').trim_start()).map_err(|_| wrong())?;
    let root = document.root_element();
    let item = child(root, "Item")
        .filter(|_| root.tag_name().name() == "VirtualSoftwareSensorItem")
        .ok_or_else(wrong)?;
    let mut imported = ImportedSensor {
        sensor: VirtualSensor {
            id: String::new(),
            name: String::new(),
            active: false,
            unit: Unit::Rational,
            keep: false,
            graph: Graph { blocks: Vec::new() },
        },
        left_out: 0,
        sources_to_choose: 0,
        differing: 0,
        wires_dropped: 0,
        unreadable: 0,
        unit_written: None,
    };
    let mut ends: HashMap<String, Pin> = HashMap::new();
    let mut stand_ins = HashSet::new();
    let nodes = child(item, "Items")
        .into_iter()
        .flat_map(|items| items.children())
        .filter(|node| {
            node.is_element() && node.tag_name().name() == "VirtualSoftwareSensorNodeSettings"
        });
    for node in nodes {
        let element = text(node, "ElementType").unwrap_or("");
        let name = text(node, "Name").unwrap_or("");
        let place = child(node, "UiSettings");
        let at = |axis: &str| {
            place
                .and_then(|place| text(place, axis))
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| value.is_finite())
                .unwrap_or(0.0)
        };
        let index = imported.sensor.graph.blocks.len();
        let parameters = Parameters::of(node);
        let mut kind = match kind_of(element, &parameters) {
            Some((kind, differs)) => {
                imported.differing += usize::from(differs);
                kind
            }
            None => {
                imported.left_out += 1;
                let mut feeds = false;
                for (id, _, output) in pins(node) {
                    feeds |= output;
                    ends.insert(
                        id,
                        if output {
                            Pin::Output(index)
                        } else {
                            Pin::LeftOut
                        },
                    );
                }
                if feeds {
                    let stand_in = Kind::Source {
                        value: String::new(),
                        fallback_seconds: 10,
                        fallback: 100.0,
                        test_value: 100.0,
                        test_seconds: 2,
                        missing: Missing::NoValue,
                    };
                    let mut block = Block::new(index as u32 + 1, stand_in, at("X"), at("Y"));
                    block.name = name.chars().take(40).collect();
                    imported.sensor.graph.blocks.push(block);
                    stand_ins.insert(index as u32 + 1);
                }
                continue;
            }
        };
        if let Kind::Source { value, .. } = &mut kind {
            let named = ["device", "path", "name"]
                .iter()
                .any(|key| !parameters.words(key).trim().is_empty());
            match source_value(&parameters, known, values) {
                Some(found) => *value = found,
                None => imported.sources_to_choose += usize::from(named),
            }
        }
        if kind == Kind::Out {
            imported.sensor.name = name.chars().take(60).collect();
            let code = parameters.number("unit", 0.0);
            let written = UNITS
                .iter()
                .find(|(written, _)| f64::from(*written) == code)
                .map_or(Unit::Rational, |(_, unit)| *unit);
            imported.sensor.unit = held_unit(written);
            imported.unit_written = (imported.sensor.unit != written).then_some(written);
        }
        imported.unreadable += parameters.unreadable.get();
        let mut block = Block::new(index as u32 + 1, kind, at("X"), at("Y"));
        if block.kind != Kind::Out {
            block.name = name.chars().take(40).collect();
        }
        for (id, pin_name, output) in pins(node) {
            let port = if output {
                None
            } else if block.kind == Kind::Out {
                (pin_name == "In").then_some(0)
            } else {
                let label = PINS
                    .iter()
                    .find(|(written, _)| *written == pin_name)
                    .map_or(pin_name, |(_, label)| label);
                block
                    .kind
                    .ports()
                    .iter()
                    .position(|port| port.label == label)
            };
            let end = match (output, port) {
                (true, _) if block.kind.has_output() || block.kind == Kind::Out => {
                    Pin::Output(index)
                }
                (false, Some(port)) => Pin::Input(index, port),
                _ => Pin::Other,
            };
            ends.insert(id, end);
        }
        imported.sensor.graph.blocks.push(block);
    }
    let Some(out) = imported
        .sensor
        .graph
        .blocks
        .iter()
        .position(|block| block.kind == Kind::Out)
    else {
        return Err(wrong());
    };
    let wires: Vec<(Pin, Pin)> = child(item, "Connections")
        .into_iter()
        .flat_map(|list| list.children())
        .filter(Xml::is_element)
        .map(|wire| {
            let end = |name: &str| {
                text(wire, name)
                    .and_then(|id| ends.get(&id_key(id)).copied())
                    .unwrap_or(Pin::Other)
            };
            (end("SourceId"), end("DestId"))
        })
        .collect();
    let fed_out = wires
        .iter()
        .filter_map(|wire| match *wire {
            (Pin::Output(from), Pin::Input(to, 0)) if to == out && from != out => Some(from),
            _ => None,
        })
        .next_back();
    let in_lost = wires.iter().any(|wire| match *wire {
        (Pin::Output(_), _) => false,
        (_, Pin::Input(to, 0)) => to == out,
        _ => false,
    });
    for wire in wires {
        let (from, to, port) = match wire {
            (Pin::LeftOut, _) | (_, Pin::LeftOut) => continue,
            (Pin::Output(from), Pin::Input(to, port)) => match (from == out, fed_out) {
                (false, _) => (from, to, port),
                (true, Some(fed)) => (fed, to, port),
                (true, None) => {
                    imported.wires_dropped += usize::from(!in_lost);
                    continue;
                }
            },
            _ => {
                imported.wires_dropped += 1;
                continue;
            }
        };
        let from = imported.sensor.graph.blocks[from].id;
        imported.sensor.graph.blocks[to].set_input(port, Input::From { from });
    }
    let fed: HashSet<u32> = imported
        .sensor
        .graph
        .blocks
        .iter()
        .flat_map(|block| &block.inputs)
        .filter_map(|input| match input {
            Input::From { from } => Some(*from),
            Input::Fixed(_) => None,
        })
        .collect();
    imported
        .sensor
        .graph
        .blocks
        .retain(|block| !stand_ins.contains(&block.id) || fed.contains(&block.id));
    if let Some(problem) = imported.sensor.graph.problem() {
        return Err(problem);
    }
    Ok(imported)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportedSensor {
    pub text: String,
    pub sources_to_choose: usize,
}

impl ExportedSensor {
    pub fn remarks(&self) -> Option<String> {
        (self.sources_to_choose > 0).then(|| {
            trn(
                "Exported. In the Windows software, choose the value of {n} data source again.",
                "Exported. In the Windows software, choose the values of {n} data sources again.",
                self.sources_to_choose,
                &[],
            )
        })
    }
}

enum Setting {
    Number(f64),
    Words(String),
}

fn element_of(kind: &Kind) -> Option<(&'static str, Vec<(&'static str, Setting)>)> {
    use Setting::{Number, Words};
    let time = |seconds: &u32| vec![("time", Number(f64::from(*seconds)))];
    let found = match kind {
        Kind::Out => ("Output", Vec::new()),
        Kind::Source {
            fallback_seconds,
            fallback,
            test_value,
            test_seconds,
            ..
        } => (
            "Source",
            vec![
                ("fallbacktime", Number(f64::from(*fallback_seconds))),
                ("fallback", Number(*fallback)),
                ("test_data_value", Number(*test_value)),
                ("test_data_time", Number(f64::from(*test_seconds))),
            ],
        ),
        Kind::Constant { value } => ("Constant", vec![("value", Number(*value))]),
        Kind::Process { name } => (
            "ProcessInput",
            vec![("process", Words(name.clone())), ("mode", Number(0.0))],
        ),
        Kind::Random { minimum, maximum } => (
            "Random",
            vec![("min", Number(*minimum)), ("max", Number(*maximum))],
        ),
        Kind::Ramp => ("GeneratorLinear", Vec::new()),
        Kind::Triangle => ("GeneratorTriangle", Vec::new()),
        Kind::Square => ("GeneratorRectangle", Vec::new()),
        Kind::Sawtooth => ("GeneratorSawtooth", Vec::new()),
        Kind::Sine => ("GeneratorSine", Vec::new()),
        Kind::Counter => ("GeneratorCount", Vec::new()),
        Kind::Comment {
            text,
            width,
            height,
        } => (
            "Comment",
            vec![
                ("comment", Words(text.clone())),
                ("width", Number(f64::from(width.round()))),
                ("height", Number(f64::from(height.round()))),
            ],
        ),
        Kind::Add => ("Sum", Vec::new()),
        Kind::Subtract => ("Subtract", Vec::new()),
        Kind::Multiply => ("Multiply", Vec::new()),
        Kind::Divide => ("Divide", Vec::new()),
        Kind::Smaller => ("Min", Vec::new()),
        Kind::Larger => ("Max", Vec::new()),
        Kind::Mean => ("Average", Vec::new()),
        Kind::Round { digits, mode } => (
            "RoundNumber",
            vec![
                ("digits", Number(f64::from(*digits))),
                (
                    "mode",
                    Number(match mode {
                        Rounding::Nearest => 0.0,
                        Rounding::Down => 1.0,
                        Rounding::Up => 2.0,
                    }),
                ),
            ],
        ),
        Kind::Table { points, steps } => {
            let items: Vec<String> = points
                .iter()
                .map(|(input, output)| {
                    format!(
                        "{{\"InputValue\":{},\"OutputValue\":{}}}",
                        number(*input),
                        number(*output)
                    )
                })
                .collect();
            let settings = format!(
                "{{\"Mode\":{},\"Items\":[{}]}}",
                u8::from(*steps),
                items.join(",")
            );
            ("CurveMatch", vec![("settings", Words(settings))])
        }
        Kind::Logarithm => ("Log", Vec::new()),
        Kind::Power => ("Pow", Vec::new()),
        Kind::Sin => ("Sin", Vec::new()),
        Kind::Cos => ("Cos", Vec::new()),
        Kind::Tan => ("Tan", Vec::new()),
        Kind::SquareRoot => ("Sqrt", Vec::new()),
        Kind::Peak { seconds } => ("FilterPeakHold", time(seconds)),
        Kind::Lowest { seconds } => ("FilterMinHold", time(seconds)),
        Kind::Average { seconds } => ("FilterLowPassMovingAverage", time(seconds)),
        Kind::LowPass { seconds, damping } => {
            let mut settings = time(seconds);
            settings.push(("damping", Number(*damping)));
            ("FilterLowPassDynamic", settings)
        }
        Kind::Trend { seconds } => ("Trend", time(seconds)),
        Kind::Limit { minimum, maximum } => (
            "Limiter",
            vec![("min", Number(*minimum)), ("max", Number(*maximum))],
        ),
        Kind::Less => ("CompareLess", Vec::new()),
        Kind::LessOrEqual => ("CompareLessOrEqual", Vec::new()),
        Kind::Equal => ("CompareEqual", Vec::new()),
        Kind::GreaterOrEqual => ("CompareBiggerOrEqual", Vec::new()),
        Kind::Greater => ("CompareBigger", Vec::new()),
        Kind::NotEqual => ("CompareNotEqual", Vec::new()),
        Kind::And => ("LogicAnd", Vec::new()),
        Kind::Or => ("LogicOr", Vec::new()),
        Kind::Not => ("LogicNot", Vec::new()),
        Kind::Switch => ("Switch", Vec::new()),
        Kind::Memory => ("SampleHold", Vec::new()),
        Kind::Storage => ("Memory", Vec::new()),
        Kind::Trigger => ("Trigger", Vec::new()),
        Kind::OnDelay { seconds } => ("DelayOn", vec![("delay", Number(f64::from(*seconds)))]),
        Kind::OffDelay { seconds } => ("DelayOff", vec![("delay", Number(f64::from(*seconds)))]),
        Kind::Rate { .. } | Kind::Hysteresis { .. } => return None,
    };
    Some(found)
}

fn label(block: &Block) -> String {
    if block.name.trim().is_empty() {
        block.kind.title().to_string()
    } else {
        block.name.trim().to_string()
    }
}

const SHORTEST_EXPORTED_FALLBACK: u32 = 3;

fn refusal(block: &Block) -> Option<String> {
    let label = label(block);
    let problem = match &block.kind {
        Kind::LowPass { seconds, .. } if *seconds <= 2 => {
            // i18n: {0} is the name of a block or the title of its kind, such as "Low pass"
            trf(
                "{0} works out its result differently in the Windows software over 2 s or less.",
                &[&label],
            )
        }
        Kind::Trend { seconds: 2 } => {
            // i18n: {0} is the name of a block or the title of its kind, such as "Trend"
            trf(
                "{0} works out its result differently in the Windows software over exactly 2 s.",
                &[&label],
            )
        }
        Kind::Source {
            missing: Missing::NoValue,
            ..
        } => {
            // i18n: {0} is the name of a block or the title of its kind, such as "Data source"
            trf(
                "{0} gives no value when its reading is missing; the Windows software has only \
                 a fallback value.",
                &[&label],
            )
        }
        Kind::Source {
            fallback_seconds, ..
        } if *fallback_seconds < SHORTEST_EXPORTED_FALLBACK => {
            // i18n: {0} is the name of a block or the title of its kind, such as "Data source"; {1} is a whole number of seconds, such as "3"
            trf(
                "{0} has a fallback time under {1} s. Coldplate exports a data source only with \
                 {1} s or more, so that its fallback value is not given while readings still \
                 come in.",
                &[&label, &SHORTEST_EXPORTED_FALLBACK.to_string()],
            )
        }
        kind if element_of(kind).is_none() => {
            // i18n: {0} is the name of a block or the title of its kind, such as "Hysteresis"
            trf("The Windows software has no block like {0}.", &[&label])
        }
        _ => return None,
    };
    Some(problem)
}

fn place_of(value: &str) -> (String, String, String, bool) {
    let service = |path: String| ("service_data".to_string(), "1".to_string(), path);
    let (device, serial, path) = if let Some(id) = value.strip_prefix("host/time/")
        && let Some((written, _)) = CLOCK.iter().find(|(_, known)| *known == id)
    {
        let (device, serial, path) = service(format!("{CLOCK_FOLDER}{written}"));
        return (device, serial, path, true);
    } else if let Some(id) = value.strip_prefix("host/input/") {
        service(format!("data\\sensor\\inputs/{}", id_key(id)))
    } else if let Some(id) = value.strip_prefix("host/virtual/") {
        service(format!("data\\sensor\\virtualsensors/{}", id_key(id)))
    } else {
        let connection = super::page_file::connection(value);
        let mut parts = connection.splitn(3, ':');
        let mut next = || parts.next().unwrap_or("").to_string();
        (next(), next(), next())
    };
    (device, serial, path, false)
}

fn guid(random: &mut dyn FnMut() -> [u8; 16]) -> String {
    let mut bytes = random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn number(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

struct Node {
    id: String,
    name: String,
    element: &'static str,
    settings: Vec<(&'static str, Setting)>,
    x: f32,
    y: f32,
    pins: Vec<(String, &'static str, bool)>,
}

fn write_node(w: &mut super::page_file::Writer, node: &Node) {
    w.open("VirtualSoftwareSensorNodeSettings");
    w.value("Id", &node.id);
    w.value("Name", &plain(&node.name));
    if node.settings.is_empty() {
        w.value("Parameters", "");
    } else {
        w.open("Parameters");
        for (name, setting) in &node.settings {
            w.open("VirtualNodeParameter");
            w.value("Name", name);
            match setting {
                Setting::Number(value) => {
                    w.value("Value", &number(*value));
                    w.value("Text", "");
                }
                Setting::Words(words) => {
                    w.value("Value", "0");
                    w.value("Text", &plain(words));
                }
            }
            w.close("VirtualNodeParameter");
        }
        w.close("Parameters");
    }
    w.value("ElementType", node.element);
    w.open("UiSettings");
    w.value("X", &format!("{}", node.x.round() as i64));
    w.value("Y", &format!("{}", node.y.round() as i64));
    w.close("UiSettings");
    if node.pins.is_empty() {
        w.value("IoNodes", "");
    } else {
        w.open("IoNodes");
        for (id, name, output) in &node.pins {
            w.open("VirtualNode");
            w.value("Id", id);
            w.value("Name", name);
            w.value("Dir", if *output { "Output" } else { "Input" });
            w.close("VirtualNode");
        }
        w.close("IoNodes");
    }
    w.close("VirtualSoftwareSensorNodeSettings");
}

pub fn export(
    sensor: &VirtualSensor,
    title: &dyn Fn(&str) -> Option<String>,
    random: &mut dyn FnMut() -> [u8; 16],
) -> Result<ExportedSensor, String> {
    use Setting::{Number, Words};
    if let Some(problem) = sensor.graph.problem() {
        return Err(problem);
    }
    let mut sources_to_choose = 0;
    let mut nodes: Vec<Node> = Vec::new();
    let mut outputs: HashMap<u32, String> = HashMap::new();
    let mut wires: Vec<(u32, String)> = Vec::new();
    let mut constants: Vec<(f64, f32, f32, Vec<String>)> = Vec::new();
    for block in &sensor.graph.blocks {
        if let Some(problem) = refusal(block) {
            return Err(problem);
        }
        let Some((element, mut settings)) = element_of(&block.kind) else {
            continue;
        };
        let mut name = block.name.clone();
        let mut pins = Vec::new();
        match &block.kind {
            Kind::Out => {
                name.clone_from(&sensor.name);
                // The file knows no MiB and no GiB.
                let unit = match sensor.unit {
                    Unit::Megabyte => Unit::MegabyteDecimal,
                    Unit::Gigabyte => Unit::GigabyteDecimal,
                    unit => unit,
                };
                let code = UNITS
                    .iter()
                    .find(|(_, known)| *known == unit)
                    .map_or(1, |(code, _)| *code);
                settings = vec![
                    ("unit", Number(f64::from(code))),
                    ("storage", Number(f64::from(u8::from(sensor.keep)))),
                ];
                pins.push((guid(random), "Out", true));
            }
            Kind::Source { value, .. } => {
                let (device, serial, path, known) = if value.is_empty() {
                    Default::default()
                } else {
                    place_of(value)
                };
                sources_to_choose += usize::from(!value.is_empty() && !known);
                let shown = if value.is_empty() {
                    String::new()
                } else {
                    title(value).unwrap_or_else(|| value.clone())
                };
                let mut named = vec![
                    ("device", Words(device)),
                    ("serial", Words(serial)),
                    ("path", Words(path)),
                    ("name", Words(shown)),
                ];
                named.append(&mut settings);
                settings = named;
            }
            _ => {}
        }
        if block.kind.has_output() {
            let id = guid(random);
            outputs.insert(block.id, id.clone());
            pins.push((id, "X", true));
        }
        let ports = block.kind.ports();
        let mut inputs: Vec<(usize, &'static str)> = ports
            .iter()
            .enumerate()
            .map(|(port, found)| {
                let written = if block.kind == Kind::Out {
                    "In"
                } else {
                    PINS.iter()
                        .find(|(_, label)| *label == found.label)
                        .map_or(found.label, |(written, _)| written)
                };
                (port, written)
            })
            .collect();
        if block.kind == Kind::Counter {
            inputs.sort_by_key(|(_, written)| *written != "Count");
        }
        for (port, written) in inputs {
            let id = guid(random);
            match block.input(port) {
                Input::From { from } => wires.push((from, id.clone())),
                Input::Fixed(value) if value != ports[port].preset => {
                    match constants
                        .iter_mut()
                        .find(|(known, ..)| known.to_bits() == value.to_bits())
                    {
                        Some((.., pins)) => pins.push(id.clone()),
                        None => constants.push((
                            value,
                            block.x - 200.0,
                            block.y + 30.0 * port as f32,
                            vec![id.clone()],
                        )),
                    }
                }
                Input::Fixed(_) => {}
            }
            pins.push((id, written, false));
        }
        nodes.push(Node {
            id: guid(random),
            name: if block.kind == Kind::Out {
                name.chars().take(60).collect()
            } else {
                name
            },
            element,
            settings,
            x: block.x,
            y: block.y,
            pins,
        });
    }
    let mut connections: Vec<(String, String)> = Vec::new();
    for (from, to) in wires {
        if let Some(source) = outputs.get(&from) {
            connections.push((source.clone(), to));
        }
    }
    if nodes.len() + constants.len() > MOST_BLOCKS {
        return Err(trn(
            "With a constant block for each number set at an input, the file would hold more \
             than {n} block.",
            "With a constant block for each number set at an input, the file would hold more \
             than {n} blocks.",
            MOST_BLOCKS,
            &[],
        ));
    }
    for (value, x, y, pins) in constants {
        let out = guid(random);
        nodes.push(Node {
            id: guid(random),
            name: String::new(),
            element: "Constant",
            settings: vec![("value", Number(value))],
            x,
            y,
            pins: vec![(out.clone(), "X", true)],
        });
        for to in pins {
            connections.push((out.clone(), to));
        }
    }
    let mut w = super::page_file::Writer {
        out: String::new(),
        depth: 0,
    };
    w.line("<?xml version=\"1.0\" encoding=\"utf-8\"?>");
    w.line(
        "<VirtualSoftwareSensorItem xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">",
    );
    w.depth += 1;
    w.open("Item");
    w.value("Id", &guid(random));
    w.open("Items");
    for node in &nodes {
        write_node(&mut w, node);
    }
    w.close("Items");
    if connections.is_empty() {
        w.value("Connections", "");
    } else {
        w.open("Connections");
        for (source, dest) in &connections {
            w.open("VirtualConnection");
            w.value("SourceId", source);
            w.value("DestId", dest);
            w.close("VirtualConnection");
        }
        w.close("Connections");
    }
    w.flag("IsEnabled", sensor.active);
    w.close("Item");
    w.depth -= 1;
    w.line("</VirtualSoftwareSensorItem>");
    Ok(ExportedSensor {
        text: format!("\u{feff}{}", w.out),
        sources_to_choose,
    })
}
