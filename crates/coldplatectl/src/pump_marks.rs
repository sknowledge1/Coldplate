use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, BufRead};

use coldplate_i18n::{tr, trf};
use coldplate_ipc::{Event, Request, hex, is_pump};
use coldplate_proto::octo::{Fan, NameSlot, Names, Settings};

use crate::pumps::{Pumps, chain, engine_files, named};
use crate::through::{Service, connect};
use crate::{CommandResult, print};

#[derive(Clone, Copy, Debug, PartialEq, clap::ValueEnum)]
pub(crate) enum Choice {
    Pump,
    NotPump,
    Automatic,
}

impl Choice {
    fn mark(self) -> Option<bool> {
        match self {
            Self::Pump => Some(true),
            Self::NotPump => Some(false),
            Self::Automatic => None,
        }
    }
}

pub(crate) fn fan_arg(text: &str) -> Result<Fan, String> {
    let number = text.strip_prefix("fan").unwrap_or(text);
    Some(number)
        .filter(|number| number.len() == 1 && number.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|number| number.parse().ok())
        .and_then(Fan::from_number)
        .ok_or_else(|| {
            // i18n: error printed by coldplatectl pump-mark; {0} is what was typed for the fan
            trf("{0} is not a fan of the OCTO. Use fan1 to fan8.", &[&text])
        })
}

pub(crate) fn loses_protection(before: Option<bool>, after: Option<bool>, name: &str) -> bool {
    is_pump(before, name) && !is_pump(after, name)
}

pub(crate) enum Guard {
    Files(Pumps),
    Unreadable(String),
}

fn guard_from_files() -> Guard {
    match engine_files(false).and_then(|files| Pumps::read(false, &files)) {
        Ok(pumps) => Guard::Files(pumps.unwrap_or_default()),
        Err(error) => Guard::Unreadable(error.to_string()),
    }
}

pub(crate) struct View {
    serial: String,
    protocol: u32,
    settings: Settings,
    names: Names,
    marks: Vec<Option<bool>>,
    guard: Guard,
}

impl View {
    fn mark(&self, fan: Fan) -> Option<bool> {
        self.marks.get(fan.index()).copied().flatten()
    }

    fn name(&self, fan: Fan) -> String {
        self.names.get(NameSlot::Fan(fan))
    }

    fn shown(&self, fan: Fan) -> String {
        named(fan, &self.names)
    }

    fn pumps(&self, changed: Option<(Fan, Option<bool>)>) -> Vec<Fan> {
        Fan::all()
            .filter(|&fan| {
                let mark = match changed {
                    Some((which, mark)) if which == fan => mark,
                    _ => self.mark(fan),
                };
                is_pump(mark, &self.name(fan))
            })
            .collect()
    }

    fn leaders(&self, pumps: &[Fan]) -> Vec<(Fan, Fan)> {
        let mut led = Vec::new();
        for &pump in pumps {
            for fan in chain(&self.settings, pump).into_iter().skip(1) {
                if !pumps.contains(&fan) && !led.iter().any(|(each, _)| *each == fan) {
                    led.push((fan, pump));
                }
            }
        }
        led
    }

    fn leader_of(&self, pumps: &[Fan], fan: Fan) -> Option<Fan> {
        pumps
            .iter()
            .copied()
            .find(|&pump| pump != fan && chain(&self.settings, pump).contains(&fan))
    }

    fn protected(&self, fan: Fan) -> bool {
        let pumps = self.pumps(None);
        pumps.contains(&fan) || self.leader_of(&pumps, fan).is_some()
    }

