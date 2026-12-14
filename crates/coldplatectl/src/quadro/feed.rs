use std::fmt::Write as _;
use std::time::Instant;

use coldplate_ipc::{Event, Request, write_message};
use coldplate_proto::quadro::NameSlot;

use super::UNTESTED;
use crate::{CommandResult, print};

pub(super) fn feed(
    serial: Option<&str>,
    assignment: Option<&str>,
    scale: f64,
    offset: f64,
    apply: bool,
) -> CommandResult {
    use coldplate_ipc::quadro::{Feed, Feeds};

    let mut service = crate::service()?.ok_or("start the Coldplate service first")?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    let mut saved = Vec::new();
    let mut sources = Vec::new();
    let devices = loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < coldplate_ipc::QUADRO_FEEDS_SINCE => {
                return Err("update the Coldplate service to use QUADRO software sensors".into());
            }
            Event::SoftwareSensors { quadros, .. } => saved = quadros,
            Event::HostSensors { sensors } => sources = sensors,
            Event::Devices { devices } => break devices,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    };
    let mut text = String::new();
    for set in saved
        .iter()
        .filter(|s| serial.is_none_or(|id| s.target.serial == id))
    {
        let seen = devices.iter().find(|d| {
            d.product == coldplate_proto::quadro::USB_PRODUCT_ID && d.serial == set.target.serial
        });
        let state = match seen {
            Some(device) if device.quadro_target.as_ref() == Some(&set.target) => {
                device.feed_problem.as_str()
            }
            _ => "paused",
        };
        writeln!(
            text,
            "QUADRO {}  firmware {}  profile {}  {state}",
            set.target.serial,
            set.target.firmware,
            set.target
                .profile
                .map_or_else(|| "—".to_owned(), |p| p.to_string())
        )?;
        for slot in &set.slots {
            writeln!(
                text,
                "soft{}=host/{}  × {:.3}  {:+.2} K",
                slot.sensor,
                slot.source,
                slot.thousandths as f64 / 1000.0,
                slot.offset_hundredths as f64 / 100.0
            )?;
        }
    }
    let Some(assignment) = assignment else {
        if text.is_empty() {
            text.push_str("No QUADRO software sensors are set.\n");
        }
        return print(&text);
    };
    let id = serial.ok_or("select the QUADRO with --serial NUMBER")?;
    let (key, value) = assignment
        .split_once('=')
        .ok_or("expected soft1=SOURCE or soft1=off")?;
    let Ok(NameSlot::SoftwareSensor(sensor)) = key.parse() else {
        return Err("choose soft1 to soft16".into());
    };
    let number = sensor.number() as u8;
    let previous = saved.into_iter().find(|set| set.target.serial == id);
    let (set, replacement) = if value == "off" {
        let set = previous
            .filter(|set| set.slots.iter().any(|s| s.sensor == number))
            .ok_or("this software sensor is already off")?;
        (set, None)
    } else {
        let mut matches = devices
            .iter()
            .filter_map(|d| d.quadro_target.as_ref())
            .filter(|t| t.serial == id && !t.demo);
        let target = matches
            .next()
            .ok_or("wait for live readings from this QUADRO")?;
        if matches.next().is_some() {
            return Err("more than one QUADRO has this serial number".into());
        }
        let set = previous.unwrap_or_else(|| Feeds {
            target: target.clone(),
            slots: Vec::new(),
        });
        if set.target != *target {
            return Err(
                "firmware or profile changed. Switch back or remove the saved sources first".into(),
            );
        }
        let source = value.strip_prefix("host/").unwrap_or(value);
        if !sources.iter().any(|s| s.id == source && Feed::offered(s)) {
            return Err("choose a local temperature in °C from coldplatectl values".into());
        }
        if !(0.001..=10.0).contains(&scale) || !(-327.66..=327.66).contains(&offset) {
            return Err("scale must be 0.001 to 10 and offset must be -327.66 to 327.66".into());
        }
        let feed = Feed {
            sensor: number,
            source: source.to_owned(),
            thousandths: (scale * 1000.0).round() as i32,
            offset_hundredths: (offset * 100.0).round() as i32,
        };
        (set, Some(feed))
    };
    writeln!(text, "{UNTESTED}QUADRO {id}  {assignment}")?;
    if let Some(slot) = &replacement {
        writeln!(
            text,
            "Multiplier {:.3}, offset {:+.2} K",
            f64::from(slot.thousandths) / 1000.0,
            f64::from(slot.offset_hundredths) / 100.0
        )?;
    }
    text.push_str("The service replaces all 16 readings and resumes after restart. Only soft1 to soft8 are confirmed for curves. A pump could stop. Check all outputs and fallback power.\n");
    if !apply {
        text.push_str("Preview only. Add --apply to save this change.\n");
        return print(&text);
    }
    print(&text)?;
    write_message(&mut service.writer, &set.change(number, replacement))?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Done => {
                return print(
                    "Saved by the service. Check the readings with coldplatectl quadro status.\n",
                );
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}
