//! Updates from GitHub releases.
//!
//! The window asks; this module talks to GitHub, downloads the Windows zip,
//! checks it against the publisher-signed release manifest and unpacks it into
//! a pending folder. After the window has saved and closed, the new build's
//! own `Memoria.exe --apply-signed-update <root> <update dir> <pid>` copies it
//! over this install and reopens Memoria. That command line, the folder
//! layout and `trust.json` are unchanged from 0.9.x, so a 0.9.x install
//! upgrades to 1.0 and back the same way.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use memoria_sync::publisher;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::events::HostEvents;
use crate::locks::Locked;
use crate::store;

pub const REPO: &str = "JanKonradK/Memoria";
/// The first argument that turns `Memoria.exe` into the update helper.
pub const APPLY_FLAG: &str = "--apply-signed-update";
const ASSET_NAME: &str = "Memoria-win-x64.zip";
const MANIFEST_ASSET: &str = "release-manifest.json";
const MAX_DOWNLOAD_BYTES: u64 = 400 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 2_000_000;
/// Where download progress is reported, at most every 200 ms.
pub const PROGRESS_CHANNEL: &str = "memoria:update-progress";

fn releases_api() -> String {
    format!("https://api.github.com/repos/{REPO}/releases?per_page=30")
}

pub fn release_page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

/// The update folders inside the data folder.
pub struct Paths {
    pub update_dir: PathBuf,
    pub pending_dir: PathBuf,
    pub pending_manifest: PathBuf,
    pub last_check: PathBuf,
    /// The last accepted publication, so an older signed release is never installed.
    pub trust: PathBuf,
}

impl Paths {
    pub fn new(data: &Path) -> Self {
        let update_dir = data.join("updates");
        Self {
            pending_dir: update_dir.join("pending"),
            pending_manifest: update_dir.join("pending.json"),
            last_check: update_dir.join("last-check.json"),
            trust: update_dir.join("trust.json"),
            update_dir,
        }
    }
}

/// Whether these process arguments start the update helper.
pub fn is_apply_command(args: &[String]) -> bool {
    args.get(1).is_some_and(|arg| arg == APPLY_FLAG)
}

/// The record the packaging script writes at the install root. Its presence
/// is what marks a packaged install rather than a source checkout.
pub fn release_record(root: &Path) -> Option<Value> {
    store::read_json(&root.join("release.json"))
}

/// Versions restarted at 0.1.0 in November 2026, tagged with the bare number.
/// The earlier line was tagged `v2.0.0` to `v4.0.3`; its higher numbers are not updates.
pub fn is_current_line(tag: &str) -> bool {
    let mut parts = tag.split('.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit()))
    })
}

/// Compares `1.2.3` versions. A prerelease sorts below the same final release.
pub fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let parse = |value: &str| {
        let value = value.strip_prefix('v').unwrap_or(value);
        let (core, pre) = value.split_once('-').unwrap_or((value, ""));
        let parts: Vec<i64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        (parts, pre.to_string())
    };
    let (a, a_pre) = parse(left);
    let (b, b_pre) = parse(right);
    for index in 0..3 {
        let order = a
            .get(index)
            .copied()
            .unwrap_or(0)
            .cmp(&b.get(index).copied().unwrap_or(0));
        if order != Ordering::Equal {
            return order;
        }
    }
    match (a_pre.is_empty(), b_pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => a_pre.cmp(&b_pre),
    }
}

/// Checks a signed release manifest against the last accepted one.
fn verify_release(envelope: &Value, previous: Option<&Value>) -> Result<(Value, Value), String> {
    #[cfg(not(test))]
    let key = publisher::KEY.to_string();
    #[cfg(test)]
    let key = tests::test_key();
    publisher::verify_key(envelope, publisher::RELEASE, previous, &key)
}

/// Remembers a verified publication, so nothing older is accepted after it.
fn accept(paths: &Paths, stamp: &Value) -> Result<(), String> {
    store::write_json(&paths.trust, stamp).map_err(|e| e.to_string())
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("Memoria-updater (+https://github.com/{REPO})"))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())
}

