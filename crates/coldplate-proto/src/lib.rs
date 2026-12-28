#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]

pub mod ampinel;
pub mod aquaero;
pub mod aquaero4;
pub mod aquastream;
pub mod aquastream_xt;
#[rustfmt::skip]
#[path = "generated/catalogue.rs"]
mod catalogue;
pub mod checksum;
pub mod d5next;
pub mod devices;
pub mod farbwerk360;
pub mod farbwerk_usb;
pub mod hid_descriptor;
pub mod highflow;
pub mod highflow_usb;
mod layout;
pub mod leakshield;
mod names;
pub mod octo;
pub mod poweradjust3;
pub mod quadro;
pub mod report;
pub mod versions;
