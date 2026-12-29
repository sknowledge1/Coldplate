use coldplate_ipc::RestartChoice;
use coldplate_ipc::i18n::{tr, tr_static, trc, trf};
use slint::ComponentHandle;

use super::super::props::{button_row, note_row, number_row, picker_row, switch_row, with_help};
use super::super::{Controller, sync_props};
use crate::Play;

impl Controller {
    pub(in crate::controller) fn refresh_service_settings(&mut self) {
        let service = &self.play.service;
        let monitor = service.monitor;
        let modules = service.modules;
        let mut guard = vec![with_help(
            switch_row(
                "guard",
                &tr("Automatic maintenance mode"),
                service.guard_shutdown,
            ),
            &tr(
                "Turns on when output actions shut the computer down three times in a row, each \
                     within ten minutes of the service starting.",
            ),
        )];
        if !self.play.shutdowns.is_empty() {
            let times: Vec<String> = self
                .play
                .shutdowns
                .iter()
                .map(|time| super::super::time_text(*time))
                .collect();
            // i18n: {0} lists up to three days with their time of day, the oldest first
            guard.push(note_row(&trf(
                "Shut down or restarted by an output action, the last times: {0}",
                &[&times.join("; ")],
            )));
        }
        sync_props(&self.play.guard_settings, guard);
        let module_rows = vec![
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
                "A fan that uses a virtual sensor goes to its fallback while Virtual Sensors is off. \
                 Switched on again, an output action can run at once.",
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
        let mut administration = vec![
            with_help(
                picker_row(
                    "restart",
                    // i18n: what Coldplate does when the device has settings other than its active profile that Coldplate did not write
                    &tr("If the OCTO's settings differ from the active profile"),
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
                &tr("This can happen after a power cut or when another program changes the OCTO."),
            ),
            with_help(
                number_row(
                    "service-start-delay",
                    &tr("Start delay in seconds"),
                    f64::from(service.start_delay),
                    1,
                    0,
                    (0.0, f64::from(coldplate_ipc::MOST_START_DELAY)),
                ),
                &tr("Applies before the service opens the device and runs automation."),
            ),
            with_help(
                number_row(
                    "service-wake-hold",
                    &tr("Alert delay in seconds"),
                    f64::from(service.wake_hold),
                    1,
                    0,
                    (0.0, f64::from(coldplate_ipc::MOST_WAKE_HOLD)),
                ),
                &tr(
                    "Messages, sounds, e-mail, MQTT, shutdown and restart wait this long after a start or \
                     waking. Fans and settings do not wait.",
                ),
            ),
        ];
        if service.restart == RestartChoice::PutBack && !self.profile_matches {
            administration.splice(
                1..1,
                [
                    note_row(&tr(
                        "The OCTO's settings differ from the active profile now. Coldplate can replace them at the \
                         OCTO's next start. To keep them, press “Save Device Settings Into This Profile” at the active profile.",
                    )),
                    button_row("open-profiles", &tr("Open Profiles")),
                ],
            );
        }
        sync_props(&self.play.service_settings, administration);
        let mut rows = vec![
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
            with_help(
                switch_row(
                    "drives",
                    &tr("Drives: space, temperature and health"),
                    monitor.drives,
                ),
                &tr("Can keep some hard disks from going to sleep."),
            ),
        ];
        if crate::screenshot::sandboxed() {
            rows.push(note_row(&tr(
                "The Flatpak can read free space only for the drive with your home folder.",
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
                "A fan that uses a sensor you switch off here goes to its fallback.",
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
        if key == "open-profiles" {
            if let Some(window) = self.window.upgrade() {
                window.set_page(crate::Page::Profiles);
            }
            return;
        }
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
