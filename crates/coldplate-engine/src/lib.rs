#![warn(clippy::unwrap_used, clippy::expect_used)]
#![deny(clippy::disallowed_methods)]

pub mod ampinel;
pub mod aquaero;
pub mod aquaero4;
pub mod aquastream;
pub mod aquastream_xt;
pub mod audio;
mod boards;
mod capture;
pub mod collector;
pub mod config;
pub mod crash;
pub mod d5next;
pub mod datalog;
pub mod desktop;
#[cfg(test)]
mod direct_writes;
pub mod effects;
pub mod events;
pub mod fan_undo;
pub mod fans;
mod farbwerk;
pub mod farbwerk360;
pub mod farbwerk_usb;
mod feature_status;
pub mod guard;
pub mod health;
mod highflow;
pub mod highflow_next;
pub mod highflow_usb;
pub mod host;
pub mod hotkeys;
pub mod icons;
pub mod inputs;
pub mod leakshield;
mod logread;
mod logwrite;
mod mail;
pub mod motion;
mod mqtt;
mod net;
pub use net::random_number;
pub mod notify;
mod nvidia;
pub mod play;
pub mod portal;
pub mod poweradjust3;
pub mod profiles;
pub mod quadro;
mod reading_ids;
pub mod readings;
mod reviews;
pub mod server;
pub mod session;
pub mod sleep;
pub mod sounds;
mod stamp;
pub mod state;
mod storage;
mod threads;
mod tray;
pub mod typed;
pub mod update;
pub mod usb_readings;
pub mod web;
mod wifi;

#[cfg(test)]
static PROGRAM_STARTS: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(test)]
fn start_while_no_lock_is_held(command: &mut std::process::Command) -> std::process::Child {
    loop {
        let started = PROGRAM_STARTS
            .try_write()
            .map(|_no_lock_is_held| command.spawn());
        if let Ok(started) = started {
            return started.unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

pub use coldplate_ipc::curve;