    fn line(&self, fan: Fan) -> String {
        let shown = self.shown(fan);
        let mut line = match (self.mark(fan), is_pump(None, &self.name(fan))) {
            // i18n: a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            (Some(true), _) => trf("{0}: a pump, marked as one.", &[&shown]),
            // i18n: a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            (Some(false), true) => trf(
                "{0}: not a pump, marked as not one although its name says pump.",
                &[&shown],
            ),
            // i18n: a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            (Some(false), false) => trf("{0}: not a pump, marked as not one.", &[&shown]),
            // i18n: a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            (None, true) => trf("{0}: a pump by its name, without a mark.", &[&shown]),
            // i18n: a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            (None, false) => trf("{0}: not a pump, without a mark.", &[&shown]),
        };
        let pumps = self.pumps(None);
        if !pumps.contains(&fan)
            && let Some(pump) = self.leader_of(&pumps, fan)
        {
            // i18n: added to a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            let also = trf(
                "The pump {0} uses its settings, so set, restore --apply and override leave it alone too.",
                &[&self.shown(pump)],
            );
            line = format!("{line} {also}");
        }
        if let Guard::Files(guard) = &self.guard {
            let guarded = guard.protects(&self.serial, &self.settings, &self.names, fan);
            let note = match (self.protected(fan), guarded) {
                // i18n: added to a line of coldplatectl pump-mark
                (false, true) => Some(tr(
                    "Still, set, restore --apply and override leave it alone without --force: another of Coldplate's settings files takes it, or a pump that uses its settings, for a pump.",
                )),
                // i18n: added to a line of coldplatectl pump-mark
                (true, false) => Some(tr(
                    "Still, set, restore --apply and override change it without --force: the Coldplate settings files they read do not protect it.",
                )),
                _ => None,
            };
            if let Some(note) = note {
                line = format!("{line} {note}");
            }
        }
        line
    }

    fn listing(&self, fan: Option<Fan>) -> String {
        let mut text = String::new();
        for each in Fan::all().filter(|each| fan.is_none_or(|fan| fan == *each)) {
            let _ = writeln!(text, "{}", self.line(each));
        }
        if let Guard::Unreadable(error) = &self.guard {
            // i18n: printed by coldplatectl pump-mark; {0} says what went wrong
            let line = trf(
                "set, restore --apply and override cannot read Coldplate's settings files now, so without --force they change no fan: {0}",
                &[error],
            );
            let _ = writeln!(text, "{line}");
        }
        text
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pub(crate) mark: Option<bool>,
    pub(crate) confirm: bool,
    pub(crate) lost: Vec<String>,
}

pub(crate) fn plan(view: &View, fan: Fan, choice: Choice) -> Option<Plan> {
    let (before, after) = (view.mark(fan), choice.mark());
    if before == after {
        return None;
    }
    let confirm = loses_protection(before, after, &view.name(fan));
    let after_pumps = view.pumps(Some((fan, after)));
    let mut lost = Vec::new();
    if confirm {
        lost.push(match view.leader_of(&after_pumps, fan) {
            // i18n: printed by coldplatectl pump-mark before protection is taken away; {0} and {1} are fans such as fan7 ("Pump")
            Some(pump) => trf(
                "{0} would no longer be taken for a pump, so the service would stop protecting it as one. The pump {1} still uses its settings, so set, restore --apply and override leave it alone while they take {1} for a pump.",
                &[&view.shown(fan), &view.shown(pump)],
            ),
            // i18n: printed by coldplatectl pump-mark before protection is taken away; {0} is a fan such as fan7 ("Pump")
            None => trf(
                "{0} would no longer be taken for a pump, so the service would stop protecting it as one, and set, restore --apply and override would change it without --force, unless another of Coldplate's settings files still takes it for a pump.",
                &[&view.shown(fan)],
            ),
        });
    }
    let kept: BTreeSet<Fan> = view
        .leaders(&after_pumps)
        .into_iter()
        .map(|(led, _)| led)
        .chain(after_pumps.iter().copied())
        .collect();
    for (led, pump) in view.leaders(&view.pumps(None)) {
        if !kept.contains(&led) {
            // i18n: printed by coldplatectl pump-mark before protection is taken away; {0} and {1} are fans such as fan7 ("Pump")
            lost.push(trf(
                "{0} gives its settings to the pump {1}. set, restore --apply and override would no longer leave it alone, unless another of Coldplate's settings files still protects it.",
                &[&view.shown(led), &view.shown(pump)],
            ));
        }
    }
    Some(Plan {
        mark: after,
        confirm,
        lost,
    })
}

