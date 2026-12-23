use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use coldplate_i18n::{tr, trf};
use coldplate_proto::octo::FlowSensorType;
use slint::{ComponentHandle, SharedString};

use crate::{Device, ISSUE, Options, Report, backup, collect::Run};

slint::include_modules!();

struct Session {
    report: Report,
    include: Vec<bool>,
    run: Option<(Run, Option<usize>)>,
    flow: Option<usize>,
}

fn label(d: &Device) -> String {
    let model = if d.model == "Unknown model" {
        tr("Unknown model")
    } else {
        d.model.to_owned()
    };
    let mut name = format!("{} · {model}", d.id);
    if let Some(version) = d.firmware {
        name.push_str(&trf(" · firmware {0}", &[&version]));
    }
    name
}

fn detail(d: &Device) -> String {
    match d.result {
        "readings_and_settings" => tr("Readings and selected settings included."),
        "readings" => tr("Readings included."),
        "access_denied" if std::env::var_os("FLATPAK_ID").is_some() => {
            tr("Device access is limited. Try the standalone collector outside Flatpak.")
        }
        "access_denied" if cfg!(target_os = "linux") => {
            tr("No access to readings. See Install in the project README for USB access.")
        }
        "access_denied" => tr("Windows denied access. You can still include the basic details."),
        "settings_skipped" | "settings_unrecognised" | "settings_unavailable" => {
            tr("Readings included. We couldn’t check the settings.")
        }
        "inventory_only" | "requires_request" | "unknown_firmware" | "ambiguous"
        | "unexpected_layout" => {
            tr("We don’t recognise this layout. The basic details still help.")
        }
        _ => tr("We couldn’t finish reading this device. You can keep the partial report."),
    }
}

