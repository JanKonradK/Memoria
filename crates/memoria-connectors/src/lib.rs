//! Memoria's windowless connectors: everything about HoYoLAB, SKPORT, wish history and screenshot
//! text that needs no window, no webview and no app handle.
//!
//! The crate is sans-IO. Request builders return a [`http::Request`]; parsers take the answer back;
//! the flows that chain several requests run over the host's [`http::Transport`]. Sign-ins come in
//! as typed values ([`account::Cookies`], [`skport::Secrets`]) from whatever window or browser the
//! platform signs in with, and secrets never reach `Debug` output.

pub mod account;
pub mod browser;
pub mod ds;
pub mod gacha;
pub mod hoyolab;
pub mod hoyolab_map;
pub mod http;
pub mod model;
pub mod observation;
pub mod ocr_image;
pub mod ocr_match;
pub mod presets;
pub mod skport;
pub mod skport_map;
