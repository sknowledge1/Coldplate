use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::Write as _;

use coldplate_i18n::{tr, trf};
use coldplate_ipc::{Event, Request, hex, is_pump};
use coldplate_proto::octo::{Fan, NameSlot, Names, Settings};

use crate::pumps::{chain, named};
use crate::through::{Socket, connect};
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
    text.strip_prefix("fan")
        .unwrap_or(text)
        .parse()
        .ok()
        .and_then(Fan::from_number)
        .ok_or_else(|| {
            // i18n: error printed by coldplatectl pump-mark; {0} is what was typed for the fan
            trf("{0} is not a fan of the OCTO. Use fan1 to fan8.", &[&text])
        })
}

pub(crate) fn loses_protection(before: Option<bool>, after: Option<bool>, name: &str) -> bool {
    is_pump(before, name) && !is_pump(after, name)
}

pub(crate) struct View {
    serial: String,
    protocol: u32,
    settings: Settings,
    names: Names,
    marks: Vec<Option<bool>>,
}

impl View {
    fn mark(&self, fan: Fan) -> Option<bool> {
        self.marks.get(fan.index()).copied().flatten()
    }

    fn name(&self, fan: Fan) -> String {
        self.names.get(NameSlot::Fan(fan))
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

    fn line(&self, fan: Fan) -> String {
        let shown = named(fan, &self.names);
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
        if let Some((_, pump)) = self
            .leaders(&pumps)
            .into_iter()
            .find(|(led, _)| *led == fan)
        {
            // i18n: added to a line of coldplatectl pump-mark; {0} is a fan such as fan7 ("Pump")
            let also = trf(
                "The pump {0} uses its settings, so set, restore --apply and override leave it alone too.",
                &[&named(pump, &self.names)],
            );
            line = format!("{line} {also}");
        }
        line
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
    let mut lost = Vec::new();
    if confirm {
        // i18n: printed by coldplatectl pump-mark before protection is taken away; {0} is a fan such as fan7 ("Pump")
        lost.push(trf(
            "{0} would no longer be taken for a pump: set, restore --apply and override would change it without --force, and the service would stop protecting it as a pump.",
            &[&named(fan, &view.names)],
        ));
    }
    let after_pumps = view.pumps(Some((fan, after)));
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
                "{0} gives its settings to the pump {1}, and set, restore --apply and override would no longer leave it alone.",
                &[&named(led, &view.names), &named(pump, &view.names)],
            ));
        }
    }
    Some(Plan {
        mark: after,
        confirm,
        lost,
    })
}

fn read_view(service: &mut Socket) -> Result<View, Box<dyn Error>> {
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
    })
}

fn listing(view: &View, fan: Option<Fan>) -> String {
    let mut text = String::new();
    for each in Fan::all().filter(|each| fan.is_none_or(|fan| fan == *each)) {
        let _ = writeln!(text, "{}", view.line(each));
    }
    text
}

pub(crate) fn run(fan: Option<Fan>, choice: Option<Choice>, confirm: bool) -> CommandResult {
    let Some((mut service, _)) = connect()? else {
        // i18n: error printed by coldplatectl pump-mark when the service is not running
        return Err(tr(
            "the Coldplate service is not running, so which fans it takes for pumps cannot be shown or changed. Without it, set, restore --apply and override read the marks in Coldplate's files: a fan marked as a pump, or one without a mark whose name contains “pump”, is left alone. Start the service with the window to see or change a mark.",
        )
        .into());
    };
    let view = read_view(&mut service)?;
    let (Some(fan), Some(choice)) = (fan, choice) else {
        // i18n: printed by coldplatectl pump-mark above the list; {0} is the OCTO's serial number
        let head = trf("Pump marks of the OCTO {0}:", &[&view.serial]);
        return print(&format!("{head}\n{}", listing(&view, fan)));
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
        return print(&format!("{}\n{same}\n", view.line(fan)));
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
    let view = read_view(&mut service)?;
    print(&listing(&view, Some(fan)))
}

#[cfg(test)]
mod tests {
    use coldplate_proto::octo::FanMode;

    use super::*;
    use crate::pumps::tests::{blank_names, blank_settings};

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
        }
    }

    #[test]
    fn taking_a_pump_mark_away_needs_confirming_exactly_when_protection_is_lost() {
        use Choice::{Automatic, NotPump, Pump};
        let cases = [
            (Some(true), "Rear fan", NotPump, Some(true)),
            (Some(true), "Rear fan", Automatic, Some(true)),
            (Some(true), "Loop pump", NotPump, Some(true)),
            (Some(true), "Loop pump", Automatic, Some(false)),
            (None, "Loop pump", NotPump, Some(true)),
            (None, "Loop pump", Pump, Some(false)),
            (None, "Rear fan", Pump, Some(false)),
            (None, "Rear fan", NotPump, Some(false)),
            (Some(false), "Rear fan", Pump, Some(false)),
            (Some(false), "Rear fan", Automatic, Some(false)),
            (Some(false), "Loop pump", Pump, Some(false)),
            (Some(false), "Loop pump", Automatic, Some(false)),
            (Some(true), "Rear fan", Pump, None),
            (None, "Loop pump", Automatic, None),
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
    fn the_fan_a_pump_follows_is_named_when_the_pump_loses_its_mark() {
        let mut marked = view(&[(7, true)], &[(7, "Coolant")]);
        marked
            .settings
            .set_mode(fan(7), FanMode::Follows(fan(3)))
            .unwrap();
        let planned = plan(&marked, fan(7), Choice::NotPump).unwrap();
        assert!(planned.confirm);
        assert_eq!(planned.lost.len(), 2, "{:?}", planned.lost);
        assert!(planned.lost[1].starts_with("fan3 gives its settings to the pump fan7"));

        marked.marks[4] = Some(true);
        marked
            .settings
            .set_mode(fan(5), FanMode::Follows(fan(3)))
            .unwrap();
        let planned = plan(&marked, fan(7), Choice::NotPump).unwrap();
        assert!(planned.confirm);
        assert_eq!(planned.lost.len(), 1, "fan3 stays the leader of fan5");
    }
}
