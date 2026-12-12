#![warn(clippy::unwrap_used, clippy::expect_used)]
#![deny(clippy::disallowed_methods)]

pub mod aquaero;
pub mod audio;
pub mod config;
pub mod curve;
pub mod datalog;
pub mod desktop;
pub mod effects;
pub mod events;
pub mod fans;
pub mod guard;
pub mod host;
pub mod hotkeys;
pub mod icons;
mod logread;
mod logwrite;
mod mail;
mod mqtt;
mod net;
pub mod notify;
mod nvidia;
pub mod play;
pub mod portal;
pub mod profiles;
pub mod quadro;
pub mod readings;
pub mod server;
pub mod session;
pub mod sleep;
pub mod sounds;
pub mod state;
mod storage;
mod threads;
mod tray;
pub mod typed;
pub mod web;
mod wifi;
