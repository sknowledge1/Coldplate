use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AccountKind, Action, Event, Payload, Power};

use super::scheduling::Chosen;
use super::{Port, SHUTDOWN_GUARD, SHUTDOWN_STREAK, Session, in_quotes};
use crate::effects::{Errand, Mail, Message, Note, Shown};
use crate::mqtt::{Datum, json_payload};

fn plain_number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn message_of(action: &Action) -> Option<&str> {
    let message = match action {
        Action::Popup { title, text, .. } | Action::Notification { title, text, .. } => {
            if text.trim().is_empty() { title } else { text }
        }
        Action::Email { subject, text, .. } => {
            if text.trim().is_empty() {
                subject
            } else {
                text
            }
        }
        Action::Log { text } | Action::Journal { text } => text,
        Action::Mqtt { payload, .. } => payload,
        _ => return None,
    };
    Some(message.as_str()).filter(|message| !message.trim().is_empty())
}

impl Session {
    pub(super) fn note_unread(&mut self, index: usize, id: &str) {
        let Some(action) = self.config.play.actions.get(index) else {
            return;
        };
        let Action::Computer { what } = action.action else {
            return;
        };
        let name = in_quotes(&action.name);
        let value = self
            .readings_of(&[id.to_string()])
            .first()
            .map(|(info, _)| info.title.clone())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| id.to_string());
        let value = in_quotes(&value);
        let line = match what {
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::ShutDown => trf(
                "Output action {0} would shut the computer down, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::Restart => trf(
                "Output action {0} would restart the computer, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::Suspend => trf(
                "Output action {0} would suspend the computer, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::Hibernate => trf(
                "Output action {0} would hibernate the computer, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
        };
        self.outputs.note(&line);
    }