fn read_release(release: &Value) -> Value {
    let tag = release["tag_name"].as_str().unwrap_or("").to_string();
    let assets: Vec<Value> = release["assets"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|asset| {
                    json!({
                        "name": asset["name"].as_str().unwrap_or(""),
                        "url": asset["browser_download_url"].as_str().unwrap_or(""),
                        "size": asset["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "version": tag.trim_start_matches('v'),
        "tag": tag,
        "name": release["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&tag),
        "notes": release["body"].as_str().unwrap_or(""),
        "url": release["html_url"].as_str().map(str::to_string).unwrap_or_else(release_page),
        "publishedAt": release["published_at"].clone(),
        "assets": assets,
    })
}

/// The newest final release, with the notes of every release newer than `since`.
/// A newer release must carry a manifest the publisher signed for exactly it.
pub async fn fetch_latest_release(since: Option<&str>, paths: &Paths) -> Result<Option<Value>, String> {
    fetch_releases(&releases_api(), since, paths).await
}

async fn fetch_releases(api: &str, since: Option<&str>, paths: &Paths) -> Result<Option<Value>, String> {
    let response = client()?
        .get(api)
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("GitHub could not be reached: {e}"))?;
    let status = response.status().as_u16();
    // Unauthenticated requests share 60 an hour per network address.
    if status == 403 || status == 429 {
        return Err("GitHub limits update checks. Try again in an hour.".into());
    }
    if !response.status().is_success() {
        return Err(format!("GitHub responded {status}"));
    }
    let body: Value = response.json().await.map_err(|e| e.to_string())?;
    let list = match body {
        Value::Array(items) => items,
        other => vec![other],
    };
    let mut releases: Vec<Value> = list
        .iter()
        .filter(|r| {
            !r["draft"].as_bool().unwrap_or(false)
                && !r["prerelease"].as_bool().unwrap_or(false)
                && is_current_line(r["tag_name"].as_str().unwrap_or(""))
        })
        .map(read_release)
        .collect();
    releases.sort_by(|a, b| compare_versions(b["version"].as_str().unwrap_or(""), a["version"].as_str().unwrap_or("")));
    let Some(latest) = releases.first().cloned() else {
        return Ok(None);
    };
    if since.is_some_and(|current| compare_versions(latest["version"].as_str().unwrap_or(""), current).is_gt()) {
        let manifest_url = latest["assets"]
            .as_array()
            .and_then(|assets| assets.iter().find(|a| a["name"] == MANIFEST_ASSET))
            .and_then(|a| a["url"].as_str())
            .ok_or("This release has no publisher signature.")?;
        let mut response = client()?.get(manifest_url).send().await.map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err("The signed release manifest could not be downloaded.".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            if bytes.len() + chunk.len() > MAX_MANIFEST_BYTES {
                return Err("The release manifest is too large.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let envelope = serde_json::from_slice(&bytes).map_err(|_| "The release manifest is invalid.")?;
        let previous = store::read_json(&paths.trust);
        let (manifest, stamp) = verify_release(&envelope, previous.as_ref())?;
        if manifest["version"] != latest["version"] || manifest["tag"] != latest["tag"] {
            return Err("The signed release does not match this version.".into());
        }
        accept(paths, &stamp)?;
    }
    let newer: Vec<&Value> = releases
        .iter()
        .filter(|r| since.is_none_or(|since| compare_versions(r["version"].as_str().unwrap_or(""), since).is_gt()))
        .collect();
    let changes: Vec<Value> = (if newer.is_empty() { vec![&latest] } else { newer })
        .into_iter()
        .map(|r| json!({ "version": r["version"], "notes": r["notes"], "publishedAt": r["publishedAt"] }))
        .collect();
    let mut latest = latest;
    latest["changes"] = Value::Array(changes);
    Ok(Some(latest))
}

/// The downloaded build waiting to be installed, if it is newer than this one.
pub fn staged_version(root: &Path, paths: &Paths) -> Option<String> {
    let record = release_record(root)?;
    let staged = store::read_json(&paths.pending_manifest)?;
    if !paths.pending_dir.exists() {
        return None;
    }
    // A build from the line before the restart, downloaded and never applied,
    // has a higher number but is older.
    if !is_current_line(staged["tag"].as_str()?) {
        return None;
    }
    let staged = staged["version"].as_str()?.to_string();
    compare_versions(&staged, record["version"].as_str()?)
        .is_gt()
        .then_some(staged)
}

fn clear_pending(paths: &Paths) {
    let _ = fs::remove_file(&paths.pending_manifest);
    let _ = fs::remove_dir_all(&paths.pending_dir);
}

/// Download progress as `memoria:update-progress` events `{ received, total }`,
/// at most every 200 ms, for [`stage_release`].
pub fn progress_events(events: impl HostEvents) -> impl Fn(u64, u64) + Send + Sync {
    let last = Mutex::new(None::<Instant>);
    move |received, total| {
        let mut last = last.locked();
        if last.is_none_or(|at| at.elapsed() >= Duration::from_millis(200)) {
            *last = Some(Instant::now());
            events.emit(PROGRESS_CHANNEL, json!({ "received": received, "total": total }));
        }
    }
}

async fn download(
    client: &reqwest::Client,
    url: &str,
    destination: &Path,
    max: u64,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<(), String> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("{url} responded {}", response.status().as_u16()));
    }
    let total = response.content_length().unwrap_or(0);
    if total > max {
        return Err("The download is larger than expected.".into());
    }
    let mut file = fs::File::create(destination).map_err(|e| e.to_string())?;
    let mut received = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|e| format!("Download failed: {e}"))? {
        received += chunk.len() as u64;
        if received > max {
            drop(file);
            let _ = fs::remove_file(destination);
            return Err("The download is larger than expected.".into());
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        progress(received, total);
    }
    Ok(())
}

fn sha256_file(file: &Path) -> Result<String, String> {
    Ok(hex::encode(Sha256::digest(fs::read(file).map_err(|e| e.to_string())?)))
}

/// Windows ships bsdtar as `tar`, which reads zip archives.
fn extract_zip(zip: &Path, destination: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(destination);
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    // Windows' own bsdtar by full path: a Git or MSYS tar earlier on PATH cannot read zips.
    let system_tar = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32").join("tar.exe"))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("tar"));
    let mut tar = Command::new(system_tar);
    tar.arg("-xf").arg(zip).arg("-C").arg(destination);
    hide_console(&mut tar);
    if tar.status().is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let quote = |p: &Path| crate::firewall::powershell_quote(&p.display().to_string());
    let mut shell = Command::new("powershell");
    shell.args(["-NoProfile", "-NonInteractive", "-Command"]).arg(format!(
        "Expand-Archive -LiteralPath {} -DestinationPath {} -Force",
        quote(zip),
        quote(destination)
    ));
    hide_console(&mut shell);
    if shell.status().is_ok_and(|s| s.success()) {
        Ok(())
    } else {
        Err("The downloaded update could not be unpacked.".into())
    }
}

/// Keeps a helper process from flashing a console window.
#[cfg(windows)]
pub fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_console(_command: &mut Command) {}

/// The zip holds one `Memoria/` folder. Staging needs what is inside it.
fn unwrap_single_root(directory: &Path) -> PathBuf {
    let entries: Vec<_> = fs::read_dir(directory)
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    if entries.len() == 1 && entries[0].path().is_dir() {
        entries[0].path()
    } else {
        directory.to_path_buf()
    }
}

/// Downloads, verifies and unpacks a release into the pending folder. Nothing in the install is touched.
pub async fn stage_release(
    root: &Path,
    paths: &Paths,
    release: &Value,
    progress: impl Fn(u64, u64) + Send + Sync,
) -> Result<Value, String> {
    refuse_elevated()?;
    let record = release_record(root).ok_or("This copy of Memoria runs from source. Pull the new version instead.")?;
    let version = release["version"].as_str().unwrap_or("").to_string();
    if compare_versions(&version, record["version"].as_str().unwrap_or("0")).is_le() {
        return Err("This version is already installed.".into());
    }
    if staged_version(root, paths).as_deref() == Some(version.as_str()) && validate_pending(root, paths).is_ok() {
        return Ok(json!({ "version": version }));
    }
    let asset = |name: &str| {
        release["assets"]
            .as_array()
            .and_then(|a| a.iter().find(|asset| asset["name"] == name))
            .and_then(|asset| asset["url"].as_str())
            .map(str::to_string)
    };
    let (Some(zip_url), Some(manifest_url)) = (asset(ASSET_NAME), asset(MANIFEST_ASSET)) else {
        return Err(format!("Release {version} has no signed Windows download."));
    };

    let work = paths.update_dir.join("download");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = async {
        let client = client()?;
        let zip = work.join(ASSET_NAME);
        download(&client, &zip_url, &zip, MAX_DOWNLOAD_BYTES, &progress).await?;
        let signed_file = work.join(MANIFEST_ASSET);
        download(
            &client,
            &manifest_url,
            &signed_file,
            MAX_MANIFEST_BYTES as u64,
            &|_, _| {},
        )
        .await?;
        let envelope = store::read_json(&signed_file).ok_or("The signed release manifest is invalid.")?;
        let previous = store::read_json(&paths.trust);
        let (manifest, stamp) = verify_release(&envelope, previous.as_ref())?;
        if manifest["version"] != version || manifest["tag"] != release["tag"] {
            return Err("The signed release does not match this version.".into());
        }
        if manifest["files"][ASSET_NAME].as_str() != Some(sha256_file(&zip)?.as_str()) {
            return Err("The signed update is damaged or modified. Try again.".into());
        }
        let unpacked = work.join("unpacked");
        extract_zip(&zip, &unpacked)?;
        let tree = unwrap_single_root(&unpacked);
        if !tree.join("release.json").exists() {
            return Err("The downloaded build has no release.json.".into());
        }
        drop(verify_tree(&tree, &manifest)?);
        clear_pending(paths);
        fs::create_dir_all(&paths.update_dir).map_err(|e| e.to_string())?;
        fs::rename(&tree, &paths.pending_dir).map_err(|e| e.to_string())?;
        let staged_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        store::write_json(
            &paths.pending_manifest,
            &json!({ "version": version, "tag": release["tag"], "stagedAt": staged_at, "signed": envelope }),
        )
        .map_err(|e| e.to_string())?;
        accept(paths, &stamp)?;
        Ok(json!({ "version": version }))
    }
    .await;
    let _ = fs::remove_dir_all(&work);
    result
}

/// What `/api/update` reports. The window drives updates, so the mode is always manual.
pub fn status(root: &Path, paths: &Paths) -> Value {
    let record = release_record(root);
    json!({
        "packaged": record.is_some(),
        "version": record.as_ref().and_then(|r| r["version"].as_str()),
        "channel": record.as_ref().and_then(|r| r["channel"].as_str()).unwrap_or("stable"),
        "mode": "manual",
        "pending": Value::Null,
        "lastChecked": store::read_json(&paths.last_check).and_then(|v| v["checkedAt"].as_str().map(str::to_string)),
        "releasePage": release_page(),
    })
}

/// `pending/Memoria.exe --apply-signed-update <root> <update dir> <pid>`, run
/// from the update folder: not the install folder, which Memoria usually runs
/// from, because a process whose working directory is inside it stops the
/// installer from moving it.
fn helper_command(root: &Path, paths: &Paths, pid: u32) -> Command {
    let mut command = Command::new(paths.pending_dir.join("Memoria.exe"));
    command
        .current_dir(&paths.update_dir)
        .arg(APPLY_FLAG)
        .arg(root)
        .arg(&paths.update_dir)
        .arg(pid.to_string());
    hide_console(&mut command);
    command
}

/// Waits for this process to exit, installs the staged build over this
/// install with its own installer, then reopens Memoria: the new build, or the
/// old one if the install failed and rolled back.
pub fn run_staged_installer(root: &Path, paths: &Paths) -> std::io::Result<()> {
    refuse_elevated().map_err(std::io::Error::other)?;
    let _locks = validate_pending(root, paths).map_err(std::io::Error::other)?;
    // Native helper: no editable command file runs after the app exits.
    helper_command(root, paths, std::process::id()).spawn().map(|_| ())
}

pub fn refuse_elevated() -> Result<(), String> {
    // Not in tests: CI's Windows runners are elevated, and the staging tests
    // would then exercise this refusal instead of the update itself.
    #[cfg(all(windows, not(test)))]
    // SAFETY: the token handle is opened, read into a correctly sized struct and closed here.
    unsafe {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err("Could not check update permissions.".into());
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        if ok == 0 || elevation.TokenIsElevated != 0 {
            return Err("Close Memoria and open it without administrator rights before updating.".into());
        }
    }
    Ok(())
}

/// Hold read-only handles on every signed source until the installer finishes.
/// Refuse extra files, links and junctions; these could inject installer code.
fn verify_tree(root: &Path, manifest: &Value) -> Result<Vec<fs::File>, String> {
    use std::io::Read;
    let expected = manifest["windows"]
        .as_object()
        .filter(|m| !m.is_empty())
        .ok_or("The signed Windows file list is missing.")?;
    fn walk(
        root: &Path,
        dir: &Path,
        expected: &serde_json::Map<String, Value>,
        locks: &mut Vec<fs::File>,
        directories: &mut Vec<fs::File>,
    ) -> Result<(), String> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Deny directory deletion/rename while any verified path is in use.
            directories.push(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .custom_flags(0x02000000)
                    .open(dir)
                    .map_err(|e| e.to_string())?,
            );
        }
        let metadata = fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("Update folders cannot contain links or junctions.".into());
            }
        }
        if metadata.file_type().is_symlink() {
            return Err("Update folders cannot contain links.".into());
        }
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let file = entry.map_err(|e| e.to_string())?.path();
            let meta = fs::symlink_metadata(&file).map_err(|e| e.to_string())?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err("Update files cannot contain links or junctions.".into());
                }
            }
            if meta.file_type().is_symlink() {
                return Err("Update files cannot contain links.".into());
            }
            if meta.is_dir() {
                walk(root, &file, expected, locks, directories)?;
                continue;
            }
            let name = file
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let digest = expected
                .get(&name)
                .and_then(Value::as_str)
                .ok_or("The staged update contains an unsigned file.")?;
            let mut options = fs::OpenOptions::new();
            options.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(1);
            }
            let mut handle = options.open(&file).map_err(|e| e.to_string())?;
            let mut bytes = Vec::new();
            handle.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if hex::encode(Sha256::digest(bytes)) != digest {
                return Err(format!("The staged update was modified: {name}. Download it again."));
            }
            locks.push(handle);
        }
        Ok(())
    }
    let mut locks = Vec::new();
    let mut directories = Vec::new();
    walk(root, root, expected, &mut locks, &mut directories)?;
    if locks.len() != expected.len() {
        return Err("The staged update is incomplete. Download it again.".into());
    }
    locks.extend(directories);
    Ok(locks)
}

