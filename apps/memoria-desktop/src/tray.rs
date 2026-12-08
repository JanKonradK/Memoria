//! The tray icon and its menu, through dioxus-desktop's own tray-icon/muda.
//! Ids are `shell::Command` ids; the two checks follow `ShellState`.

use dioxus::desktop::trayicon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use dioxus::desktop::trayicon::{DioxusTrayIcon, TrayIcon, TrayIconBuilder};

use crate::assets;
use crate::shell::{Command, ShellState};

/// The menu top to bottom; `None` is a separator. Memoria's order: open, the
/// capture, the switches, then quit on its own.
pub const LAYOUT: [Option<Command>; 7] = [
    Some(Command::ToggleWindow),
    Some(Command::OpenSnip),
    None,
    Some(Command::CloseToTray),
    Some(Command::Quiet),
    None,
    Some(Command::Quit),
];

pub fn is_check(command: Command) -> bool {
    matches!(command, Command::CloseToTray | Command::Quiet)
}

fn checked(command: Command, shell: &ShellState) -> bool {
    match command {
        Command::CloseToTray => shell.close_to_tray,
        Command::Quiet => shell.quiet,
        _ => false,
    }
}

/// Kept alive for the app's life: dropping it takes the icon off the tray.
pub struct Tray {
    _icon: TrayIcon,
    checks: Vec<(Command, CheckMenuItem)>,
}

impl Tray {
    /// Must run on the event loop's thread once it is up (a root component's first render).
    pub fn build(shell: &ShellState) -> Result<Self, String> {
        let mut checks = Vec::new();
        let mut items: Vec<Box<dyn IsMenuItem>> = Vec::new();
        for entry in LAYOUT {
            match entry {
                None => items.push(Box::new(PredefinedMenuItem::separator())),
                Some(command) if is_check(command) => {
                    let item =
                        CheckMenuItem::with_id(command.id(), command.label(), true, checked(command, shell), None);
                    checks.push((command, item.clone()));
                    items.push(Box::new(item));
                }
                Some(command) => items.push(Box::new(MenuItem::with_id(command.id(), command.label(), true, None))),
            }
        }
        let refs: Vec<&dyn IsMenuItem> = items.iter().map(|item| item.as_ref()).collect();
        let menu = Menu::with_items(&refs).map_err(|e| e.to_string())?;
        let mut builder = TrayIconBuilder::new()
            .with_id("memoria")
            .with_tooltip("Memoria")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false);
        if let Ok(icon) = dioxus::desktop::icon_from_memory::<DioxusTrayIcon>(assets::ICON) {
            builder = builder.with_icon(icon);
        }
        let icon = builder.build().map_err(|e| e.to_string())?;
        Ok(Self { _icon: icon, checks })
    }

    pub fn sync(&self, shell: &ShellState) {
        for (command, item) in &self.checks {
            item.set_checked(checked(*command, shell));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_the_menu_once_and_quit_stands_alone() {
        for command in Command::ALL {
            assert_eq!(
                LAYOUT.iter().filter(|entry| **entry == Some(command)).count(),
                1,
                "{command:?}"
            );
        }
        assert_eq!(LAYOUT.last(), Some(&Some(Command::Quit)));
        assert_eq!(LAYOUT[LAYOUT.len() - 2], None);
    }

    #[test]
    fn only_the_switches_are_checks_and_they_follow_the_state() {
        let checks: Vec<Command> = LAYOUT.iter().flatten().copied().filter(|c| is_check(*c)).collect();
        assert_eq!(checks, [Command::CloseToTray, Command::Quiet]);
        let mut shell = ShellState::default();
        assert!(checked(Command::CloseToTray, &shell) && !checked(Command::Quiet, &shell));
        shell.apply(Command::Quiet);
        shell.apply(Command::CloseToTray);
        assert!(!checked(Command::CloseToTray, &shell) && checked(Command::Quiet, &shell));
        assert!(!checked(Command::OpenSnip, &shell));
    }

    #[test]
    fn the_tray_icon_decodes_from_the_bundled_ico() {
        let icon = dioxus::desktop::icon_from_memory::<DioxusTrayIcon>(assets::ICON);
        assert!(icon.is_ok(), "{:?}", icon.err());
    }
}
