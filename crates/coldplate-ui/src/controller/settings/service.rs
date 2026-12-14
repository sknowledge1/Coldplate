use coldplate_ipc::RestartChoice;
use coldplate_ipc::i18n::{tr, tr_static, trc, trf};
use slint::ComponentHandle;

use super::super::props::{heading_row, note_row, number_row, picker_row, switch_row};
use super::super::{Controller, sync_props};
use crate::Play;

impl Controller {
    pub(in crate::controller) fn refresh_service_settings(&mut self) {
        let service = &self.play.service;
        let monitor = service.monitor;
        let modules = service.modules;
        let guard = vec![
            switch_row(
                "guard",
                &tr("Automatic maintenance mode"),
                service.guard_shutdown,
            ),
            note_row(&tr(
                "Becomes active if the computer was shut down three times in a row by the Coldplate service: \
                 by an output action, each time within ten minutes of the service starting.",
            )),
        ];
        let mut guard = guard;
        guard.push(note_row(&if self.play.shutdowns.is_empty() {
            tr("No output action has shut the computer down or restarted it yet.")
        } else {
            let times: Vec<String> = self
                .play
                .shutdowns
                .iter()
                .map(|time| super::super::time_text(*time))
                .collect();
            // i18n: {0} lists up to three days with their time of day, the oldest first
            trf(
                "Shut down or restarted by an output action, the last times: {0}",
                &[&times.join("; ")],
            )
        }));
        sync_props(&self.play.guard_settings, guard);
        let module_rows = vec![
            heading_row(&tr("Active Automation Modules")),
            switch_row("module-inputs", &tr("Input Values"), modules.inputs),
            switch_row(
                "module-virtual-sensors",
                &tr("Virtual Sensors"),
                modules.virtual_sensors,
            ),
            switch_row("module-outputs", &tr("Output Actions"), modules.outputs),
            switch_row("module-profiles", &tr("Global Profiles"), modules.profiles),
            switch_row("module-hotkeys", &tr("Hotkeys"), modules.hotkeys),
            note_row(&tr(
                "A part that is switched off rests at once: input values have no value, virtual sensors keep \
                 the value they last had, output actions do nothing, the active global profile stays, hotkeys \
                 do nothing. Switched on again, input values start from their startup value, or from their last \
                 value where they keep it, and an output action whose blocks say so runs at once.",
            )),
        ];
        sync_props(&self.play.module_settings, module_rows);
        let running = service.running();
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_maintenance(service.maintenance);
            window
                .global::<crate::App>()
                .set_safe_mode(service.safe_mode);
            play.set_inputs_running(running.inputs);
            play.set_sensors_running(running.virtual_sensors);
            play.set_outputs_running(running.outputs);
            play.set_profiles_running(running.profiles);
            play.set_hotkeys_running(running.hotkeys);
        }
        let administration = vec![
            heading_row(&tr("When the OCTO Has Other Settings")),
            note_row(&tr(
                "The OCTO can start again with other settings than its active profile, for example \
                 after the computer was switched off, or be given other settings by another program. \
                 Coldplate notes it in the event log either way.",
            )),
            picker_row(
                "restart",
                // i18n: what Coldplate does when the device has settings other than its active profile that Coldplate did not write
                &tr("What to do"),
                &[
                    // i18n: one of three things to do when the device has other settings than its profile
                    tr_static("Ask"),
                    // i18n: one of three things to do when the device has other settings than its profile
                    tr_static("Put the active profile back"),
                    // i18n: one of three things to do when the device has other settings than its profile
                    tr_static("Do nothing"),
                ],
                match service.restart {
                    RestartChoice::Ask => 0,
                    RestartChoice::PutBack => 1,
                    RestartChoice::Nothing => 2,
                },
            ),
            // i18n: a heading on the Service page, above the start delay
            heading_row(&tr("When the Service Starts")),
            number_row(
                "service-start-delay",
                &tr("Start delay in seconds"),
                f64::from(service.start_delay),
                1,
                0,
                (0.0, f64::from(coldplate_ipc::MOST_START_DELAY)),
            ),
            note_row(&tr(
                "After each start, however it was started, the service waits this long before it opens the \
                 device, reads this computer's sensors and runs the automation. It answers the window at once.",
            )),
            // i18n: a heading on the Service page, above the alert delay that holds after each service start and each wake from sleep
            heading_row(&tr("Alerts After a Start or Waking From Sleep")),
            number_row(
                "service-wake-hold",
                &tr("Alert delay in seconds"),
                f64::from(service.wake_hold),
                1,
                0,
                (0.0, f64::from(coldplate_ipc::MOST_WAKE_HOLD)),
            ),
            note_row(&tr(
                "Output actions that alert (a message, notification, sound, log line, e-mail or MQTT message, \
                 shutting down or restarting) wait this long after each start of the service, once its start \
                 delay is over, and after the computer wakes from sleep. So a pump still speeding up or a sensor \
                 not yet read does not set them off. One still due afterwards runs then. Nothing that sets the \
                 device or its fans waits.",
            )),
        ];
        sync_props(&self.play.service_settings, administration);
        let mut rows = vec![
            heading_row(&tr("Hardware Monitoring")),
            note_row(&tr(
                "Switch off what gets in the way of other monitoring programs, or what you do not want read.",
            )),
            switch_row(
                "processor",
                &tr("Processor: load, frequency, temperature"),
                monitor.processor,
            ),
            switch_row("graphics", &tr("Graphics cards"), monitor.graphics),
            // i18n: the computer's working memory (RAM), one of the parts the hardware monitor reads
            switch_row("memory", &trc("hardware monitor", "Memory"), monitor.memory),
            switch_row(
                "boards",
                &tr("Mainboard and other sensor chips"),
                monitor.boards,
            ),
            switch_row(
                "aquaero",
                // i18n: a switch on the Service page; aquaero is a device's name, kept as it is
                &tr("aquaero over USB: sensors, aquabus pumps, fans and other outputs"),
                monitor.aquaero,
            ),
            switch_row(
                "quadro",
                // i18n: QUADRO is the name of a device
                &tr("QUADRO over USB: its own sensors and fans"),
                monitor.quadro,
            ),
            switch_row(
                "drives",
                &tr("Drives: how full, temperature"),
                monitor.drives,
            ),
            // i18n: a note under the switch for drives on the Service page; drivetemp is the name of a
            // i18n: kernel driver, kept as it is
            note_row(&tr(
                "Drive temperatures are read every second. The kernel's drivetemp documentation says such reads can keep some hard disks from going to sleep.",
            )),
        ];
        if crate::screenshot::sandboxed() {
            rows.push(note_row(&tr(
                "In the Flatpak, how full a drive is can be read only for the drive that holds your home folder.",
            )));
        }
        rows.extend([
            switch_row(
                "network",
                &tr("Network: speed, data, utilization"),
                monitor.network,
            ),
            switch_row(
                "power-supplies",
                &tr("Power supplies and batteries"),
                monitor.power_supplies,
            ),
            note_row(&tr(
                "A part switched off goes from every list at once; what reads one of its values gets that \
                 value's fallback. The time is always there, in local time and in UTC.",
            )),
        ]);
        sync_props(&self.play.monitor_settings, rows);
        let web = self.play.service.web;
        let web_rows = vec![
            switch_row("web-on", &tr("Serve the web page in this network"), web.on),
            number_row(
                "web-port",
                // i18n: label; the number of the network port the web page is served at follows
                &tr("Port"),
                f64::from(web.port),
                1,
                0,
                (f64::from(coldplate_ipc::LOWEST_WEB_PORT), 65_535.0),
            ),
        ];
        sync_props(&self.play.web_settings, web_rows);
        self.refresh_web();
        self.refresh_audio_settings();
        self.refresh_event_log();
    }

    pub(in crate::controller) fn set_service_setting(&mut self, key: &str, text: &str) {
        let on = text == "1";
        let service = &mut self.play.service;
        let locked = service.maintenance;
        match key {
            "maintenance" => service.maintenance = on,
            "safe-mode" => service.safe_mode = on,
            "service-start-delay" => {
                let Ok(seconds) = text.trim().parse::<f64>() else {
                    self.refresh_service_settings();
                    return;
                };
                service.start_delay =
                    seconds.clamp(0.0, f64::from(coldplate_ipc::MOST_START_DELAY)) as u32;
            }
            "service-wake-hold" => {
                let Ok(seconds) = text.trim().parse::<f64>() else {
                    self.refresh_service_settings();
                    return;
                };
                service.wake_hold =
                    seconds.clamp(0.0, f64::from(coldplate_ipc::MOST_WAKE_HOLD)) as u32;
            }
            "guard" if !locked => service.guard_shutdown = on,
            "module-inputs" if !locked => service.modules.inputs = on,
            "module-virtual-sensors" if !locked => service.modules.virtual_sensors = on,
            "module-outputs" if !locked => service.modules.outputs = on,
            "module-profiles" if !locked => service.modules.profiles = on,
            "module-hotkeys" if !locked => service.modules.hotkeys = on,
            "restart" => {
                service.restart = match text {
                    "1" => RestartChoice::PutBack,
                    "2" => RestartChoice::Nothing,
                    _ => RestartChoice::Ask,
                }
            }
            "processor" => service.monitor.processor = on,
            "graphics" => service.monitor.graphics = on,
            "memory" => service.monitor.memory = on,
            "drives" => service.monitor.drives = on,
            "network" => service.monitor.network = on,
            "boards" => service.monitor.boards = on,
            "power-supplies" => service.monitor.power_supplies = on,
            "aquaero" => service.monitor.aquaero = on,
            "quadro" => service.monitor.quadro = on,
            "web-on" => service.web.on = on,
            "web-port" => {
                let Ok(port) = text.trim().parse::<f64>() else {
                    self.refresh_service_settings();
                    return;
                };
                service.web.port =
                    port.clamp(f64::from(coldplate_ipc::LOWEST_WEB_PORT), 65_535.0) as u16;
            }
            _ => return,
        }
        self.send_service();
        self.refresh_service_settings();
    }
}