impl Session {
    fn pair(&self) -> Option<[usize; 2]> {
        let unique = |pid| {
            let mut matches = self
                .report
                .devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.product_id == pid);
            let (i, _) = matches.next()?;
            (matches.next().is_none() && self.include[i]).then_some(i)
        };
        Some([unique(0xf00d)?, unique(0xf001)?])
    }

    fn refresh(&mut self, ui: &Collector) {
        ui.set_pair(self.pair().is_some());
        if !ui.get_pair() {
            ui.set_connected(false);
        }
        let mut entries = Vec::new();
        let flow = self
            .report
            .devices
            .iter()
            .enumerate()
            .filter(|(i, d)| self.include[*i] && d.settings.contains_key("pulses_per_litre"))
            .min_by_key(|(_, d)| d.product_id != 0xf00d)
            .map(|(i, _)| i);
        for (index, d) in self.report.devices.iter().enumerate() {
            entries.push(Entry {
                name: label(d).into(),
                detail: detail(d).into(),
                include: self.include[index],
                retry: matches!(
                    d.result,
                    "access_denied"
                        | "timeout"
                        | "disconnected"
                        | "no_status"
                        | "settings_unavailable"
                ),
            });
        }
        if self.flow != flow {
            ui.set_sensor(0);
            ui.set_coolant(0);
            self.flow = flow;
        }
        ui.set_subject(
            flow.map_or_else(SharedString::new, |i| label(&self.report.devices[i]).into()),
        );
        ui.set_entries(entries.as_slice().into());
        ui.set_selected(self.include.contains(&true) || self.report.backup.is_some());
        ui.set_backup(self.report.backup.is_some());
    }

    fn preview(&self, ui: &Collector, skip: bool) {
        let mut output = Report::new(self.report.example);
        output.elapsed_ms = self.report.elapsed_ms;
        output.event_ms = self.report.event_ms;
        output.wanted.clone_from(&self.report.wanted);
        output.backup.clone_from(&self.report.backup);
        let mut summary = Vec::new();
        if let Some(page) = &output.wanted {
            summary.push(trf("Page you ask for: {0}", &[page]));
        }
        for (i, d) in self.report.devices.iter().enumerate() {
            if !self.include[i] {
                continue;
            }
            let mut d = d.clone();
            d.identify(output.devices.len());
            if !skip
                && self.flow == Some(i)
                && let 1..=5 = ui.get_sensor()
            {
                let sensor = [
                    "high_flow_2",
                    "high_flow_lt",
                    "high_flow",
                    "digmesa_56",
                    "digmesa_33",
                ][ui.get_sensor() as usize - 1];
                d.owner.insert("source", "windows_selection");
                d.owner.insert("sensor", sensor);
                let c = ui.get_coolant();
                if ui.get_sensor() <= 3 && (1..=4).contains(&c) {
                    d.owner
                        .insert("coolant", if c <= 2 { "dp_ultra" } else { "water" });
                    d.owner.insert(
                        "fittings",
                        if c % 2 == 1 {
                            "over_7_mm"
                        } else {
                            "up_to_7_mm"
                        },
                    );
                } else if ui.get_sensor() > 3 && (1..=2).contains(&c) {
                    d.owner
                        .insert("coolant", if c == 1 { "dp_ultra" } else { "water" });
                }
            }
            summary.push(format!("{}\n{}", label(&d), detail(&d)));
            output.devices.push(d);
        }
        if !skip
            && ui.get_connected()
            && let Some(pair) = self.pair()
        {
            output.owner_aquabus = Some(pair.map(|i| {
                let index = self.include[..i].iter().filter(|&&keep| keep).count();
                output.devices[index].id
            }));
            summary.push(tr("QUADRO connected to aquaero by aquabus."));
        }
        if output.backup.is_some() {
            summary.push(tr("Backup structure included."));
        }
        match output.render() {
            Ok(text) => {
                ui.set_report(text.into());
                ui.set_summary(summary.join("\n\n").into());
                ui.set_step(2);
                ui.set_expanded(false);
                ui.set_message("".into());
            }
            Err(_) => ui.set_message(
                tr("This report is too long for one comment. Select fewer devices.").into(),
            ),
        }
    }

    fn poll(&mut self, ui: &Collector) {
        let Some((run, retry)) = &mut self.run else {
            return;
        };
        let (fraction, names) = run.progress();
        ui.set_activity(names.into());
        ui.set_progress(fraction);
        let Some(mut devices) = run.poll() else {
            return;
        };
        let elapsed = run.elapsed();
        if let Some(i) = *retry {
            if let Some(mut d) = devices.pop() {
                d.id = self.report.devices[i].id;
                self.report.devices[i] = d;
                self.report.elapsed_ms = self.report.elapsed_ms.max(elapsed);
                self.flow = None;
                ui.set_connected(false);
                self.report.event_ms = None;
            } else {
                ui.set_message(
                    tr("We couldn’t find that device again. Your original results are still here.")
                        .into(),
                );
            }
        } else {
            self.report.devices = devices;
            self.report.elapsed_ms = elapsed;
            self.include = vec![true; self.report.devices.len()];
        }
        self.run = None;
        ui.set_busy(false);
        if self.report.devices.is_empty() && self.report.backup.is_none() {
            ui.set_message(if self.report.package == "flatpak" {
                tr("No devices visible. Try the standalone collector outside Flatpak.")
            } else {
                tr("We couldn’t see a device. Check the USB connection or tell us which controller it connects to.")
            }.into());
            return;
        }
        self.refresh(ui);
        ui.set_step(1);
    }
}