fn read_view<R: BufRead, W: io::Write>(
    service: &mut Service<R, W>,
    guard: Guard,
) -> Result<View, Box<dyn Error>> {
    let (mut protocol, mut serial) = (0, None);
    let (mut settings, mut names) = (None, None);
    let marks = service.held(|event| match event {
        Event::Hello {
            protocol: number, ..
        } => {
            protocol = number;
            None
        }
        Event::Device {
            device: Some(info), ..
        } => {
            serial = Some(info.serial);
            (settings, names) = (None, None);
            None
        }
        Event::Settings { report } if serial.is_some() => {
            settings = hex::decode(&report);
            None
        }
        Event::Names { report } if settings.is_some() => {
            names = hex::decode(&report);
            None
        }
        Event::PumpMarks { marks } if names.is_some() => Some(marks),
        _ => None,
    })?;
    Ok(View {
        serial: serial.unwrap_or_default(),
        protocol,
        settings: Settings::from_report(&settings.unwrap_or_default())?,
        names: Names::from_report(&names.unwrap_or_default())?,
        marks,
        guard,
    })
}

pub(crate) fn run(fan: Option<Fan>, choice: Option<Choice>, confirm: bool) -> CommandResult {
    let Some((mut service, _)) = connect()? else {
        // i18n: error printed by coldplatectl pump-mark when the service is not running
        return Err(tr(
            "the Coldplate service is not running, so which fans it takes for pumps cannot be shown or changed. Without it, set, restore --apply and override read the marks in Coldplate's files: a fan marked as a pump, or one without a mark whose name contains “pump”, is left alone. Start the service with the window to see or change a mark.",
        )
        .into());
    };
    run_with(&mut service, fan, choice, confirm, &mut guard_from_files)
}

