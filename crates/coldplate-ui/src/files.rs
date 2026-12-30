use std::cell::RefCell;
use std::fs;
use std::rc::{Rc, Weak};

use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::logfile::LogFile;
use coldplate_proto::octo::Backup;
use slint::ComponentHandle as _;

use crate::controller::Controller;
use crate::{App, AppWindow, BackupPage, Data, DeviceView, Octo, Pages, Play};

// i18n: a kind of file in a file dialog: the settings of a device
const FILTER_NAME: &str = tr_later("Device backup");
const FILTER_EXTENSIONS: &[&str] = &["xml"];

pub fn install(window: &AppWindow, controller: &Rc<RefCell<Controller>>) {
    let app = window.global::<App>();
    app.on_save_setup_file({
        let controller = Rc::downgrade(controller);
        move || {
            if let Some((session, backup)) = controller.upgrade().and_then(|c| {
                let c = c.borrow();
                c.aquaero_backup()
                    .map(|((id, file), bytes)| (Session::Aquaero(id, file), bytes))
                    .or_else(|| c.d5_backup().map(|(id, bytes)| (Session::D5(id), bytes)))
                    .or_else(|| {
                        c.farbwerk_backup()
                            .map(|(id, bytes)| (Session::Farbwerk(id), bytes))
                    })
                    .or_else(|| {
                        c.flow_backup()
                            .map(|(id, bytes)| (Session::Meter(id), bytes))
                    })
                    .or_else(|| c.xt_backup().map(|(id, bytes)| (Session::Xt(id), bytes)))
                    .or_else(|| {
                        c.setup_backup()
                            .map(|(id, bytes)| (Session::Quadro(id), bytes))
                    })
            }) {
                let _ = slint::spawn_local(save_setup(controller.clone(), session, backup));
            }
        }
    });
    app.on_open_setup_file({
        let controller = Rc::downgrade(controller);
        move || {
            if let Some(session) = controller.upgrade().and_then(|c| {
                let c = c.borrow();
                c.aquaero_file_session()
                    .map(|(id, file)| Session::Aquaero(id, file))
                    .or_else(|| c.d5_file_session().map(Session::D5))
                    .or_else(|| c.farbwerk_file_session().map(Session::Farbwerk))
                    .or_else(|| c.flow_file_session().map(Session::Meter))
                    .or_else(|| c.xt_file_session().map(Session::Xt))
                    .or_else(|| c.setup_file_session().map(Session::Quadro))
            }) {
                let _ = slint::spawn_local(open_setup(controller.clone(), session));
            }
        }
    });
    let octo = window.global::<Octo>();
    octo.on_export_settings({
        let controller = Rc::downgrade(controller);
        move |title, comment| {
            let _ = slint::spawn_local(export(
                controller.clone(),
                title.to_string(),
                comment.to_string(),
            ));
        }
    });
    octo.on_import_settings({
        let controller = Rc::downgrade(controller);
        move || {
            if let Some(session) = controller
                .upgrade()
                .and_then(|c| c.borrow().octo_file_session())
            {
                let _ = slint::spawn_local(import(controller.clone(), session));
            }
        }
    });

    let data = window.global::<Data>();
    data.on_save_log({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(save_log(controller.clone()));
        }
    });
    data.on_save_chart_picture({
        let controller = Rc::downgrade(controller);
        let window = window.as_weak();
        move |x, y, width, height| {
            let picture = window
                .upgrade()
                // i18n: what went wrong, said after "Cannot take the picture:"
                .ok_or_else(|| tr("the window is gone"))
                .and_then(|window| chart_picture(&window, (x, y, width, height)));
            let _ = slint::spawn_local(save_chart_picture(controller.clone(), picture));
        }
    });
    data.on_export_log_csv({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(export_log_csv(controller.clone()));
        }
    });
    data.on_export_source({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(export_source(controller.clone()));
        }
    });
    data.on_choose_export_folder({
        let controller = Rc::downgrade(controller);
        move |index| {
            let _ = slint::spawn_local(choose_export_folder(controller.clone(), index));
        }
    });

    let play = window.global::<Play>();
    play.on_export_item({
        let controller = Rc::downgrade(controller);
        move |kind| {
            let _ = slint::spawn_local(export_item(controller.clone(), kind));
        }
    });
    play.on_export_sensor_file({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(export_sensor(controller.clone()));
        }
    });
    play.on_import_item({
        let controller = Rc::downgrade(controller);
        move |kind| {
            let _ = slint::spawn_local(import_item(controller.clone(), kind));
        }
    });

    let pages = window.global::<Pages>();
    pages.on_export_page({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(export_page(controller.clone(), false));
        }
    });
    pages.on_export_selected({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(export_page(controller.clone(), true));
        }
    });
    let start_import = |replace| {
        let controller = Rc::downgrade(controller);
        move || {
            if let Some(current) = controller.upgrade() {
                let session = current.borrow().page_import_session();
                let _ = slint::spawn_local(import_page(controller.clone(), session, replace));
            }
        }
    };
    pages.on_import_page(start_import(true));
    pages.on_import_elements(start_import(false));
    pages.on_choose_picture({
        let controller = Rc::downgrade(controller);
        move || {
            let _ = slint::spawn_local(choose_picture(controller.clone()));
        }
    });
}

