#![warn(clippy::unwrap_used, clippy::expect_used)]
#![deny(clippy::disallowed_methods)]

pub mod ampinel;
pub mod aquaero;
pub mod aquaero4;
pub mod aquastream;
pub mod aquastream_xt;
pub mod audio;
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
mod highflow;
pub mod highflow_next;
pub mod highflow_usb;
pub mod host;
pub mod hotkeys;
pub mod icons;
pub mod leakshield;
mod logread;
mod logwrite;
mod mail;
pub mod motion;
mod mqtt;
mod net;
pub mod notify;
mod nvidia;
pub mod play;
pub mod portal;
pub mod poweradjust3;
pub mod profiles;
pub mod quadro;
pub mod readings;
mod reviews;
pub mod server;
pub mod session;
pub mod sleep;
pub mod sounds;
pub mod state;
mod storage;
mod threads;
mod tray;
pub mod typed;
pub mod update;
mod usb_readings;
pub mod web;
mod wifi;

#[cfg(test)]
static PROGRAM_STARTS: std::sync::RwLock<()> = std::sync::RwLock::new(());

pub use coldplate_ipc::curve;
