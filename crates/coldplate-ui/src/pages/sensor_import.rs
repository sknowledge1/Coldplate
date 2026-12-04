use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use coldplate_ipc::graph::{Block, Graph, Input, Kind, LONGEST_SPAN, Missing, Rounding};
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

const UNITS: [(u32, Unit); 34] = [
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
    (56, Unit::Megabyte),
    (57, Unit::Gigabyte),
    (64, Unit::MegabytePerSecond),
    (66, Unit::Kelvin),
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
                "{n} block, a low pass over 2 s or less or a trend over exactly 2 s, works out \
                 its result differently in the Windows software and was left out; inputs wired \
                 to it get no value",
                "{n} blocks, low passes over 2 s or less or trends over exactly 2 s, work out \
                 their result differently in the Windows software and were left out; inputs \
                 wired to them get no value",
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
            width: parameters.number("width", 180.0).clamp(60.0, 800.0) as f32,
            height: parameters.number("height", 60.0).clamp(30.0, 600.0) as f32,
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
            seconds: parameters.whole("delay", 1.0, 0.0, f64::from(LONGEST_SPAN)),
        },
        "DelayOff" => Kind::OffDelay {
            seconds: parameters.whole("delay", 1.0, 0.0, f64::from(LONGEST_SPAN)),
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
            Some((kind, false)) => kind,
            found => {
                match found {
                    Some(_) => imported.differing += 1,
                    None => imported.left_out += 1,
                }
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
