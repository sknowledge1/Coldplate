use super::*;

impl Service {
    pub(super) fn route_device(&mut self, client: u64, request: &Request) -> bool {
        if self.instances.own.is_some() {
            if matches!(
                request,
                Request::SetLeakshieldFeed { .. }
                    | Request::SetQuadroFeeds { .. }
                    | Request::SetAquaeroFeeds { .. }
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
        let mut pump = |serial: &str, query, edit| {
            let Some((connected, stream)) = self.hub.link(client) else {
                return Ok(());
            };
            self.pump_settings.start(
                client,
                serial.to_owned(),
                query,
                edit,
                self.session.before_write(),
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
            | Request::SetAquaeroPoint { .. } => {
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
            Request::ReadD5NextSettings { serial, query } => Some(pump(serial, *query, None)),
            Request::CalibrateD5Next {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Calibration(*edit)),
            )),
            Request::SetD5NextAlarms {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Alarms(edit.clone())),
            )),
            Request::SetD5NextDisplay {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Display(edit.clone())),
            )),
            Request::SetD5NextAlarmLimit {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Alarms((*edit).into())),
            )),
            Request::SetD5NextFan {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Fan(edit.clone())),
            )),
            Request::SetD5NextPump {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Pump(edit.clone())),
            )),
            Request::SetD5NextLighting {
                serial,
                query,
                edit,
            } => Some(pump(
                serial,
                *query,
                Some(coldplate_ipc::d5next::Edit::Lighting(*edit)),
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
                &mut self.xt_pumps,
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
            | Request::ApplyQuadroNames { .. } => Some(if self.session.monitor().quadro {
                self.quadros
                    .settings(request, client, self.session.before_write())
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
            let reply = match self.shields.change(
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
        } = request
            && after.iter().any(|slot| !before.contains(slot))
            && self.quadros.target(&target.serial).as_ref() != Some(target)
        {
            self.hub.reply(
                client,
                &[Event::Failed {
                    message: tr("Wait for live readings from this QUADRO and try again."),
                }],
            );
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
