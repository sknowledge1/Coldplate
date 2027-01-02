use coldplate_ipc::d5next::Edit;

use super::*;
use crate::d5next::{Folders, Work};

impl Service {
    pub(super) fn route_device(&mut self, client: u64, request: &Request) -> bool {
        if self.instances.own.is_some() {
            if matches!(
                request,
                Request::SetLeakshieldFeed { .. }
                    | Request::SetQuadroFeeds { .. }
                    | Request::SetQuadroOverride { .. }
                    | Request::LinkQuadroOverride { .. }
                    | Request::SetAquaeroFeeds { .. }
                    | Request::SetAquaeroName { .. }
            ) {
                self.hub.reply(
                    client,
                    &[Event::Failed {
                        message: tr("Manage other devices in the main Coldplate window."),
                    }],
                );
                return true;
            }
            return false;
        }
        let mut pump = |serial: &str, query, work| {
            let Some((connected, stream)) = self.hub.link(client) else {
                return Ok(());
            };
            self.pump_settings.start(
                client,
                serial.to_owned(),
                query,
                work,
                Folders {
                    undo: self.session.before_write(),
                    profiles: self.session.profiles_folder(),
                },
                crate::d5next::Connection::new(connected, stream)?,
            )
        };
        let settings = match request {
            Request::ReadAquaeroSettings { .. }
            | Request::SetAquaeroMode { .. }
            | Request::SetAquaeroAssignment { .. }
            | Request::SetAquaeroSharedAssignment { .. }
            | Request::SetAquaeroController { .. }
            | Request::SetAquaeroPreset { .. }
            | Request::SetAquaeroSharedPreset { .. }
            | Request::SetAquaeroSharedTarget { .. }
            | Request::SetAquaeroTarget { .. }
            | Request::SetAquaeroSharedPoint { .. }
            | Request::SetAquaeroSharedPointTemperature { .. }
            | Request::SetAquaeroPointTemperature { .. }
            | Request::SetAquaeroPoint { .. }
            | Request::SetAquaeroSoftware { .. }
            | Request::SetAquaeroStart { .. }
            | Request::SetAquaeroSource { .. }
            | Request::ApplyAquaeroSettings { .. }
            | Request::SaveAquaeroProfile { .. }
            | Request::LoadAquaeroProfile { .. }
            | Request::SetAquaeroClock { .. }
            | Request::ReadAquaeroNames { .. }
            | Request::WriteAquaeroNames { .. } => {
                let Some((connected, _)) = self.hub.link(client) else {
                    return true;
                };
                Some(if self.session.monitor().aquaero {
                    self.aquaero.settings(
                        client,
                        request,
                        &self.aquaero_shown,
                        self.session.before_write(),
                        &self.stop,
                        Arc::clone(connected),
                    )
                } else {
                    Err(aquaero::State::Off.text())
                })
            }
            Request::ReadAquaero4Names { .. } | Request::SetAquaero4Names { .. } => {
                let Some((connected, _)) = self.hub.link(client) else {
                    return true;
                };
                Some(if client == WEB_CLIENT {
                    Err(tr("Manage other devices in the main Coldplate window."))
                } else {
                    self.aquaero4_names.start(
                        client,
                        &self.boards.aquaero4s,
                        request,
                        self.session.before_write(),
                        Arc::clone(connected),
                    )
                })
            }
            Request::ReadD5NextSettings { serial, query } => Some(pump(serial, *query, Work::Read)),
            Request::ReadD5NextNames { serial, query } => {
                Some(pump(serial, *query, Work::ReadNames))
            }
            Request::SetD5NextNames {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Rename(edit.clone()))),
            Request::CalibrateD5Next {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Edit(Edit::Calibration(*edit)))),
            Request::SetD5NextSensors {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Work::Edit(Edit::Sensors(edit.clone())),
            )),
            Request::SetD5NextAlarms {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Edit(Edit::Alarms(edit.clone())))),
            Request::SetD5NextDisplay {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Work::Edit(Edit::Display(edit.clone())),
            )),
            Request::SwitchD5NextProfile {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Edit(Edit::Profile(*edit)))),
            Request::KeepD5NextProfile {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Keep(edit.clone()))),
            Request::SetD5NextAlarmLimit {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Work::Edit(Edit::Alarms((*edit).into())),
            )),
            Request::SetD5NextFan {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Edit(Edit::Fan(edit.clone())))),
            Request::SetD5NextPump {
                serial,
                query,
                edit,
            } => Some(pump(serial, *query, Work::Edit(Edit::Pump(edit.clone())))),
            Request::SetD5NextLighting {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Work::Edit(Edit::Lighting(edit.clone())),
            )),
            Request::Farbwerk360Settings {
                serial,
                query,
                edit,
            } => Some(self.farbwerk.start(
                client,
                serial.clone(),
                *query,
                edit.as_ref(),
                self.session.before_write(),
            )),

            Request::HighFlowSettings {
                serial,
                query,
                with_names,
                edit,
            } => Some(self.highflow.start(
                client,
                serial.clone(),
                *query,
                *with_names,
                edit.clone(),
                self.session.before_write(),
            )),
            Request::HighFlowVolume {
                serial,
                query,
                reset,
            } => Some(self.highflow.volume(client, serial.clone(), *query, *reset)),
            Request::AquastreamXtSettings {
                serial,
                query,
                edit,
            } => Some(self.xt_settings.start(
                &mut self.boards.xt_pumps,
                client,
                serial,
                *query,
                *edit,
                self.session.monitor().boards,
                self.session.before_write(),
            )),
            Request::ReadQuadroSettings { .. }
            | Request::ApplyQuadroSettings { .. }
            | Request::ReadQuadroNames { .. }
            | Request::ApplyQuadroNames { .. }
            | Request::ReadQuadroProfiles { .. }
            | Request::KeepQuadroProfile { .. }
            | Request::SwitchQuadroProfile { .. }
            | Request::SetQuadroLed { .. } => Some(if self.session.monitor().quadro {
                let folders = self.quadro_folders();
                let result = self.quadros.settings(request, client, &folders);
                if let (Request::SwitchQuadroProfile { serial, .. }, Ok(())) = (request, &result) {
                    let before = self.session.profile_status();
                    self.session.quadro_profile_chosen(serial);
                    self.hub.broadcast(&self.session.profile_news(before));
                }
                result
            } else {
                Err(crate::quadro::off())
            }),
            _ => None,
        };
        if let Some(result) = settings {
            self.hub.reply(
                client,
                &[match result {
                    Ok(()) => Event::Done,
                    Err(message) => Event::Failed { message },
                }],
            );
            return true;
        }
        if let Request::SetLeakshieldFeed {
            serial,
            revision,
            sources,
        } = request
        {
            let inputs = sources.as_ref().map(|_| self.leak_inputs());
            let reply = match self.boards.shields.change(
                &self.session,
                serial,
                *revision,
                sources.clone(),
                inputs.as_deref(),
            ) {
                Ok(()) => {
                    self.tell_seen();
                    Event::Done
                }
                Err(message) => Event::Failed { message },
            };
            self.hub.reply(client, &[reply]);
            return true;
        }
        if let Request::SetQuadroFeeds {
            target,
            before,
            after,
            wide,
        } = request
            && coldplate_ipc::quadro::adds_quadro_feed(before, after, wide.as_ref())
            && !self
                .quadros
                .target(&target.serial)
                .is_some_and(|now| now.same_device(target))
        {
            self.hub.reply(
                client,
                &[Event::Failed {
                    message: tr("Wait for live readings from this QUADRO and try again."),
                }],
            );
            return true;
        }
        if let Request::SetQuadroOverride { serial, .. }
        | Request::LinkQuadroOverride { serial, .. } = request
            && self.quadros.target(serial).is_none()
        {
            let message = tr("Wait for live readings from this QUADRO and try again.");
            self.hub.reply(client, &[Event::Failed { message }]);
            return true;
        }
        if let Request::SetAquaeroFeeds {
            serial,
            before,
            after,
        } = request
            && after.iter().any(|slot| !before.contains(slot))
            && let Err(message) = self.aquaero.can_feed(serial, &self.aquaero_shown)
        {
            self.hub.reply(client, &[Event::Failed { message }]);
            return true;
        }
        false
    }
}
