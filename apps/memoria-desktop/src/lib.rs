//! Memoria on Dioxus: the desktop shell (frameless window, tray, global
//! shortcut, snip overlay, WebView2 profile and CDP) around memoria-ui's five
//! places, over a backend built on the Rust core ([`backend`]).

pub mod assets;
pub mod backend;
pub mod env;
pub mod hotkey;
pub mod shell;
pub mod tray;
pub mod ui;
pub mod window;

use dioxus::prelude::LaunchBuilder;

/// Opens the main window and runs until the last window closes or Quit.
pub fn run() {
    let env = env::RuntimeEnv::from_env();
    let config = window::main_config(&env, shell::ShellState::default().close_to_tray);
    LaunchBuilder::desktop()
        .with_cfg(config)
        .with_context(env)
        .launch(ui::app::App);
}
