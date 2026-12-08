//! Where Memoria keeps its files, and the careful reads and writes they need.
//!
//! The data folder is `%APPDATA%\memoria` (`~/.config/memoria` elsewhere),
//! shared with 0.9.x, which reads and writes the same names:
//!
//! | File                        | Owner                                   |
//! |-----------------------------|-----------------------------------------|
//! | `state.json`, `history.json`| the data service (merge, local undo)    |
//! | `devices.json`              | Wi-Fi sync ([`DevicesFile`])            |
//! | `desktop-reminders.json`    | reminders already shown                 |
//! | `launch-targets.json`       | per-PC game launch targets              |
//! | `updates/`                  | staged updates and `trust.json`         |

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use memoria_sync::{DeviceVault, StatusError};

use crate::dpapi::SecretBackend;

pub use memoria_sync::crypto::secret_equals;

/// The data folder, `%APPDATA%\memoria`. Never inside the install folder.
pub fn data_dir() -> PathBuf {
    let root = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    root.join("memoria")
}

/// Earlier names of the app kept their data beside it. A rename that ignored
/// them would look exactly like a first run while the real data sat one folder away.
pub fn migrate_legacy_data(data: &Path) -> io::Result<()> {
    let Some(root) = data.parent() else { return Ok(()) };
    for legacy in [root.join("void"), root.join("technogg")] {
        if !legacy.exists() {
            continue;
        }
        if !data.exists() {
            return fs::rename(&legacy, data);
        }
        let legacy_state = legacy.join("state.json");
        let state = data.join("state.json");
        if !legacy_state.exists() || state.exists() {
            continue;
        }
        let bytes = fs::read(&legacy_state)?;
        fs::write(&state, &bytes)?;
        if fs::read(&state)? != bytes {
            return Err(io::Error::other("Memoria could not verify the migrated state file."));
        }
        return Ok(());
    }
    Ok(())
}

/// The largest data file read in normal use. The state is held to 8 MB and
/// history.json to about 4 MB, so anything bigger is damaged or foreign.
pub const MAX_RAW_BYTES: u64 = 10_000_000;
/// How large a state.json from before history.json may be. Those versions kept
/// up to 16 MB of local history inside the state; reading it once lets the next
/// save split it into a small state.json and a bounded history.json.
pub const MAX_LEGACY_STATE_BYTES: u64 = 32_000_000;

/// A data file's text, or None when there is none yet.
pub fn read_raw(file: &Path) -> Result<Option<String>, StatusError> {
    read_limited(file, MAX_RAW_BYTES)
}

/// state.json's text, or None when there is none yet. Allows the larger size
/// of a legacy file that still carries its history, so it recovers instead of
/// refusing every sync; the history is stripped before anything uses it.
pub fn read_raw_state(file: &Path) -> Result<Option<String>, StatusError> {
    read_limited(file, MAX_LEGACY_STATE_BYTES)
}

fn read_limited(file: &Path, limit: u64) -> Result<Option<String>, StatusError> {
    let unreadable = || {
        StatusError::new(
            500,
            "The local state file could not be read. Restore a valid backup before syncing.",
        )
    };
    match fs::metadata(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unreadable()),
        Ok(meta) if meta.len() > limit => return Err(unreadable()),
        Ok(_) => {}
    }
    fs::read_to_string(file).map(Some).map_err(|_| unreadable())
}

/// Write beside the file, then rename over it, so a crash never leaves half a file.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = file.with_extension(format!(
        "{}tmp",
        file.extension()
            .map(|ext| format!("{}.", ext.to_string_lossy()))
            .unwrap_or_default()
    ));
    fs::write(&temporary, bytes)?;
    // Antivirus and the search indexer briefly hold the target on Windows.
    let mut attempt = 0;
    loop {
        match fs::rename(&temporary, file) {
            Ok(()) => return Ok(()),
            Err(error) if attempt >= 4 => return Err(error),
            Err(_) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// How many set-aside copies of one file are kept.
pub const KEEP_SET_ASIDE: usize = 5;

/// Moves a damaged `file` aside as `<stem>-<label>-<ms>-<random>.<ext>` beside
/// it, so it is never written over, and removes all but the newest `keep` such
/// copies so the folder never fills up. None when there is no file.
pub fn set_aside(file: &Path, label: &str, keep: usize) -> io::Result<Option<PathBuf>> {
    if !file.exists() {
        return Ok(None);
    }
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = file
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut suffix = [0u8; 4];
    rand::fill(&mut suffix);
    let prefix = format!("{stem}-{label}-");
    let backup = file.with_file_name(format!("{prefix}{now}-{}{ext}", hex::encode(suffix)));
    fs::rename(file, &backup)?;
    let dir = file.parent().unwrap_or(Path::new("."));
    let mut copies: Vec<(u128, PathBuf)> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let at = name
                .strip_prefix(&prefix)?
                .strip_suffix(&ext)?
                .split('-')
                .next()?
                .parse()
                .ok()?;
            Some((at, entry.path()))
        })
        .collect();
    copies.sort();
    let extra = copies.len().saturating_sub(keep.max(1));
    for (_, old) in copies.into_iter().take(extra) {
        let _ = fs::remove_file(old);
    }
    Ok(Some(backup))
}