/// Rechecks the staged build: signature, version and every file. The returned
/// handles keep the files from changing until they are dropped.
pub fn validate_pending(root: &Path, paths: &Paths) -> Result<(Vec<fs::File>, Value), String> {
    refuse_elevated()?;
    let pending = store::read_json(&paths.pending_manifest).ok_or("Download a signed update first.")?;
    let previous = store::read_json(&paths.trust);
    let (manifest, _) = verify_release(&pending["signed"], previous.as_ref())?;
    let current = release_record(root).ok_or("This install has no version record.")?;
    if !compare_versions(
        manifest["version"].as_str().unwrap_or(""),
        current["version"].as_str().unwrap_or("0"),
    )
    .is_gt()
    {
        return Err("This update is older than the installed version.".into());
    }
    Ok((verify_tree(&paths.pending_dir, &manifest)?, manifest))
}

/// The staged build's own installer, told to copy only the signed names.
fn install_command(root: &Path, paths: &Paths, names_file: &Path) -> Command {
    let mut installer = Command::new("powershell.exe");
    installer
        .current_dir(&paths.update_dir)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(paths.pending_dir.join("desktop/Install-Shortcut.ps1"))
        .arg("-InstallRoot")
        .arg(root)
        .arg("-NoShortcuts")
        .arg("-VerifiedFilesFile")
        .arg(names_file);
    hide_console(&mut installer);
    installer
}

