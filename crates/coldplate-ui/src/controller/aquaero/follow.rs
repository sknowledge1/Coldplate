use coldplate_ipc::Request;
use slint::ComponentHandle;

use super::super::{Awaiting, Controller};
use crate::App;

impl Controller {
    pub(in crate::controller) fn aquaero_followed(&mut self, serial: Option<&str>) {
        if let Some(window) = self.window.upgrade() {
            window
                .global::<App>()
                .set_aquaero_followed(serial.unwrap_or_default().into());
        }
    }

    pub(in crate::controller) fn choose_aquaero(&mut self, serial: &str) {
        let replacing = self.play.service.aquaero.clone();
        self.send(
            Request::FollowAquaero {
                serial: serial.to_owned(),
                replacing,
            },
            Awaiting::Other,
        );
    }
}