/// Announces outside changes to the state file (a folder sync tool, or a
/// person restoring a backup) through `changes`. Event-based: nothing polls.
/// The watcher stops when the returned value is dropped.
pub fn watch_state_file(
    data: &Path,
    changes: tokio::sync::broadcast::Sender<()>,
) -> Option<notify::RecommendedWatcher> {
    use notify::{RecursiveMode, Watcher};
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // The write is a rename onto state.json, so watch the folder and match the name.
        if let Ok(event) = event
            && event
                .paths
                .iter()
                .any(|p| p.file_name().is_some_and(|n| n == "state.json"))
        {
            let _ = changes.send(());
        }
    })
    .ok()?;
    watcher.watch(data, RecursiveMode::NonRecursive).ok()?;
    Some(watcher)
}

/// A JSON file of settings, or None when it is missing or unreadable.
pub fn read_json(file: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

pub fn write_json(file: &Path, value: &serde_json::Value) -> io::Result<()> {
    write_atomic(file, serde_json::to_string_pretty(value).unwrap_or_default().as_bytes())
}

/// 32 random bytes as base64url: 43 characters, the token shape the app and phone accept.
pub fn new_token() -> String {
    use base64::Engine;
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// `devices.json` in the data folder, its private key sealed by `secrets`:
/// what Wi-Fi sync saves its phone connections in.
pub struct DevicesFile {
    file: PathBuf,
    secrets: Arc<dyn SecretBackend>,
}

impl DevicesFile {
    pub fn new(data: &Path, secrets: Arc<dyn SecretBackend>) -> Self {
        Self {
            file: data.join("devices.json"),
            secrets,
        }
    }
}

impl DeviceVault for DevicesFile {
    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        match fs::read(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            other => other.map(Some),
        }
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        write_atomic(&self.file, bytes)
    }

    /// `devices-unreadable-<ms>-<random>.json`, as 0.9.x names it.
    fn set_aside(&self) -> io::Result<()> {
        set_aside(&self.file, "unreadable", KEEP_SET_ASIDE).map(|_| ())
    }

    fn protect(&self, secret: &[u8]) -> Option<Vec<u8>> {
        self.secrets.protect(secret).ok()
    }

    fn unprotect(&self, blob: &[u8]) -> Option<Vec<u8>> {
        self.secrets.unprotect(blob).ok()
    }

    fn allows_plaintext(&self) -> bool {
        self.secrets.allows_plaintext()
    }
}

#[cfg(test)]
pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("memoria-host-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dpapi::Plaintext;

    fn is_token(value: &str) -> bool {
        value.len() == 43
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }

    #[test]
    fn tokens_have_the_accepted_shape() {
        let token = new_token();
        assert!(is_token(&token));
        assert!(!is_token("short"));
        assert!(secret_equals(&token, &token.clone()));
        assert!(!secret_equals(&token, &new_token()));
    }

    #[test]
    fn atomic_writes_replace_the_file() {
        let dir = scratch("store");
        let file = dir.join("state.json");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert!(!dir.join("state.json.tmp").exists());
        assert_eq!(read_raw(&dir.join("missing.json")).unwrap(), None);
        // A file with no extension gets a plain .tmp beside it, and nested folders are made.
        write_atomic(&dir.join("a/b/notes"), b"x").unwrap();
        assert!(!dir.join("a/b/notes.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_state_reads_allow_a_legacy_sized_file() {
        let dir = scratch("store-size");
        let file = dir.join("state.json");
        write_atomic(&file, &vec![b' '; (MAX_RAW_BYTES + 1) as usize]).unwrap();
        let error = read_raw(&file).unwrap_err();
        assert_eq!(error.status, 500);
        assert_eq!(read_raw_state(&file).unwrap().unwrap().len() as u64, MAX_RAW_BYTES + 1);
        write_atomic(&file, &vec![b' '; (MAX_LEGACY_STATE_BYTES + 1) as usize]).unwrap();
        assert!(read_raw_state(&file).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_files_round_trip_and_tolerate_damage() {
        let dir = scratch("store-json");
        let file = dir.join("prefs.json");
        write_json(&file, &serde_json::json!({ "zoom": 1.25 })).unwrap();
        assert_eq!(read_json(&file).unwrap()["zoom"], 1.25);
        fs::write(&file, "{broken").unwrap();
        assert!(read_json(&file).is_none());
        assert!(read_json(&dir.join("missing.json")).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_aside_keeps_the_newest_copies_only() {
        let dir = scratch("store-aside");
        let file = dir.join("devices.json");
        assert!(set_aside(&file, "unreadable", 2).unwrap().is_none());
        // Copies 0.9.x left behind count too, oldest first.
        for at in ["1000-aaaaaaaa", "2000-bbbbbbbb"] {
            fs::write(dir.join(format!("devices-unreadable-{at}.json")), "old").unwrap();
        }
        fs::write(dir.join("devices-unreadable-notes.txt"), "unrelated").unwrap();
        fs::write(&file, "{broken").unwrap();
        let moved = set_aside(&file, "unreadable", 2).unwrap().unwrap();
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(&moved).unwrap(), "{broken");
        let name = moved.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("devices-unreadable-") && name.ends_with(".json"),
            "{name}"
        );
        let mut left: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 3);
        assert!(!left.contains(&"devices-unreadable-1000-aaaaaaaa.json".to_string()));
        assert!(left.contains(&"devices-unreadable-2000-bbbbbbbb.json".to_string()));
        assert!(left.contains(&"devices-unreadable-notes.txt".to_string()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_a_legacy_folder_once() {
        let root = scratch("store-legacy");
        let data = root.join("memoria");
        fs::create_dir_all(root.join("void")).unwrap();
        fs::write(root.join("void/state.json"), "{\"v\":1}").unwrap();
        migrate_legacy_data(&data).unwrap();
        assert_eq!(fs::read_to_string(data.join("state.json")).unwrap(), "{\"v\":1}");
        assert!(!root.join("void").exists());
        // A second legacy folder never overwrites the state that is there now.
        fs::create_dir_all(root.join("technogg")).unwrap();
        fs::write(root.join("technogg/state.json"), "{\"v\":0}").unwrap();
        migrate_legacy_data(&data).unwrap();
        assert_eq!(fs::read_to_string(data.join("state.json")).unwrap(), "{\"v\":1}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn watches_the_state_file_for_outside_changes() {
        let dir = scratch("store-watch");
        let (changes, mut heard) = tokio::sync::broadcast::channel(8);
        let _watcher = watch_state_file(&dir, changes).unwrap();
        write_atomic(&dir.join("other.json"), b"{}").unwrap();
        write_atomic(&dir.join("state.json"), b"{}").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while heard.try_recv().is_err() {
            assert!(std::time::Instant::now() < deadline, "no change heard");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(_watcher);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn devices_file_reads_writes_and_sets_aside() {
        let dir = scratch("store-devices");
        let devices = DevicesFile::new(&dir, Arc::new(Plaintext));
        assert!(devices.read().unwrap().is_none());
        devices.write(b"{}").unwrap();
        assert_eq!(devices.read().unwrap().unwrap(), b"{}");
        assert!(devices.allows_plaintext());
        assert!(devices.protect(b"key").is_none());
        devices.set_aside().unwrap();
        assert!(devices.read().unwrap().is_none());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Wi-Fi sync over the real devices.json and DPAPI, as 0.9.x stores them.
    #[cfg(windows)]
    #[tokio::test]
    async fn wifi_sync_keeps_its_key_sealed_with_dpapi_on_disk() {
        use crate::dpapi::{Dpapi, SecretBackend};
        use base64::Engine;
        use memoria_sync::{BoxFuture, Lan, SyncStore};

        struct NoStore;
        impl SyncStore for NoStore {
            fn read(&self) -> BoxFuture<'_, Result<String, StatusError>> {
                Box::pin(async { Ok("{}".into()) })
            }
            fn merge(&self, _: String, _: Box<dyn Fn() -> bool + Send>) -> BoxFuture<'_, Result<String, StatusError>> {
                Box::pin(async { Ok("{}".into()) })
            }
        }

        let dir = scratch("store-dpapi");
        let open = || Lan::new(Arc::new(DevicesFile::new(&dir, Arc::new(Dpapi))), Arc::new(NoStore), 0);
        let lan = open();
        let started = lan.control(&serde_json::json!({ "action": "start" })).await.unwrap();
        lan.control(&serde_json::json!({ "action": "stop" })).await.unwrap();
        let saved = read_json(&dir.join("devices.json")).unwrap();
        assert!(saved.get("secret").is_none());
        let blob = base64::engine::general_purpose::STANDARD
            .decode(saved["protectedSecret"].as_str().unwrap())
            .unwrap();
        let secret = String::from_utf8(Dpapi.unprotect(&blob).unwrap()).unwrap();
        assert_eq!(secret.len(), 64);
        assert!(!fs::read_to_string(dir.join("devices.json")).unwrap().contains(&secret));
        // The next start reads the same key back: the fingerprint phones pinned stays put.
        assert_eq!(open().status()["fingerprint"], started["fingerprint"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