/// The update helper: `args` is this process's command line,
/// `[exe, --apply-signed-update, root, update dir, pid]`.
pub fn apply_helper(args: &[String]) -> Result<(), String> {
    if args.len() != 5 || !is_apply_command(args) {
        return Err("Invalid update command.".into());
    }
    refuse_elevated()?;
    let root = PathBuf::from(&args[2]);
    let paths = Paths::new(Path::new(&args[3]).parent().ok_or("Invalid update directory.")?);
    // Builds up to 0.2.0 start this helper inside the install folder, which
    // would stop the installer from moving it. Step out before anything else.
    std::env::set_current_dir(&paths.update_dir).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    // SAFETY: the process handle is opened, waited on and closed here.
    unsafe {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };
        let pid = args[4].parse::<u32>().map_err(|_| "Invalid process.")?;
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            let result = WaitForSingleObject(process, 60_000);
            CloseHandle(process);
            if result != 0 {
                return Err("Memoria did not close in time.".into());
            }
        }
    }
    // Recheck AFTER waiting and keep locks until all source files have been copied.
    let (locks, manifest) = validate_pending(&root, &paths)?;
    // Copy only signed names, so a file inserted after verification is ignored.
    let names: Vec<&String> = manifest["windows"]
        .as_object()
        .ok_or("Missing file list.")?
        .keys()
        .collect();
    let names_file = paths.update_dir.join("install-files.json");
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut names_lock = options.open(&names_file).map_err(|e| e.to_string())?;
    names_lock
        .write_all(&serde_json::to_vec(&names).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    names_lock.flush().map_err(|e| e.to_string())?;
    let output = install_command(&root, &paths, &names_file)
        .output()
        .map_err(|e| e.to_string())?;
    drop(locks);
    drop(names_lock);
    // The installer runs after Memoria has closed, so its output is the only
    // record of what happened. Keep it beside the staged update.
    let log = paths.update_dir.join("install.log");
    let at = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let _ = fs::write(
        &log,
        format!(
            "at {at} (Unix seconds)\nexit {:?}\n{}\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    );
    if !output.status.success() {
        return Err(format!(
            "The signed update installer failed. Your data was kept. Details are in {}.",
            log.display()
        ));
    }
    clear_pending(&paths);
    Command::new(root.join("Memoria.exe"))
        .current_dir(&root)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use base64::Engine;
    use ed25519_dalek::{Signer, SigningKey};
    use std::cmp::Ordering;
    use std::sync::Arc;

    const SEQUENCE: u64 = 1_793_836_800_010;

    pub fn test_key() -> String {
        hex::encode(SigningKey::from_bytes(&[42; 32]).verifying_key().to_bytes())
    }

    /// A release manifest signed by the test publisher.
    pub fn signed(data: Value, sequence: u64) -> Value {
        let key = SigningKey::from_bytes(&[42; 32]);
        let bytes =
            serde_json::to_vec(&json!({ "context": publisher::RELEASE, "sequence": sequence, "data": data })).unwrap();
        json!({
            "payload": base64::engine::general_purpose::STANDARD.encode(&bytes),
            "signature": hex::encode(key.sign(&bytes).to_bytes()),
        })
    }

    /// Path, status and body of each served file.
    type Routes = Arc<Mutex<Vec<(String, u16, Vec<u8>)>>>;

    /// Serves fixed bodies by path; the bodies can change while it runs.
    async fn serve(routes: Routes) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = axum::Router::new().fallback(move |request: axum::extract::Request| {
            let routes = routes.clone();
            async move {
                let path = request.uri().path().to_string();
                let found = routes.locked().iter().find(|(p, _, _)| *p == path).cloned();
                match found {
                    Some((_, status, body)) => (axum::http::StatusCode::from_u16(status).unwrap(), body),
                    None => (axum::http::StatusCode::NOT_FOUND, Vec::new()),
                }
            }
        });
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        base
    }

    #[test]
    fn versions_compare_like_releases() {
        assert_eq!(compare_versions("3.2.0", "3.10.0"), Ordering::Less);
        assert_eq!(compare_versions("v3.2.1", "3.2.0"), Ordering::Greater);
        assert_eq!(compare_versions("3.2.0-beta.1", "3.2.0"), Ordering::Less);
        assert_eq!(compare_versions("3.2.0", "3.2"), Ordering::Equal);
        assert_eq!(compare_versions("1.0.0", "0.9.3"), Ordering::Greater);
        assert_eq!(compare_versions("1.0.0-rc.2", "1.0.0-rc.1"), Ordering::Greater);
    }

    #[test]
    fn only_the_restarted_line_counts() {
        assert!(is_current_line("0.1.0"));
        assert!(is_current_line("1.2.3-rc.1"));
        assert!(!is_current_line("v4.0.3"));
        assert!(!is_current_line("v0.1.0"));
        assert!(!is_current_line("0.1"));
    }

    #[test]
    fn release_shape_matches_the_app() {
        let release = read_release(&json!({
            "tag_name": "v3.3.0", "name": "", "body": "Notes", "html_url": "https://x",
            "published_at": "2026-11-01T00:00:00Z",
            "assets": [{ "name": "Memoria-win-x64.zip", "browser_download_url": "https://d", "size": 5 }]
        }));
        assert_eq!(release["version"], "3.3.0");
        assert_eq!(release["name"], "v3.3.0");
        assert_eq!(release["assets"][0]["url"], "https://d");
        assert_eq!(read_release(&json!({ "tag_name": "1.0.0" }))["url"], release_page());
    }

    #[test]
    fn the_apply_command_line_is_the_0_9_contract() {
        let data = Path::new("D:/data");
        let paths = Paths::new(data);
        assert_eq!(paths.trust, data.join("updates").join("trust.json"));
        let root = Path::new("C:/Memoria");
        let helper = helper_command(root, &paths, 4242);
        assert_eq!(helper.get_program(), paths.pending_dir.join("Memoria.exe").as_os_str());
        let args: Vec<_> = helper.get_args().collect();
        assert_eq!(
            args,
            [
                APPLY_FLAG.as_ref(),
                root.as_os_str(),
                paths.update_dir.as_os_str(),
                "4242".as_ref()
            ]
        );
        assert_eq!(helper.get_current_dir(), Some(paths.update_dir.as_path()));
        let argv: Vec<String> = ["Memoria.exe", APPLY_FLAG, "C:/Memoria", "D:/data/updates", "4242"]
            .map(String::from)
            .to_vec();
        assert!(is_apply_command(&argv));
        assert!(!is_apply_command(&argv[..1]));
        // Paths::new on the helper's parent finds the same folders.
        assert_eq!(
            Paths::new(Path::new(&argv[3]).parent().unwrap()).update_dir,
            Path::new("D:/data/updates")
        );
        assert_eq!(apply_helper(&argv[..4]).unwrap_err(), "Invalid update command.");
        let mut wrong = argv.clone();
        wrong[1] = "--other".into();
        assert_eq!(apply_helper(&wrong).unwrap_err(), "Invalid update command.");

        let names = paths.update_dir.join("install-files.json");
        let installer = install_command(root, &paths, &names);
        let args: Vec<String> = installer.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            args[..5],
            ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]
        );
        assert!(args[5].ends_with("Install-Shortcut.ps1"));
        assert_eq!(
            args[6..9],
            [
                "-InstallRoot".to_string(),
                root.display().to_string(),
                "-NoShortcuts".into()
            ]
        );
        assert_eq!(args[9], "-VerifiedFilesFile");
    }

    #[test]
    fn progress_is_reported_at_most_every_200_ms() {
        let (events, log) = crate::events::tests::recorder();
        let progress = progress_events(events);
        progress(1, 10);
        progress(2, 10);
        progress(3, 10);
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(
            log[0],
            (PROGRESS_CHANNEL.to_string(), json!({ "received": 1, "total": 10 }))
        );
    }

    #[test]
    fn status_reports_the_install_record() {
        let dir = crate::store::scratch("update-status");
        let paths = Paths::new(&dir);
        assert_eq!(status(&dir, &paths)["packaged"], false);
        fs::write(dir.join("release.json"), r#"{"version":"0.9.3","channel":"beta"}"#).unwrap();
        store::write_json(&paths.last_check, &json!({ "checkedAt": "2026-12-01" })).unwrap();
        let status = status(&dir, &paths);
        assert_eq!(status["version"], "0.9.3");
        assert_eq!(status["channel"], "beta");
        assert_eq!(status["mode"], "manual");
        assert_eq!(status["lastChecked"], "2026-12-01");
        assert!(staged_version(&dir, &paths).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn checks_releases_against_the_signed_manifest() {
        let dir = crate::store::scratch("update-check");
        let paths = Paths::new(&dir);
        let routes = Arc::new(Mutex::new(Vec::new()));
        let base = serve(routes.clone()).await;
        let release = |tag: &str, extra: Value| {
            let mut release = json!({
                "tag_name": tag, "name": tag, "body": format!("Notes {tag}"),
                "assets": [{ "name": MANIFEST_ASSET, "browser_download_url": format!("{base}/manifest-{tag}") }],
            });
            if let (Some(target), Some(extra)) = (release.as_object_mut(), extra.as_object()) {
                target.extend(extra.clone());
            }
            release
        };
        let list = json!([
            release("1.0.0", json!({})),
            release("0.9.4", json!({})),
            release("1.1.0", json!({ "draft": true })),
            release("1.2.0", json!({ "prerelease": true })),
            release("v4.0.3", json!({})),
        ]);
        let manifest = |version: &str, sequence| {
            serde_json::to_vec(&signed(json!({ "version": version, "tag": version }), sequence)).unwrap()
        };
        *routes.locked() = vec![
            ("/releases".into(), 200, serde_json::to_vec(&list).unwrap()),
            ("/manifest-1.0.0".into(), 200, manifest("1.0.0", SEQUENCE)),
        ];
        let api = format!("{base}/releases");
        let latest = fetch_releases(&api, Some("0.9.3"), &paths).await.unwrap().unwrap();
        assert_eq!(latest["version"], "1.0.0");
        let changes: Vec<&str> = latest["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["version"].as_str().unwrap())
            .collect();
        assert_eq!(changes, ["1.0.0", "0.9.4"]);
        assert_eq!(store::read_json(&paths.trust).unwrap()["sequence"], SEQUENCE);
        // Up to date: no manifest needed, the latest notes are still shown.
        let current = fetch_releases(&api, Some("1.0.0"), &paths).await.unwrap().unwrap();
        assert_eq!(current["changes"][0]["version"], "1.0.0");

        // A manifest for another version, an older publication, or none at all is refused.
        routes.locked()[1].2 = manifest("0.9.4", SEQUENCE + 1);
        let mismatch = fetch_releases(&api, Some("0.9.3"), &paths).await.unwrap_err();
        assert!(mismatch.contains("does not match"), "{mismatch}");
        routes.locked()[1].2 = manifest("1.0.0", SEQUENCE - 1);
        let replay = fetch_releases(&api, Some("0.9.3"), &paths).await.unwrap_err();
        assert!(replay.contains("older"), "{replay}");
        routes.locked()[1].1 = 404;
        let missing = fetch_releases(&api, Some("0.9.3"), &paths).await.unwrap_err();
        assert!(missing.contains("could not be downloaded"), "{missing}");
        routes.locked()[0].1 = 403;
        let limited = fetch_releases(&api, Some("0.9.3"), &paths).await.unwrap_err();
        assert!(limited.contains("limits"), "{limited}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Serves a release zip and its signed manifest from a scratch folder, then stages it.
    #[cfg(windows)]
    #[tokio::test]
    async fn stages_a_verified_release() {
        let dir = crate::store::scratch("update-stage");
        let (install, data, build) = (dir.join("install"), dir.join("data"), dir.join("build"));
        for folder in [&install, &data, &build.join("Memoria")] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(
            install.join("release.json"),
            r#"{"name":"Memoria","version":"0.9.3","runtime":"tauri"}"#,
        )
        .unwrap();
        fs::write(
            build.join("Memoria/release.json"),
            r#"{"name":"Memoria","version":"1.0.0","runtime":"dioxus"}"#,
        )
        .unwrap();
        fs::write(build.join("Memoria/Memoria.exe"), "new program").unwrap();
        let zip = dir.join(ASSET_NAME);
        let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe");
        assert!(
            Command::new(tar)
                .arg("-a")
                .arg("-cf")
                .arg(&zip)
                .arg("-C")
                .arg(&build)
                .arg("Memoria")
                .status()
                .unwrap()
                .success()
        );
        let digest = sha256_file(&zip).unwrap();
        let manifest_for = |digest: &str| {
            let windows = json!({
                "release.json": sha256_file(&build.join("Memoria/release.json")).unwrap(),
                "Memoria.exe": sha256_file(&build.join("Memoria/Memoria.exe")).unwrap(),
            });
            signed(
                json!({"version":"1.0.0", "tag":"1.0.0", "files":{ASSET_NAME:digest},"windows":windows}),
                SEQUENCE,
            )
        };
        let routes = Arc::new(Mutex::new(vec![
            ("/zip".to_string(), 200, fs::read(&zip).unwrap()),
            (
                "/sums".to_string(),
                200,
                serde_json::to_vec(&manifest_for(&"0".repeat(64))).unwrap(),
            ),
        ]));
        let base = serve(routes.clone()).await;
        let release = json!({
            "version": "1.0.0", "tag": "1.0.0",
            "assets": [
                { "name": ASSET_NAME, "url": format!("{base}/zip") },
                { "name": MANIFEST_ASSET, "url": format!("{base}/sums") },
            ],
        });
        let paths = Paths::new(&data);

        // A checksum that does not match stops before anything is unpacked.
        let damaged = stage_release(&install, &paths, &release, |_, _| {}).await.unwrap_err();
        assert!(damaged.contains("damaged"), "{damaged}");
        assert_eq!(staged_version(&install, &paths), None);

        routes.locked()[1].2 = serde_json::to_vec(&manifest_for(&digest)).unwrap();
        let progress = std::sync::atomic::AtomicU64::new(0);
        stage_release(&install, &paths, &release, |received, _| {
            progress.store(received, std::sync::atomic::Ordering::Relaxed)
        })
        .await
        .unwrap();
        assert!(progress.into_inner() > 0);
        assert_eq!(staged_version(&install, &paths).as_deref(), Some("1.0.0"));
        assert_eq!(
            fs::read_to_string(paths.pending_dir.join("Memoria.exe")).unwrap(),
            "new program"
        );
        assert!(!paths.update_dir.join("download").exists());
        assert_eq!(store::read_json(&paths.trust).unwrap()["sequence"], SEQUENCE);
        // Staging the same version again reuses the verified build.
        stage_release(&install, &paths, &release, |_, _| {}).await.unwrap();
        let (_locks, manifest) = validate_pending(&install, &paths).unwrap();
        drop(_locks);
        // The later installer check rejects modified, extra and missing files.
        fs::write(paths.pending_dir.join("Memoria.exe"), "tampered").unwrap();
        assert!(
            verify_tree(&paths.pending_dir, &manifest)
                .unwrap_err()
                .contains("modified")
        );
        fs::write(paths.pending_dir.join("Memoria.exe"), "new program").unwrap();
        fs::write(paths.pending_dir.join("injected.ps1"), "evil").unwrap();
        assert!(
            verify_tree(&paths.pending_dir, &manifest)
                .unwrap_err()
                .contains("unsigned")
        );
        fs::remove_file(paths.pending_dir.join("injected.ps1")).unwrap();
        fs::remove_file(paths.pending_dir.join("Memoria.exe")).unwrap();
        assert!(
            verify_tree(&paths.pending_dir, &manifest)
                .unwrap_err()
                .contains("incomplete")
        );
        // An installed version at or above the release refuses it.
        fs::write(install.join("release.json"), r#"{"version":"1.0.0"}"#).unwrap();
        let installed = stage_release(&install, &paths, &release, |_, _| {}).await.unwrap_err();
        assert!(installed.contains("already installed"));
        let _ = fs::remove_dir_all(&dir);
    }
}
