use coldplate_ipc::Request;
use coldplate_ipc::access::Refused;
use coldplate_ipc::i18n::{tr, trf};
use qrcodegen::{QrCode, QrCodeEcc};
use slint::{ComponentHandle as _, Image, Rgb8Pixel, SharedPixelBuffer, SharedString};

use super::{Awaiting, Controller};
use crate::firewall::{self, Firewall};

const QUIET: i32 = 4;
const DOT: i32 = 8;

#[derive(Default)]
pub struct WebShown {
    pub on: bool,
    pub addresses: Vec<String>,
    pub password: String,
    pub problem: Option<String>,
}

fn code_image(text: &str) -> Image {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else {
        return Image::default();
    };
    let side = (code.size() + 2 * QUIET) * DOT;
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(side as u32, side as u32);
    for (index, pixel) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (index as i32 % side, index as i32 / side);
        let dark = code.get_module(x / DOT - QUIET, y / DOT - QUIET);
        let shade = if dark { 0 } else { 255 };
        *pixel = Rgb8Pixel::new(shade, shade, shade);
    }
    Image::from_rgb8(pixels)
}

fn firewall_line(found: &Firewall, port: u16, home_assistant: bool) -> (String, bool) {
    match found {
        Firewall::Open => (String::new(), false),
        Firewall::Unknown => {
            // i18n: {0} is the number of a network port
            let line = trf(
                "A firewall on this computer has to let TCP port {0} in.",
                &[&port],
            );
            (line, false)
        }
        Firewall::Zone(zone) if home_assistant => {
            // i18n: {0} is the number of a network port, {1} the name of a zone of the firewall
            let line = trf(
                "The firewall does not let TCP port {0} in, so other devices in this network cannot reach Coldplate. Its zone is \u{201c}{1}\u{201d}.",
                &[&port, zone],
            );
            (line, true)
        }
        Firewall::Ufw if home_assistant => {
            // i18n: ufw is the name of a firewall; {0} is the number of a network port
            let line = trf(
                "The firewall (ufw) is on. If another device in this network cannot reach Coldplate, let TCP port {0} in.",
                &[&port],
            );
            (line, true)
        }
        Firewall::Zone(zone) => {
            // i18n: {0} is the number of a network port, {1} the name of a zone of the firewall
            let line = trf(
                "The firewall does not let TCP port {0} in, so a phone cannot open the page. Its zone is \u{201c}{1}\u{201d}.",
                &[&port, zone],
            );
            (line, true)
        }
        Firewall::Ufw => {
            // i18n: ufw is the name of a firewall; {0} is the number of a network port
            let line = trf(
                "The firewall (ufw) is on. If a phone cannot open the page, let TCP port {0} in.",
                &[&port],
            );
            (line, true)
        }
    }
}

fn show_firewall(play: &crate::Play<'_>, found: &Firewall, port: u16) {
    let (line, closed) = firewall_line(found, port, play.get_home_assistant_on());
    play.set_web_firewall(line.into());
    play.set_web_firewall_closed(closed);
}

impl Controller {
    pub(super) fn listener_on(&self) -> bool {
        self.play.web_shown.on || self.play.home_assistant.listening()
    }

    pub(super) fn look_at_firewall(&self, port: u16) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if !self.listener_on() {
            let play = window.global::<crate::Play>();
            play.set_web_firewall(SharedString::new());
            play.set_web_firewall_closed(false);
            play.set_web_firewall_note(SharedString::new());
            return;
        }
        let weak = window.as_weak();
        std::thread::spawn(move || {
            let found = firewall::look(port);
            let _ = weak.upgrade_in_event_loop(move |window| {
                let play = window.global::<crate::Play>();
                if play.get_web_port() == i32::from(port) {
                    show_firewall(&play, &found, port);
                }
            });
        });
    }

    pub(super) fn open_web_port(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<crate::Play>();
        let Ok(port) = u16::try_from(play.get_web_port()) else {
            return;
        };
        if play.get_web_firewall_opening() {
            return;
        }
        play.set_web_firewall_opening(true);
        play.set_web_firewall_note(SharedString::new());
        let weak = window.as_weak();
        std::thread::spawn(move || {
            let outcome = firewall::open(port);
            let found = firewall::look(port);
            let _ = weak.upgrade_in_event_loop(move |window| {
                let note = match outcome {
                    // i18n: {0} is the number of a network port
                    Ok(()) => trf("TCP port {0} is open in the firewall now.", &[&port]),
                    Err(Refused::NotAllowed) => {
                        tr("The password prompt was closed, or the password was refused. Nothing was changed.")
                    }
                    Err(Refused::NoPkexec) => {
                        // i18n: {0} is a command to type
                        trf(
                            "This system has no pkexec to ask for the password. Run this in a terminal: {0}",
                            &[&firewall::ufw_command(port)],
                        )
                    }
                    Err(Refused::Failed(said)) => {
                        // i18n: {0} is what the system said went wrong
                        trf("The port could not be opened: {0}", &[&said])
                    }
                };
                let play = window.global::<crate::Play>();
                play.set_web_firewall_opening(false);
                play.set_web_firewall_note(note.into());
                show_firewall(&play, &found, port);
            });
        });
    }

    pub(super) fn web_arrived(
        &mut self,
        on: bool,
        addresses: Vec<String>,
        password: String,
        problem: Option<String>,
    ) {
        self.play.web_shown = WebShown {
            on,
            addresses,
            password,
            problem,
        };
        self.refresh_web();
    }

    pub(super) fn new_web_password(&mut self) {
        self.send(Request::NewWebPassword, Awaiting::Play);
    }

    pub(super) fn refresh_web(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<crate::Play>();
        let web = self.play.service.web;
        let shown = &self.play.web_shown;
        let address = shown
            .addresses
            .first()
            .filter(|_| web.on)
            .map(|address| format!("http://{address}:{}", web.port))
            .unwrap_or_default();
        let code = if address.is_empty() || shown.password.is_empty() {
            Image::default()
        } else {
            code_image(&format!("{address}/#{}", shown.password))
        };
        let problem = shown
            .problem
            .as_ref()
            .filter(|_| web.on)
            .map(|problem| trf("The web page cannot be served: {0}", &[problem]));
        play.set_web_on(web.on);
        play.set_web_port(i32::from(web.port));
        play.set_web_address(address.into());
        play.set_web_password(shown.password.as_str().into());
        play.set_web_problem(problem.unwrap_or_default().into());
        play.set_web_code(code);
    }
}