pub fn window(
    options: Options,
    snapshot: Option<PathBuf>,
    page: Option<String>,
    design: Option<String>,
) -> Result<(), slint::PlatformError> {
    let ui = Collector::new()?;
    let _ = slint::select_bundled_translation(coldplate_i18n::language());
    if let Some(design) = design {
        ui.invoke_scheme(design == "dark");
    }
    ui.set_demo(options.demo);
    ui.set_link(ISSUE.into());
    ui.set_seconds(options.seconds.unwrap_or(10) as i32);
    let mut sensors: Vec<SharedString> = vec![tr("I’m Not Sure").into()];
    sensors.extend(FlowSensorType::ALL.map(|s| SharedString::from(s.name())));
    ui.set_sensors(sensors.as_slice().into());
    let mut report = Report::new(options.demo);
    ui.set_wanted(options.wanted.as_deref().unwrap_or_default().into());
    report.wanted = options.wanted;
    if let Some(path) = options.backup {
        report.backup = backup::read(&path).ok();
        if report.backup.is_none() {
            ui.set_message(tr("Could not read this backup. You can continue without it.").into());
        }
        ui.set_backup(report.backup.is_some());
        ui.set_more(true);
    }
    let state = Rc::new(RefCell::new(Session {
        report,
        include: vec![],
        run: None,
        flow: None,
    }));
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let shared = state.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(80),
        move || {
            if let Some(ui) = weak.upgrade() {
                shared.borrow_mut().poll(&ui);
            }
        },
    );
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_begin(move |index| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut session = shared.borrow_mut();
        if session.run.is_some() {
            return;
        }
        let retry = usize::try_from(index).ok();
        let key = retry.map(|i| session.report.devices[i].key.clone());
        ui.set_message("".into());
        ui.set_activity("".into());
        ui.set_progress(0.);
        ui.set_busy(true);
        ui.set_marked(false);
        session.report.event_ms = None;
        let seconds = if ui.get_longer() {
            120
        } else {
            ui.get_seconds() as u64
        };
        session.run = Some((Run::start(ui.get_demo(), seconds, key), retry));
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_mark(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        s.report.event_ms = s.run.as_ref().map(|(run, _)| run.elapsed());
        ui.set_marked(true);
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_cancel(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        if s.run.take().is_some() {
            ui.set_busy(false);
            ui.set_message(tr("Reading cancelled. Nothing was sent.").into());
        } else {
            let _ = ui.hide();
        }
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_pick_backup(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        ui.set_message("".into());
        let outline = if ui.get_backup() {
            None
        } else {
            let Some(path) = rfd::FileDialog::new().pick_file() else {
                return;
            };
            let data = backup::read(&path).ok();
            if data.is_none() {
                ui.set_message(
                    tr("Could not read this backup. You can continue without it.").into(),
                );
            }
            data
        };
        let mut s = shared.borrow_mut();
        s.report.backup = outline;
        s.refresh(&ui);
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_include(move |index, include| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        let index = index as usize;
        s.include[index] = include;
        let remove_backup = !include
            && s.report
                .backup
                .as_ref()
                .is_some_and(|b| b.product_id == s.report.devices[index].product_id);
        if remove_backup {
            s.report.backup = None;
        }
        s.report.event_ms = None;
        ui.set_report("".into());
        ui.set_summary("".into());
        ui.set_message(if remove_backup {
            tr("We also removed the backup for this model.").into()
        } else {
            "".into()
        });
        s.refresh(&ui);
    });
    let weak = ui.as_weak();
    ui.on_preview(move |skip| {
        if let Some(ui) = weak.upgrade() {
            state.borrow().preview(&ui, skip);
        }
    });
    let weak = ui.as_weak();
    ui.on_save(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("coldplate-report.txt")
            .save_file()
        else {
            return;
        };
        let saved = std::fs::write(path, ui.get_report().as_bytes()).is_ok();
        ui.set_message(
            if saved {
                tr("Report saved on this computer.")
            } else {
                tr("Could not save the report. Choose another folder.")
            }
            .into(),
        );
    });
    let weak = ui.as_weak();
    let clipboard = RefCell::new(None);
    ui.on_share(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if ui.get_demo() {
            return;
        }
        let copied = arboard::Clipboard::new().and_then(|mut clip| {
            clip.set_text(ui.get_report().to_string())?;
            *clipboard.borrow_mut() = Some(clip);
            Ok(())
        });
        if copied.is_err() {
            ui.set_expanded(true);
            ui.set_message(tr("Copy the text above yourself or save it to a file.").into());
        } else if webbrowser::open(ISSUE).is_err() {
            ui.set_message(tr("Report copied. Open the link above in your browser.").into());
        } else {
            ui.set_message(
                tr("Report copied. Paste it into the comment box, then choose Comment.").into(),
            );
        }
    });
    let weak = ui.as_weak();
    ui.on_describe(move || {
        if let Some(ui) = weak.upgrade()
            && !ui.get_demo()
            && webbrowser::open(ISSUE).is_err()
        {
            ui.set_message(ISSUE.into());
        }
    });
    if let Some(path) = snapshot {
        if !options.demo {
            return Err(slint::PlatformError::Other(tr(
                "Snapshots require demo mode.",
            )));
        }
        if matches!(page.as_deref(), Some("check" | "report")) {
            ui.invoke_begin(-1);
        }
        let weak = ui.as_weak();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(350),
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if ui.get_busy() {
                    return;
                }
                if page.as_deref() == Some("report") && ui.get_step() == 1 {
                    ui.invoke_preview(false);
                    return;
                }
                let image = ui.window().take_snapshot().expect("a demo window");
                let mut encoder = png::Encoder::new(
                    std::io::BufWriter::new(std::fs::File::create(&path).expect("snapshot path")),
                    image.width(),
                    image.height(),
                );
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(image.as_bytes())
                    .unwrap();
                let _ = slint::quit_event_loop();
            },
        );
        return ui.run();
    }
    ui.run()
}