async fn export_page(controller: Weak<RefCell<Controller>>, selected_only: bool) {
    let exported = controller
        .upgrade()
        .and_then(|controller| controller.borrow().page_export(selected_only));
    let Some((name, text)) = exported else {
        return;
    };
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(if selected_only {
            tr("Export Selected Elements")
        } else {
            tr("Export Page")
        })
        .set_file_name(name)
        // i18n: a kind of file in a file dialog
        .add_filter(tr("Page files"), &["page"])
        .save_file()
        .await;
    if let Some(file) = chosen
        && let Err(error) = file.write(text.as_bytes()).await
    {
        report(
            &controller,
            // i18n: {0} is the name of a file, {1} what went wrong
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

async fn import_page(controller: Weak<RefCell<Controller>>, session: u64, replace: bool) {
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(if replace {
            tr("Import Page")
        } else {
            tr("Import Items")
        })
        // i18n: a kind of file in a file dialog
        .add_filter(tr("Page files"), &["json", "page", "xml"])
        // i18n: a kind of file in a file dialog
        .add_filter(tr("All files"), &["*"])
        .pick_file()
        .await;
    let Some(file) = chosen else {
        return;
    };
    let result = read_text(&file).and_then(|text| {
        controller.upgrade().map_or(Ok(()), |controller| {
            controller
                .borrow_mut()
                .import_page_file(session, &text, replace)
        })
    });
    if let Err(error) = result {
        report(
            &controller,
            // i18n: {0} is the name of a file, {1} what is wrong with it, a sentence of its own
            &trf("Cannot import {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

fn read_text(file: &rfd::FileHandle) -> Result<String, String> {
    let bytes = fs::read(file.path()).map_err(|error| error.to_string())?;
    String::from_utf8(bytes).map_err(|_| tr("This file is not text."))
}

fn item_filter(kind: i32) -> String {
    if kind == 0 {
        // i18n: a kind of file in a file dialog
        tr("Input value files")
    } else if kind == 1 {
        // i18n: a kind of file in a file dialog
        tr("Virtual sensor files")
    } else {
        // i18n: a kind of file in a file dialog
        tr("Output action files")
    }
}

async fn export_item(controller: Weak<RefCell<Controller>>, kind: i32) {
    let exported = controller
        .upgrade()
        .and_then(|controller| controller.borrow().item_export(kind));
    let Some((name, text)) = exported else {
        return;
    };
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(if kind == 0 {
            tr("Export Input Value")
        } else if kind == 1 {
            tr("Export Virtual Sensor")
        } else {
            tr("Export Output Action")
        })
        .set_file_name(name)
        .add_filter(item_filter(kind), &["json"])
        .save_file()
        .await;
    if let Some(file) = chosen
        && let Err(error) = file.write(text.as_bytes()).await
    {
        report(
            &controller,
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

async fn export_sensor(controller: Weak<RefCell<Controller>>) {
    let exported = controller
        .upgrade()
        .and_then(|controller| controller.borrow().sensor_file_export());
    let Some((name, exported)) = exported else {
        return;
    };
    let exported = match exported {
        Ok(exported) => exported,
        Err(problem) => {
            report(
                &controller,
                // i18n: {0} is the name of a file, {1} why it was not written, a sentence of its own
                &trf("Cannot export {0}: {1}", &[&name, &problem]),
            );
            return;
        }
    };
    let chosen = rfd::AsyncFileDialog::new()
        // i18n: the title of a file dialog; the Windows software is the device maker's own program
        .set_title(tr("Export Virtual Sensor for the Windows Software"))
        .set_file_name(name)
        // i18n: a kind of file in a file dialog
        .add_filter(tr("Virtual sensor files of the Windows software"), &["xml"])
        .save_file()
        .await;
    let Some(file) = chosen else {
        return;
    };
    if let Err(error) = file.write(exported.text.as_bytes()).await {
        report(
            &controller,
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        );
    } else if let Some(controller) = controller.upgrade() {
        controller.borrow_mut().sensor_file_exported(&exported);
    }
}

async fn import_item(controller: Weak<RefCell<Controller>>, kind: i32) {
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(if kind == 0 {
            tr("Import Input Value")
        } else if kind == 1 {
            tr("Import Virtual Sensor")
        } else {
            tr("Import Output Action")
        })
        .add_filter(
            item_filter(kind),
            if kind == 1 {
                &["json", "xml"]
            } else {
                &["json"]
            },
        )
        .add_filter(tr("All files"), &["*"])
        .pick_file()
        .await;
    let Some(file) = chosen else {
        return;
    };
    let result = read_text(&file).and_then(|text| {
        controller.upgrade().map_or(Ok(()), |controller| {
            controller.borrow_mut().import_item_text(kind, &text)
        })
    });
    if let Err(error) = result {
        report(
            &controller,
            &trf("Cannot import {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

async fn choose_picture(controller: Weak<RefCell<Controller>>) {
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Choose a Picture"))
        // i18n: a kind of file in a file dialog
        .add_filter(tr("Pictures"), &["png", "jpg", "jpeg", "svg", "bmp", "gif"])
        .pick_file()
        .await;
    if let (Some(file), Some(controller)) = (chosen, controller.upgrade()) {
        let path = file.path().to_string_lossy().into_owned();
        controller.borrow_mut().set_picture(&path);
    }
}

async fn save_log(controller: Weak<RefCell<Controller>>) {
    // The chart can change while the dialog is open: save what was shown before.
    let shown = controller.upgrade().and_then(|controller| {
        let controller = controller.borrow();
        (!controller.chart_is_empty()).then(|| {
            let own = controller.file_layout().is_own();
            (
                own.then(|| (controller.log_csv(), controller.log_xml())),
                controller.prepare_chart_export(),
            )
        })
    });
    let Some((own, export)) = shown else {
        report(&controller, &tr("There is no log data to save yet."));
        return;
    };
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Export Shown Data"))
        .set_file_name("coldplate-log.csv")
        // i18n: a kind of file in a file dialog: values in rows and columns
        .add_filter(tr("Table"), &["csv"])
        .add_filter("XML", &["xml"])
        .save_file()
        .await;
    let Some(file) = chosen else {
        return;
    };
    let Some((csv, xml)) = own else {
        if let Some(controller) = controller.upgrade() {
            export(&mut controller.borrow_mut(), file.path().to_owned());
        }
        return;
    };
    let text = match LogFile::of_name(&file.file_name()) {
        LogFile::Csv => csv,
        LogFile::Xml => xml,
    };
    if let Err(error) = file.write(text.as_bytes()).await {
        report(
            &controller,
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

async fn export_log_csv(controller: Weak<RefCell<Controller>>) {
    let Some(save) = controller
        .upgrade()
        .and_then(|c| c.borrow_mut().prepare_log_csv())
    else {
        return;
    };
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Export Log as CSV"))
        .set_file_name("coldplate-log.csv")
        .add_filter(tr("Table"), &["csv"])
        .save_file()
        .await;
    if let (Some(file), Some(controller)) = (chosen, controller.upgrade()) {
        save(&mut controller.borrow_mut(), file.path().to_owned());
    }
}

async fn export_source(controller: Weak<RefCell<Controller>>) {
    let Some((name, export)) = controller.upgrade().and_then(|controller| {
        let controller = controller.borrow();
        controller
            .source_file_name()
            .zip(controller.prepare_source_export())
    }) else {
        return;
    };
    // The kind that the name has stands first, since the dialog starts with it.
    let mut kinds = [(tr("Table"), "csv"), ("XML".to_string(), "xml")];
    if name.ends_with(".xml") {
        kinds.reverse();
    }
    let mut dialog = rfd::AsyncFileDialog::new()
        // i18n: the title of a file dialog: where the readings of one logged value are written
        .set_title(tr("Export Data"))
        .set_file_name(name);
    for (kind, ending) in kinds {
        dialog = dialog.add_filter(kind, &[ending]);
    }
    let chosen = dialog.save_file().await;
    if let (Some(file), Some(controller)) = (chosen, controller.upgrade()) {
        export(&mut controller.borrow_mut(), file.path().to_owned());
    }
}

/// The picture has no background. What shines through is found by taking it on black and on white.
fn chart_picture(window: &AppWindow, part: (f32, f32, f32, f32)) -> Result<Vec<u8>, String> {
    let data = window.global::<Data>();
    let on = |ground| {
        data.set_picture_ground(ground);
        window.window().take_snapshot()
    };
    let pictures = (on(1), on(2));
    data.set_picture_ground(0);
    let dark = pictures.0.map_err(|error| error.to_string())?;
    let light = pictures.1.map_err(|error| error.to_string())?;
    let scale = window.window().scale_factor();
    let (x, y, width, height) = part;
    let left = ((x * scale).round().max(0.0) as u32).min(dark.width());
    let top = ((y * scale).round().max(0.0) as u32).min(dark.height());
    let wide = ((width * scale).round().max(0.0) as u32).min(dark.width() - left);
    let high = ((height * scale).round().max(0.0) as u32).min(dark.height() - top);
    if wide == 0 || high == 0 || dark.size() != light.size() {
        // i18n: what went wrong, said after "Cannot take the picture:"
        return Err(tr("there is no chart to save yet"));
    }
    let row_length = dark.width() as usize * 4;
    let mut cut = Vec::with_capacity(wide as usize * high as usize * 4);
    for row in top..top + high {
        let start = row as usize * row_length + left as usize * 4;
        let row = start..start + wide as usize * 4;
        let (dark, light) = (&dark.as_bytes()[row.clone()], &light.as_bytes()[row]);
        for (dark, light) in dark.chunks_exact(4).zip(light.chunks_exact(4)) {
            cut.extend(without_ground(dark, light));
        }
    }
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, wide, high);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&cut))
        .map_err(|error| error.to_string())?;
    Ok(file)
}

/// The colour and opacity of a point that looks like this on black and on white.
fn without_ground(dark: &[u8], light: &[u8]) -> [u8; 4] {
    let through = (0..3)
        .map(|part| light[part].saturating_sub(dark[part]))
        .max()
        .unwrap_or(0);
    let alpha = u32::from(255 - through);
    let colour = |part: usize| {
        (u32::from(dark[part]) * 255 + alpha / 2)
            .checked_div(alpha)
            .map_or(0, |colour| colour.min(255) as u8)
    };
    [colour(0), colour(1), colour(2), alpha as u8]
}

async fn save_chart_picture(
    controller: Weak<RefCell<Controller>>,
    picture: Result<Vec<u8>, String>,
) {
    let picture = match picture {
        Ok(picture) => picture,
        Err(error) => {
            report(
                &controller,
                // i18n: {0} is what went wrong
                &trf("Cannot take the picture: {0}.", &[&error]),
            );
            return;
        }
    };
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Save Chart as Picture"))
        .set_file_name("coldplate-chart.png")
        // i18n: a kind of file in a file dialog
        .add_filter(tr("Picture"), &["png"])
        .save_file()
        .await;
    if let Some(file) = chosen
        && let Err(error) = file.write(&picture).await
    {
        report(
            &controller,
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

async fn choose_export_folder(controller: Weak<RefCell<Controller>>, index: i32) {
    let folder = controller
        .upgrade()
        .and_then(|controller| controller.borrow().export_folder(index))
        .filter(|folder| !crate::screenshot::sandboxed() && folder.is_dir())
        .or_else(coldplate_ipc::folders::documents);
    // i18n: the title of a folder dialog: where an automatic export writes its file
    let mut dialog = rfd::AsyncFileDialog::new().set_title(tr("Export Folder"));
    if let Some(folder) = folder {
        dialog = dialog.set_directory(folder);
    }
    if let (Some(folder), Some(controller)) = (dialog.pick_folder().await, controller.upgrade()) {
        let path = folder.path().to_string_lossy().into_owned();
        controller
            .borrow_mut()
            .set_export_setting(index, "folder", &path);
    }
}

fn report(controller: &Weak<RefCell<Controller>>, message: &str) {
    if let Some(controller) = controller.upgrade() {
        controller.borrow_mut().problem(message);
    }
}

pub(crate) fn backup_page(
    view: DeviceView,
    label: String,
    count: Result<Option<usize>, String>,
) -> BackupPage {
    let available = matches!(count, Ok(Some(_)));
    let summary = match count {
        Ok(None) => tr("Already matches"),
        Ok(Some(n)) => trf("Changes to review · {0}", &[&n]),
        Err(message) => message,
    };
    BackupPage {
        view,
        label: label.into(),
        summary: summary.into(),
        available,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AquaeroFile {
    Preset(u16),
    Target(u16),
}

enum Session {
    Aquaero(u32, AquaeroFile),
    D5(u32),
    Farbwerk(u32),
    Quadro(u32),
    Meter(u32),
    Xt(u32),
}

impl Session {
    fn dialog(&self) -> rfd::AsyncFileDialog {
        let filter = match self {
            Self::Aquaero(_, AquaeroFile::Preset(_)) => tr("aquaero fan preset"),
            Self::Aquaero(_, AquaeroFile::Target(_)) => tr("aquaero PID target"),
            Self::Quadro(_) => tr("QUADRO settings"),
            Self::D5(_) => tr("D5 NEXT settings"),
            Self::Farbwerk(_) => tr("farbwerk 360 settings"),
            Self::Xt(_) => tr("aquastream XT fan power"),
            Self::Meter(_) => tr("high flow NEXT settings and names"),
        };
        rfd::AsyncFileDialog::new().add_filter(filter, &["json"])
    }
}

async fn save_setup(
    controller: Weak<RefCell<Controller>>,
    session: Session,
    backup: Result<Vec<u8>, String>,
) {
    let bytes = match backup {
        Ok(bytes) => bytes,
        Err(message) => return report(&controller, &message),
    };
    let (title, prefix) = match session {
        Session::Aquaero(_, AquaeroFile::Preset(_)) => {
            (tr("Save aquaero Preset"), "aquaero-preset")
        }
        Session::Aquaero(_, AquaeroFile::Target(_)) => {
            (tr("Save aquaero Target"), "aquaero-target")
        }
        Session::Quadro(_) => (tr("Save QUADRO Settings"), "quadro"),
        Session::D5(_) => (tr("Save D5 NEXT Backup"), "d5next"),
        Session::Farbwerk(_) => (tr("Save farbwerk 360 Backup"), "farbwerk360"),
        Session::Xt(_) => (tr("Save aquastream XT Fan Power"), "aquastream-xt-fan"),
        Session::Meter(_) => (tr("Save high flow NEXT Backup"), "highflow"),
    };
    let chosen = session
        .dialog()
        .set_title(title)
        .set_file_name(format!(
            "{prefix}-{}.json",
            chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")
        ))
        .save_file()
        .await;
    let Some(file) = chosen else { return };
    match file.write(&bytes).await {
        Ok(()) => {
            if let Some(controller) = controller.upgrade() {
                let mut controller = controller.borrow_mut();
                match session {
                    Session::Aquaero(query, kind) => {
                        controller.aquaero_saved(query, kind, &file.file_name())
                    }
                    Session::Quadro(id) => controller.setup_backup_saved(id, &file.file_name()),
                    Session::D5(id) => controller.d5_backup_saved(id, &file.file_name()),
                    Session::Farbwerk(id) => {
                        controller.farbwerk_backup_saved(id, &file.file_name())
                    }
                    Session::Xt(id) => controller.xt_backup_saved(id, &file.file_name()),
                    Session::Meter(id) => controller.flow_backup_saved(id, &file.file_name()),
                }
            }
        }
        Err(error) => report(
            &controller,
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        ),
    }
}

async fn open_setup(controller: Weak<RefCell<Controller>>, session: Session) {
    let dialog = match session {
        Session::Quadro(_) => rfd::AsyncFileDialog::new()
            .add_filter(tr("QUADRO settings"), &["json", "xml"])
            .add_filter(tr("All files"), &["*"]),
        _ => session.dialog(),
    };
    let chosen = dialog
        .set_title(match session {
            Session::Aquaero(_, AquaeroFile::Preset(_)) => tr("Preview aquaero Preset"),
            Session::Aquaero(_, AquaeroFile::Target(_)) => tr("Preview aquaero Target"),
            Session::Quadro(_) => tr("Preview QUADRO Settings"),
            Session::D5(_) => tr("Preview D5 NEXT Backup"),
            Session::Farbwerk(_) => tr("Preview farbwerk 360 Backup"),
            Session::Xt(_) => tr("Preview aquastream XT Fan Power"),
            Session::Meter(_) => tr("Preview high flow NEXT Backup"),
        })
        .pick_file()
        .await;
    if let (Some(file), Some(controller)) = (chosen, controller.upgrade()) {
        let mut controller = controller.borrow_mut();
        let preview = match session {
            Session::Aquaero(id, kind) => controller.offer_aquaero_file(id, kind, file.path()),
            Session::Quadro(id) => controller.offer_setup_file(id, file.path()),
            Session::D5(id) => controller.offer_d5_file(id, file.path()),
            Session::Farbwerk(id) => controller.offer_farbwerk_file(id, file.path()),
            Session::Xt(id) => controller.offer_xt_file(id, file.path()),
            Session::Meter(id) => controller.offer_flow_file(id, file.path()),
        };
        if let Err(error) = preview {
            if matches!(session, Session::Quadro(_)) {
                controller.problem(&trf("Cannot preview this QUADRO backup. {0}", &[&error]));
            } else {
                controller.problem(&trf("Cannot import {0}: {1}", &[&file.file_name(), &error]));
            }
        }
    }
}

pub fn backup_file_name(made: chrono::NaiveDateTime) -> String {
    format!("octo_profile_{}.xml", made.format("%Y-%m-%d_%H-%M-%S"))
}

pub fn backup_of(controller: &Controller, title: &str, comment: &str) -> Option<Backup> {
    let (settings, names) = controller.shown()?;
    let device = controller.device()?;
    Some(Backup {
        serial: device.serial.clone(),
        firmware: device.firmware,
        time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        title: title.trim().to_string(),
        comment: comment.trim_end().to_string(),
        made_with: concat!("Coldplate;", env!("CARGO_PKG_VERSION")).to_string(),
        settings: settings.clone(),
        names: Some(names.clone()),
    })
}

async fn export(controller: Weak<RefCell<Controller>>, title: String, comment: String) {
    let backup = controller
        .upgrade()
        .and_then(|controller| backup_of(&controller.borrow(), &title, &comment));
    let Some(backup) = backup else {
        return;
    };
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Export Settings to File"))
        .set_file_name(backup_file_name(chrono::Local::now().naive_local()))
        .add_filter(tr(FILTER_NAME), FILTER_EXTENSIONS)
        .save_file()
        .await;
    let Some(file) = chosen else {
        return;
    };
    if let Err(error) = file.write(backup.to_xml().as_bytes()).await {
        report(
            &controller,
            &trf("Cannot write {0}: {1}", &[&file.file_name(), &error]),
        );
    }
}

async fn import(controller: Weak<RefCell<Controller>>, session: u64) {
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Import Settings From File"))
        .add_filter(tr(FILTER_NAME), FILTER_EXTENSIONS)
        .pick_file()
        .await;
    let Some(file) = chosen else {
        return;
    };
    let parsed = fs::read(file.path())
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            String::from_utf8(bytes)
                // i18n: what is wrong with a file, said after "Cannot import (its name):"
                .map_err(|_| tr("this file is not text"))
        })
        .and_then(|text| Backup::from_xml(&text).map_err(|error| error.to_string()));
    match parsed {
        Ok(backup) => {
            if let Some(controller) = controller.upgrade() {
                let mut controller = controller.borrow_mut();
                if controller.octo_file_session() == Some(session) {
                    controller.offer_import(backup);
                }
            }
        }
        Err(error) => report(
            &controller,
            // i18n: {0} is the name of a file, {1} what is wrong with it
            &trf("Cannot import {0}: {1}.", &[&file.file_name(), &error]),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::without_ground;

    #[test]
    fn a_picture_loses_its_ground_and_keeps_its_colours() {
        assert_eq!(without_ground(&[0, 0, 0, 255], &[255; 4])[3], 0);
        let solid = [10, 200, 30, 255];
        assert_eq!(without_ground(&solid, &solid), solid);
        // Half of (200, 100, 0) on black and on white.
        assert_eq!(
            without_ground(&[100, 50, 0, 255], &[227, 177, 127, 255]),
            [199, 100, 0, 128]
        );
    }
}