    pub(super) fn run_action(
        &mut self,
        index: usize,
        value: f64,
        time: u64,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> (Vec<Event>, Option<String>) {
        let Some(action) = self.config.play.actions.get(index).cloned() else {
            return (Vec::new(), None);
        };
        let filled = |text: &str| {
            text.replace("{value}", &plain_number(value))
                .replace("{name}", &action.name)
        };
        let category = action.category;
        if action.log {
            let name = in_quotes(&action.name);
            let number = plain_number(value);
            let line = match message_of(&action.action) {
                // i18n: a line of the event log; {0} is the name of the action, {1} the
                // i18n: number that set it off, {2} the message the action carries
                Some(message) => trf(
                    "Output action {0} runs ({1}): {2}",
                    &[&name, &number, &filled(message)],
                ),
                // i18n: a line of the event log; {0} is the name of the action, {1} the
                // i18n: number that set it off
                None => trf("Output action {0} runs ({1})", &[&name, &number]),
            };
            self.outputs.note_as(category.name(), &line);
        }
        let mut events = Vec::new();
        let mut refused = None;
        match &action.action {
            Action::None if !action.log => {
                return (events, Some(tr("Choose an action first.")));
            }
            Action::None => {}
            Action::Sound { sound } => self.doer.sound(sound),
            Action::Popup {
                title,
                text,
                seconds,
                sound,
            } => {
                self.doer.notify(&Note {
                    source: &action.name,
                    title: &filled(title),
                    text: &filled(text),
                    category,
                    marked: true,
                    shown: Shown::of(*seconds),
                });
                if !sound.is_empty() {
                    self.doer.sound(sound);
                }
            }
            Action::Notification {
                title,
                text,
                seconds,
                sound,
            } => {
                self.doer.notify(&Note {
                    source: &action.name,
                    title: &filled(title),
                    text: &filled(text),
                    category,
                    marked: false,
                    shown: Shown::of(*seconds),
                });
                if !sound.is_empty() {
                    self.doer.sound(sound);
                }
            }
            Action::Log { text } if !action.log => {
                self.outputs.note_as(category.name(), &filled(text))
            }
            Action::Log { .. } => {}
            Action::Journal { text } => self.doer.journal(&action.name, &filled(text), category),
            Action::SwitchProfile { profile } => {
                match self.switch_global(*profile, Chosen::Hand, port, now) {
                    Ok(changed) => events = changed,
                    Err(message) => {
                        // i18n: a line of the event log; the profile is a global profile, {0} says what went wrong
                        refused = Some(trf("Cannot switch profile: {0}", &[&message]));
                    }
                }
            }
            Action::SetInput {
                input,
                value,
                control,
            } => {
                let set = if control.is_empty() {
                    self.set_input(input, *value, now)
                } else {
                    self.press_control(input, control, now)
                };
                if let Err(message) = set {
                    // i18n: {0} is the name of a thing, {1} what is wrong with it
                    refused = Some(trf("{0}: {1}", &[&in_quotes(&action.name), &message]));
                }
            }
            Action::RunCommand { command } if command.trim().is_empty() => {
                return (events, Some(tr("Enter a command line first.")));
            }
            Action::RunCommand { command } => {
                self.doer.command(&filled(command), command, &action.name);
            }
            Action::StartUnit { unit } if unit.trim().is_empty() => {
                return (events, Some(tr("Enter the name of a systemd unit first.")));
            }
            Action::StartUnit { unit } => self.doer.start_unit(unit.trim()),
            Action::Computer { what } => {
                let shutdown = matches!(what, Power::ShutDown | Power::Restart);
                let guard = shutdown && self.config.service.guard_shutdown;
                if guard && self.state.blocked() {
                    return (
                        events,
                        self.state_recovery().map(|recovery| recovery.text()),
                    );
                }
                let previous = (
                    self.state.stored.shutdowns,
                    self.state.stored.shutdown_times.clone(),
                );
                if shutdown {
                    let times = &mut self.state.stored.shutdown_times;
                    times.push(time);
                    let surplus = times.len().saturating_sub(SHUTDOWN_STREAK as usize);
                    times.drain(..surplus);
                    if guard
                        && self
                            .started
                            .is_some_and(|started| time < started + SHUTDOWN_GUARD)
                    {
                        self.state.stored.shutdowns = self.state.stored.shutdowns.saturating_add(1);
                    }
                    self.state.touch(now);
                }
                if let Err(error) = self.state.save() {
                    if guard {
                        (
                            self.state.stored.shutdowns,
                            self.state.stored.shutdown_times,
                        ) = previous;
                        let line = tr(
                            "Coldplate could not save the shutdown count. The computer will stay on.",
                        );
                        self.warn_state(&line);
                        return (events, Some(line));
                    }
                    self.events
                        // i18n: {0} is what went wrong when saving the service state
                        .note(&trf("Cannot keep the state: {0}", &[&error]));
                }
                if shutdown {
                    events.push(self.service_event());
                }
                let name = in_quotes(&action.name);
                self.outputs.note(&match what {
                    Power::ShutDown => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to shut down", &[&name])
                    }
                    Power::Restart => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to restart", &[&name])
                    }
                    Power::Suspend => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to suspend", &[&name])
                    }
                    Power::Hibernate => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to hibernate", &[&name])
                    }
                });
                self.doer.power(*what, &action.name);
            }
            Action::Email {
                account,
                to,
                to_name,
                subject,
                text,
                data,
            } => match self
                .config
                .accounts
                .mail
                .iter()
                .find(|known| &known.name == account)
            {
                Some(account) => {
                    let mut text = filled(text);
                    if !data.is_empty() {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        // i18n: the line in an e-mail of an output action above the values that go with it
                        text.push_str(&tr("Sensors:"));
                        for (info, value) in self.readings_of(data) {
                            text.push_str(&format!("\n{}: {}", info.title, info.text(value)));
                        }
                    }
                    let mail = Mail {
                        to: to.clone(),
                        to_name: to_name.clone(),
                        subject: filled(subject),
                        text,
                    };
                    let errand = Errand::Action(AccountKind::Mail, action.name.clone());
                    self.doer.mail(account, &mail, errand);
                }
                None => {
                    // i18n: {0} is the name of an output action, {1} that of an account
                    refused = Some(trf(
                        "{0}: there is no e-mail account {1}",
                        &[&in_quotes(&action.name), &in_quotes(account)],
                    ));
                }
            },
            Action::Mqtt {
                account,
                topic,
                payload,
                retain,
                form,
                data,
            } => match self
                .config
                .accounts
                .mqtt
                .iter()
                .find(|known| &known.name == account)
            {
                Some(account) => {
                    let text = filled(payload);
                    let payload = match form {
                        Payload::Text => text,
                        Payload::Json => {
                            let data: Vec<Datum> = self
                                .readings_of(data)
                                .into_iter()
                                .map(|(info, value)| Datum {
                                    name: info.title,
                                    id: info.id,
                                    unit: info.unit.to_string(),
                                    value,
                                })
                                .collect();
                            json_payload(&action.name, topic, &action.name, &text, &data)
                        }
                    };
                    let message = Message {
                        topic: topic.clone(),
                        payload,
                        retain: *retain,
                    };
                    let errand = Errand::Action(AccountKind::Mqtt, action.name.clone());
                    self.doer.mqtt(account, &message, errand);
                }
                None => {
                    // i18n: {0} is the name of an output action, {1} that of an account
                    refused = Some(trf(
                        "{0}: there is no MQTT account {1}",
                        &[&in_quotes(&action.name), &in_quotes(account)],
                    ));
                }
            },
        }
        if let Some(line) = &refused {
            self.outputs.note(line);
        }
        (events, refused)
    }
}
