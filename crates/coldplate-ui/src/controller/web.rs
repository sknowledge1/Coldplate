use coldplate_ipc::Request;
use coldplate_ipc::i18n::trf;
use qrcodegen::{QrCode, QrCodeEcc};
use slint::{ComponentHandle as _, Image, Rgb8Pixel, SharedPixelBuffer};

use super::{Awaiting, Controller};

const QUIET: i32 = 4;
const DOT: i32 = 8;

#[derive(Default)]
pub struct WebShown {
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

impl Controller {
    pub(super) fn web_arrived(
        &mut self,
        addresses: Vec<String>,
        password: String,
        problem: Option<String>,
    ) {
        self.play.web_shown = WebShown {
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
