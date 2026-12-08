//! What the process reads from its environment, as the Tauri shell does
//! (desktop/tauri/src/main.rs): `MEMORIA_INSTANCE` runs a side-by-side copy on
//! its own WebView2 profile, and only such a copy opens a DevTools (CDP) port,
//! named by `MEMORIA_CDP_PORT` or check-native's `MEMORIA_DEBUG_PORT`.

use std::path::{Path, PathBuf};

/// Windows 11's thin overlay scrollbars, minus Edge's own pop-ups. Passing any
/// arguments replaces wry's defaults, so its `--disable-features` is repeated.
pub const BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --enable-features=FluentOverlayScrollbar";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeEnv {
    /// A check run's name: ASCII letters and digits, at most 32.
    pub instance: Option<String>,
    /// The DevTools port, honoured only for a named instance.
    pub cdp_port: Option<u16>,
    /// The global shortcut asked for, before any fallback.
    pub shortcut: Option<String>,
}

impl RuntimeEnv {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let instance = get("MEMORIA_INSTANCE")
            .filter(|name| !name.is_empty() && name.len() <= 32 && name.bytes().all(|b| b.is_ascii_alphanumeric()));
        // A real profile never listens: any local program could drive it.
        let cdp_port = instance.as_ref().and_then(|_| {
            get("MEMORIA_CDP_PORT")
                .or_else(|| get("MEMORIA_DEBUG_PORT"))
                .and_then(|port| port.trim().parse::<u16>().ok())
                .filter(|port| *port > 0)
        });
        let shortcut = get("MEMORIA_SNIP_SHORTCUT").filter(|spec| !spec.trim().is_empty());
        Self {
            instance,
            cdp_port,
            shortcut,
        }
    }

    /// Every webview on one profile must pass the same arguments, or WebView2
    /// refuses to create the second one.
    pub fn browser_args(&self) -> String {
        match self.cdp_port {
            Some(port) => format!("{BROWSER_ARGS} --remote-debugging-port={port}"),
            None => BROWSER_ARGS.to_string(),
        }
    }

    /// This copy's folder: `Memoria/dioxus`, or one per named instance.
    fn base_dir(&self, local_app_data: &Path) -> PathBuf {
        let base = local_app_data.join("Memoria").join("dioxus");
        match &self.instance {
            Some(name) => base.join("instances").join(name),
            None => base,
        }
    }

    /// Never the Tauri app's `%APPDATA%\memoria\webview`: a running copy there
    /// holds that profile with its own arguments.
    pub fn webview_dir(&self, local_app_data: &Path) -> PathBuf {
        self.base_dir(local_app_data).join("webview")
    }

    /// Where this copy keeps its document and preferences, beside its profile
    /// and never in 0.9.x's `%APPDATA%\memoria`.
    pub fn data_dir(&self, local_app_data: &Path) -> PathBuf {
        self.base_dir(local_app_data).join("data")
    }

    /// The 0.9.x document a first run copies from. A named instance starts
    /// empty, so a check run never reads the player's data.
    pub fn seed_file(&self) -> Option<PathBuf> {
        self.instance
            .is_none()
            .then(|| memoria_host::store::data_dir().join("state.json"))
    }

    /// `%LOCALAPPDATA%` on Windows, the platform's data folder elsewhere.
    pub fn local_app_data() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_DATA_HOME"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share")))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn default_webview_dir(&self) -> PathBuf {
        self.webview_dir(&Self::local_app_data())
    }

    pub fn default_data_dir(&self) -> PathBuf {
        self.data_dir(&Self::local_app_data())
    }

    pub fn title(&self) -> String {
        match &self.instance {
            Some(name) => format!("Memoria ({name})"),
            None => "Memoria".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> RuntimeEnv {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        RuntimeEnv::from_lookup(|key| map.get(key).cloned())
    }

    #[test]
    fn cdp_needs_a_named_instance() {
        assert_eq!(env(&[("MEMORIA_CDP_PORT", "9333")]).cdp_port, None);
        let check = env(&[("MEMORIA_INSTANCE", "nativecheck"), ("MEMORIA_CDP_PORT", "9333")]);
        assert_eq!(check.cdp_port, Some(9333));
        assert!(check.browser_args().ends_with(" --remote-debugging-port=9333"));
        assert!(check.browser_args().starts_with(BROWSER_ARGS));
    }

    #[test]
    fn check_native_port_name_is_accepted() {
        let check = env(&[("MEMORIA_INSTANCE", "a1"), ("MEMORIA_DEBUG_PORT", "9222")]);
        assert_eq!(check.cdp_port, Some(9222));
        let both = env(&[
            ("MEMORIA_INSTANCE", "a1"),
            ("MEMORIA_CDP_PORT", "1"),
            ("MEMORIA_DEBUG_PORT", "2"),
        ]);
        assert_eq!(both.cdp_port, Some(1));
        for bad in ["0", "70000", "x", ""] {
            assert_eq!(
                env(&[("MEMORIA_INSTANCE", "a1"), ("MEMORIA_CDP_PORT", bad)]).cdp_port,
                None,
                "{bad}"
            );
        }
    }

    #[test]
    fn instance_names_are_checked_like_tauri() {
        assert_eq!(
            env(&[("MEMORIA_INSTANCE", "spike2")]).instance.as_deref(),
            Some("spike2")
        );
        for bad in ["", "has space", "../x", "dash-ed", &"a".repeat(33)] {
            assert_eq!(env(&[("MEMORIA_INSTANCE", bad)]).instance, None, "{bad}");
        }
    }

    #[test]
    fn profiles_are_split_per_instance_and_never_the_tauri_one() {
        let root = Path::new("C:/Local");
        let main = env(&[]).webview_dir(root);
        let check = env(&[("MEMORIA_INSTANCE", "nativecheck")]).webview_dir(root);
        assert_eq!(main, root.join("Memoria").join("dioxus").join("webview"));
        assert_eq!(check, root.join("Memoria/dioxus/instances/nativecheck/webview"));
        assert_ne!(main, check);
        assert!(!main.to_string_lossy().to_lowercase().contains("roaming"));
    }

    #[test]
    fn data_sits_beside_the_profile_and_only_the_main_copy_seeds() {
        let root = Path::new("C:/Local");
        let main = env(&[]);
        let check = env(&[("MEMORIA_INSTANCE", "nativecheck")]);
        assert_eq!(main.data_dir(root), root.join("Memoria/dioxus/data"));
        assert_eq!(
            check.data_dir(root),
            root.join("Memoria/dioxus/instances/nativecheck/data")
        );
        assert!(
            main.seed_file()
                .is_some_and(|file| file.ends_with("memoria/state.json"))
        );
        assert_eq!(check.seed_file(), None, "a check run never reads the player's data");
    }

    #[test]
    fn titles_name_the_instance() {
        assert_eq!(env(&[]).title(), "Memoria");
        assert_eq!(env(&[("MEMORIA_INSTANCE", "b")]).title(), "Memoria (b)");
        assert_eq!(env(&[("MEMORIA_SNIP_SHORTCUT", "  ")]).shortcut, None);
        assert_eq!(
            env(&[("MEMORIA_SNIP_SHORTCUT", "Alt+Win+5")]).shortcut.as_deref(),
            Some("Alt+Win+5")
        );
    }
}
