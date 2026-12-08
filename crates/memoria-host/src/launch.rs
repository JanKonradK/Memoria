//! Starting a tracked game from its card.
//!
//! The window never supplies a path. It names a game; the only way a path
//! enters this file is the native file dialog the player operates. Targets
//! live beside the other per-PC files and stay out of state.json, so they
//! never reach a backup, a synced folder or a phone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::locks::Locked;
use crate::store;

/// A program, or a shortcut to one. Scripts and documents are not launch targets.
pub const LAUNCH_EXTENSIONS: [&str; 3] = ["exe", "lnk", "url"];
const MAX_TARGETS: usize = 200;

fn valid_id(game_id: &str) -> bool {
    !game_id.is_empty() && game_id.len() <= 160
}

pub fn valid_target(path: &Path) -> bool {
    path.as_os_str().len() <= 1024
        && path.is_absolute()
        && path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| LAUNCH_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Opens a file, program or link the way a double-click would, so a launcher
/// that needs elevation can ask for it. False when the shell refused.
#[cfg(windows)]
pub fn shell_open(target: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open"), wide(target));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

/// No shell to hand targets to: launching is a Windows feature for now.
#[cfg(not(windows))]
pub fn shell_open(_target: &str) -> bool {
    false
}

/// The per-PC launch targets, `launch-targets.json` in the data folder.
pub struct GameLaunch {
    file: PathBuf,
    targets: Mutex<BTreeMap<String, PathBuf>>,
}

impl GameLaunch {
    pub fn new(data: &Path) -> Self {
        let file = data.join("launch-targets.json");
        let mut targets = BTreeMap::new();
        if let Some(Value::Object(saved)) = store::read_json(&file) {
            for (game_id, path) in saved.into_iter().take(MAX_TARGETS) {
                if let Some(path) = path.as_str().map(PathBuf::from)
                    && valid_id(&game_id)
                    && valid_target(&path)
                {
                    targets.insert(game_id, path);
                }
            }
        }
        Self {
            file,
            targets: Mutex::new(targets),
        }
    }

    fn save(&self, targets: &BTreeMap<String, PathBuf>) -> Result<(), String> {
        let value: serde_json::Map<String, Value> = targets
            .iter()
            .map(|(id, path)| (id.clone(), json!(path.to_string_lossy())))
            .collect();
        store::write_json(&self.file, &Value::Object(value)).map_err(|e| e.to_string())
    }

    /// File names only. The card needs a label, not the layout of the player's disk.
    pub fn list(&self) -> Value {
        let targets = self.targets.locked();
        let names: serde_json::Map<String, Value> = targets
            .iter()
            .map(|(id, path)| (id.clone(), json!(file_name(path))))
            .collect();
        json!({ "targets": names })
    }

    /// Stores what the player picked. `None` means they cancelled.
    pub fn choose(&self, game_id: &str, picked: Option<PathBuf>) -> Result<Value, String> {
        if !valid_id(game_id) {
            return Err("Choose a game first.".into());
        }
        let Some(path) = picked else { return Ok(self.list()) };
        if !valid_target(&path) {
            return Err("Choose a program (.exe) or a shortcut (.lnk, .url).".into());
        }
        {
            let mut targets = self.targets.locked();
            if !targets.contains_key(game_id) && targets.len() >= MAX_TARGETS {
                return Err("Remove a launch target before adding another.".into());
            }
            targets.insert(game_id.to_string(), path);
            self.save(&targets)?;
        }
        Ok(self.list())
    }

    pub fn clear(&self, game_id: &str) -> Result<Value, String> {
        {
            let mut targets = self.targets.locked();
            if targets.remove(game_id).is_some() {
                self.save(&targets)?;
            }
        }
        Ok(self.list())
    }

    pub fn start(&self, game_id: &str) -> Result<Value, String> {
        let path = valid_id(game_id)
            .then(|| self.targets.locked().get(game_id).cloned())
            .flatten();
        let Some(path) = path else {
            return Err("Choose what starts this game first.".into());
        };
        if !path.exists() {
            return Err(format!("{} is no longer there. Choose it again.", file_name(&path)));
        }
        if !shell_open(&path.to_string_lossy()) {
            return Err(format!("Windows could not start {}.", file_name(&path)));
        }
        Ok(json!({ "started": file_name(&path) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const GAME: &str = r"C:\Games\Genshin\GenshinImpact.exe";
    #[cfg(not(windows))]
    const GAME: &str = "/games/Genshin/GenshinImpact.exe";

    #[test]
    fn keeps_only_program_targets() {
        let dir = crate::store::scratch("launch");
        let launch = GameLaunch::new(&dir);
        assert!(launch.choose("g", Some(PathBuf::from(r"C:\Games\notes.txt"))).is_err());
        assert!(launch.choose("g", Some(PathBuf::from(r"relative\Game.exe"))).is_err());
        assert!(launch.choose("", Some(PathBuf::from(GAME))).is_err());
        // Cancelling the dialog changes nothing.
        assert_eq!(launch.choose("g", None).unwrap()["targets"], json!({}));
        launch.choose("g", Some(PathBuf::from(GAME))).unwrap();
        assert_eq!(launch.list()["targets"]["g"], "GenshinImpact.exe");
        assert_eq!(GameLaunch::new(&dir).list()["targets"]["g"], "GenshinImpact.exe");
        assert!(launch.start("g").unwrap_err().contains("no longer there"));
        assert!(launch.start("other").unwrap_err().contains("Choose what starts"));
        launch.clear("g").unwrap();
        assert_eq!(launch.list()["targets"], json!({}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drops_saved_targets_that_are_not_programs() {
        let dir = crate::store::scratch("launch-saved");
        crate::store::write_json(
            &dir.join("launch-targets.json"),
            &json!({ "g": GAME, "bad": "relative.exe", "doc": "C:\\a.txt", "": GAME }),
        )
        .unwrap();
        assert_eq!(
            GameLaunch::new(&dir).list(),
            json!({ "targets": { "g": "GenshinImpact.exe" } })
        );
        assert!(valid_target(Path::new(GAME)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
