use coldplate_ipc::Event;

use super::Session;
use crate::web::{ApiWanted, Followed};

impl Session {
    pub fn home_assistant_wanted(&self) -> ApiWanted {
        ApiWanted::default()
    }

    pub fn home_assistant_is(&mut self, _followed: &Followed) -> Vec<Event> {
        Vec::new()
    }
}