fn run_with<R: BufRead, W: io::Write>(
    service: &mut Service<R, W>,
    fan: Option<Fan>,
    choice: Option<Choice>,
    confirm: bool,
    guard: &mut dyn FnMut() -> Guard,
) -> CommandResult {
    let view = read_view(service, guard())?;
    let (Some(fan), Some(choice)) = (fan, choice) else {
        // i18n: printed by coldplatectl pump-mark above the list; {0} is the OCTO's serial number
        let head = trf("Pump marks of the OCTO {0}:", &[&view.serial]);
        return print(&format!("{head}\n{}", view.listing(fan)));
    };
    if view.protocol < coldplate_ipc::OCTO_CONNECTION_SINCE {
        // i18n: error printed by coldplatectl pump-mark with an older service
        return Err(tr(
            "Update and restart the Coldplate service to change pump marks with coldplatectl.",
        )
        .into());
    }
    let Some(plan) = plan(&view, fan, choice) else {
        // i18n: printed by coldplatectl pump-mark when the fan already has the mark asked for
        let same = tr("Nothing to change.");
        return print(&format!("{}{same}\n", view.listing(Some(fan))));
    };
    if !plan.lost.is_empty() {
        print(&format!("{}\n", plan.lost.join("\n")))?;
    }
    if plan.confirm && !confirm {
        // i18n: error printed by coldplatectl pump-mark after the list of protection that would be lost
        return Err(tr("nothing was changed. Add --confirm to take this protection away.").into());
    }
    service.ask(&Request::MarkPump {
        fan: fan.number() as u8,
        pump: plan.mark,
    })?;
    let view = match read_view(service, guard()) {
        Ok(view) => view,
        Err(error) => {
            // i18n: printed by coldplatectl pump-mark; {0} says what went wrong
            let line = trf(
                "The service stored the mark, but reading it back failed: {0}",
                &[&error],
            );
            return print(&format!("{line}\n"));
        }
    };
    let mut text = view.listing(Some(fan));
    if plan.mark.is_none() && view.mark(fan) == Some(true) {
        // i18n: printed by coldplatectl pump-mark after automatic, when the service marked the fan again
        let again = tr(
            "The service marked it as a pump again because its name contains “pump”. Use not-pump to take that protection away.",
        );
        text.push_str(&format!("{again}\n"));
    }
    print(&text)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use coldplate_ipc::{DeviceInfo, read_message, write_message};
    use coldplate_proto::octo::FanMode;

    use super::*;
    use crate::pumps::tests::{blank_names, blank_settings, pumps_from};

    fn fan(number: usize) -> Fan {
        Fan::from_number(number).unwrap()
    }

    fn view(marks: &[(usize, bool)], named: &[(usize, &str)]) -> View {
        let mut names = blank_names();
        for &(number, name) in named {
            names.set(NameSlot::Fan(fan(number)), name).unwrap();
        }
        let mut all = vec![None; Fan::COUNT];
        for &(number, mark) in marks {
            all[number - 1] = Some(mark);
        }
        View {
            serial: "12345-00042".into(),
            protocol: coldplate_ipc::PROTOCOL,
            settings: blank_settings(),
            names,
            marks: all,
            guard: Guard::Files(Pumps::default()),
        }
    }

    fn follows(view: &mut View, fan_number: usize, leader: usize) {
        view.settings
            .set_mode(fan(fan_number), FanMode::Follows(fan(leader)))
            .unwrap();
    }

    #[test]
    fn taking_a_pump_mark_away_needs_confirming_exactly_when_protection_is_lost() {
        use Choice::{Automatic, NotPump, Pump};
        let cases = [
            (Some(true), "Rear fan", NotPump, Some(true)),
            (Some(true), "Rear fan", Automatic, Some(true)),
            (Some(true), "Rear fan", Pump, None),
            (Some(true), "Loop pump", NotPump, Some(true)),
            (Some(true), "Loop pump", Automatic, Some(false)),
            (Some(true), "Loop pump", Pump, None),
            (None, "Loop pump", NotPump, Some(true)),
            (None, "Loop pump", Pump, Some(false)),
            (None, "Loop pump", Automatic, None),
            (None, "Rear fan", Pump, Some(false)),
            (None, "Rear fan", NotPump, Some(false)),
            (None, "Rear fan", Automatic, None),
            (Some(false), "Rear fan", Pump, Some(false)),
            (Some(false), "Rear fan", Automatic, Some(false)),
            (Some(false), "Rear fan", NotPump, None),
            (Some(false), "Loop pump", Pump, Some(false)),
            (Some(false), "Loop pump", Automatic, Some(false)),
            (Some(false), "Loop pump", NotPump, None),
        ];
        for (before, name, choice, confirm) in cases {
            let marks: Vec<(usize, bool)> = before.map(|mark| (2, mark)).into_iter().collect();
            let planned = plan(&view(&marks, &[(2, name)]), fan(2), choice);
            assert_eq!(
                planned.as_ref().map(|plan| plan.confirm),
                confirm,
                "{before:?} {name} {choice:?}"
            );
            if let Some(plan) = planned {
                assert_eq!(plan.mark, choice.mark());
                assert_eq!(!plan.lost.is_empty(), plan.confirm, "{before:?} {name}");
            }
        }
    }

    #[test]
    fn every_fan_a_pump_follows_is_named_when_the_pump_loses_its_mark() {
        let mut marked = view(&[(7, true)], &[(7, "Coolant")]);
        follows(&mut marked, 7, 3);
        follows(&mut marked, 3, 5);
        assert!(marked.line(fan(5)).contains("The pump fan7"));
        let planned = plan(&marked, fan(7), Choice::NotPump).unwrap();
        assert!(planned.confirm);
        assert_eq!(planned.lost.len(), 3, "{:?}", planned.lost);
        assert!(planned.lost[1].starts_with("fan3 gives its settings to the pump fan7"));
        assert!(planned.lost[2].starts_with("fan5 gives its settings to the pump fan7"));

        marked.marks[1] = Some(true);
        follows(&mut marked, 2, 5);
        let planned = plan(&marked, fan(7), Choice::NotPump).unwrap();
        assert!(planned.confirm);
        assert_eq!(planned.lost.len(), 2, "fan5 stays the leader of fan2");
    }

    #[test]
    fn a_pump_that_another_pump_follows_is_still_left_alone_when_it_loses_its_mark() {
        let mut marked = view(&[(3, true), (7, true)], &[]);
        follows(&mut marked, 7, 3);
        let planned = plan(&marked, fan(3), Choice::NotPump).unwrap();
        assert!(planned.confirm, "the service's pump protection goes");
        assert_eq!(planned.lost.len(), 1);
        assert!(
            planned.lost[0].contains("The pump fan7 still uses its settings"),
            "{}",
            planned.lost[0]
        );
    }

    #[test]
    fn the_listing_says_where_the_files_set_reads_protect_otherwise() {
        let mut looked = view(&[(7, false)], &[(7, "Loop pump")]);
        looked.guard = Guard::Files(pumps_from(&[
            "",
            "[pump_outputs.\"12345-00042\"]\nfan7 = false\n",
        ]));
        assert!(
            looked
                .line(fan(7))
                .contains("Still, set, restore --apply and override leave it alone")
        );
        looked.marks[6] = Some(true);
        looked.guard = Guard::Files(pumps_from(&[
            "[pump_outputs.\"12345-00042\"]\nfan7 = false\n",
        ]));
        assert!(
            looked
                .line(fan(7))
                .contains("Still, set, restore --apply and override change it")
        );
        looked.guard = Guard::Files(pumps_from(&[
            "[pump_outputs.\"12345-00042\"]\nfan7 = true\n",
        ]));
        assert!(!looked.line(fan(7)).contains("Still"));
    }

    fn recorded(marks: &[Option<bool>]) -> Vec<Event> {
        let mut settings = blank_settings();
        settings.set_mode(fan(7), FanMode::Follows(fan(3))).unwrap();
        let mut names = blank_names();
        names.set(NameSlot::Fan(fan(7)), "Coolant").unwrap();
        vec![
            Event::Hello {
                version: "0.6.1".into(),
                protocol: coldplate_ipc::PROTOCOL,
                newer_settings: None,
            },
            Event::Device {
                device: Some(DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                }),
                connection: 1,
            },
            Event::Settings {
                report: hex::encode(settings.as_report()),
            },
            Event::Names {
                report: hex::encode(names.as_report()),
            },
            Event::PumpMarks {
                marks: marks.to_vec(),
            },
        ]
    }

    fn sent(confirm: bool) -> (CommandResult, Vec<Request>) {
        let mut marked = vec![None; Fan::COUNT];
        marked[6] = Some(true);
        let mut freed = marked.clone();
        freed[6] = Some(false);
        let mut events = recorded(&marked);
        events.push(Event::PumpMarks {
            marks: freed.clone(),
        });
        events.push(Event::Done);
        events.extend(recorded(&freed));
        let mut reply = Vec::new();
        for event in &events {
            write_message(&mut reply, event).unwrap();
        }
        let mut service = Service {
            reader: Cursor::new(reply),
            writer: Vec::new(),
        };
        let result = run_with(
            &mut service,
            Some(fan(7)),
            Some(Choice::NotPump),
            confirm,
            &mut || Guard::Files(Pumps::default()),
        );
        let mut written = Cursor::new(service.writer);
        let mut requests = Vec::new();
        while let Some(request) = read_message::<Request>(&mut written, 1 << 20).unwrap() {
            requests.push(request);
        }
        (result, requests)
    }

    #[test]
    fn a_pump_mark_is_taken_away_only_with_confirm() {
        let (result, requests) = sent(false);
        assert!(result.is_err());
        assert_eq!(requests, [Request::Subscribe]);

        let (result, requests) = sent(true);
        result.unwrap();
        assert_eq!(
            requests,
            [
                Request::Subscribe,
                Request::MarkPump {
                    fan: 7,
                    pump: Some(false)
                },
                Request::Subscribe
            ]
        );
    }
}
