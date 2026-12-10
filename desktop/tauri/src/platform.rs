//! Windows and OS integration: shell open, notifications, dialogs, firewall, and URL checks.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rfd::MessageLevel as MessageDialogKind;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::{App, APP_ID, firewall, reminders, window};

/// Opens a file, program or link the way a double-click would.
#[cfg(windows)]
pub fn shell_open(target: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open"), wide(target));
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

#[cfg(not(windows))]
pub fn shell_open(_target: &str) -> bool {
    false
}

/// Opens a target with the OS shell or returns `err` if Windows could not open it.
pub fn open_or_err(target: &str, err: &str) -> Result<(), String> {
    if shell_open(target) {
        Ok(())
    } else {
        Err(err.into())
    }
}

/// Where screen captures are kept. The player's own copy uses the local (not
/// roaming) app data, so captures never sync; a check run or a pinned data
/// folder keeps them beside its data.
pub fn captures_dir(data: &Path) -> PathBuf {
    let pinned = std::env::var_os("MEMORIA_DATA_DIR").is_some() || std::env::var_os("MEMORIA_INSTANCE").is_some();
    match std::env::var_os("LOCALAPPDATA") {
        Some(local) if cfg!(windows) && !pinned => PathBuf::from(local).join("Memoria").join("captures"),
        _ => data.join("captures"),
    }
}

/// A message box for failures before the window exists. A check run
/// (MEMORIA_INSTANCE) has nobody to press OK, so it only logs.
pub fn fatal(message: &str) -> ! {
    eprintln!("Memoria could not start: {message}");
    #[cfg(windows)]
    if std::env::var_os("MEMORIA_INSTANCE").is_none() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (text, title) = (wide(message), wide("Memoria could not start"));
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
    std::process::exit(1);
}

/// Game source links may open outside the app, but never a local handler.
pub fn external_url(value: &str) -> Option<String> {
    if value.len() > 4096 {
        return None;
    }
    let url = tauri::Url::parse(value).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let numeric = host.split('.').count() == 4 && host.split('.').all(|part| part.parse::<u8>().is_ok());
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.starts_with('[')
        || numeric
        || !host.contains('.')
    {
        return None;
    }
    Some(url.to_string())
}

/// Windows shows an installed copy's notices under Memoria's own name and icon.
#[cfg(windows)]
pub fn register_notice_identity(root: &Path) {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use winreg::enums::HKEY_CURRENT_USER;
    let id: Vec<u16> = APP_ID.encode_utf16().chain(Some(0)).collect();
    unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    if let Ok((key, _)) =
        winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))
    {
        let _ = key.set_value("DisplayName", &"Memoria");
        let _ = key.set_value(
            "IconUri",
            &root.join("desktop").join("memoria.ico").display().to_string(),
        );
    }
}

#[cfg(not(windows))]
pub fn register_notice_identity(_root: &Path) {}

/// What a toast click reports: None for the toast itself, or a button's action.
pub type ToastClick = Box<dyn Fn(Option<String>) + Send>;

/// How long Snooze on an alarm-style reminder waits.
const SNOOZE: Duration = Duration::from_secs(10 * 60);

/// The identity Windows files Memoria's toasts under.
#[cfg(windows)]
fn toast_app_id(app: &AppHandle) -> &'static str {
    if app.state::<App>().packaged {
        APP_ID
    } else {
        // A development build has no registered identity; PowerShell's always exists.
        tauri_winrt_notification::Toast::POWERSHELL_APP_ID
    }
}

/// Shows a toast in a reminder style: silent, gentle, standard (the default) or
/// alarm, which rings on a loop with Snooze and Dismiss until it is answered.
pub fn show_notice(app: &AppHandle, title: &str, body: &str, style: &str, tone: &str, on_click: Option<ToastClick>) {
    #[cfg(windows)]
    {
        use tauri_winrt_notification::{LoopableSound, Scenario, Sound, Toast};
        let mut toast = Toast::new(toast_app_id(app)).title(title).text1(body);
        toast = match style {
            "silent" => toast.sound(None),
            "gentle" => toast.sound(Some(Sound::Reminder)),
            "alarm" => toast
                .scenario(Scenario::Alarm)
                .sound(Some(Sound::Loop(match tone {
                    "pulse" => LoopableSound::Alarm2,
                    "chime" => LoopableSound::Alarm3,
                    "ring" => LoopableSound::Call,
                    _ => LoopableSound::Alarm,
                })))
                .add_button("Snooze 10 min", "snooze")
                .add_button("Dismiss", "dismiss"),
            _ => toast,
        };
        if let Some(click) = on_click {
            toast = toast.on_activated(move |action| {
                click(action);
                Ok(())
            });
        }
        let _ = toast.show();
    }
    #[cfg(not(windows))]
    {
        let _ = (app, title, body, style, tone, on_click);
    }
}

/// A planned reminder. Clicking it opens Memoria; Snooze shows it again in ten minutes.
pub fn deliver_reminder(app: &AppHandle, notice: reminders::Notice) {
    if !app.state::<App>().prefs.get().reminders_on_pc {
        return;
    }
    let handle = app.clone();
    let again = notice.clone();
    show_notice(
        app,
        &notice.title,
        &notice.body,
        notice.style.as_deref().unwrap_or("standard"),
        notice.tone.as_deref().unwrap_or("classic"),
        Some(Box::new(move |action| match action.as_deref() {
            Some("snooze") => {
                let (app, notice) = (handle.clone(), again.clone());
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(SNOOZE).await;
                    deliver_reminder(&app, notice);
                });
            }
            Some(_) => {}
            None => {
                let target = handle.clone();
                let _ = handle.run_on_main_thread(move || window::focus_window(&target));
            }
        })),
    );
}

/// Whether Windows lets Memoria's toasts through: enabled, app (switched off for
/// Memoria), user (all notifications off), policy, or unknown.
#[cfg(windows)]
pub fn toast_setting(app: &AppHandle) -> &'static str {
    use windows::core::HSTRING;
    use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(toast_app_id(app)));
    match notifier.and_then(|notifier| notifier.Setting()) {
        Ok(NotificationSetting::Enabled) => "enabled",
        Ok(NotificationSetting::DisabledForApplication) => "app",
        Ok(NotificationSetting::DisabledForUser) => "user",
        Ok(NotificationSetting::DisabledByGroupPolicy) | Ok(NotificationSetting::DisabledByManifest) => "policy",
        _ => "unknown",
    }
}

#[cfg(not(windows))]
pub fn toast_setting(_app: &AppHandle) -> &'static str {
    "unknown"
}

/// A native message box over the window. Shown off the event loop so it never stalls it.
pub fn message(app: &AppHandle, kind: MessageDialogKind, title: &str, text: &str) {
    let (parent, title, text) = (window::main_window(app), title.to_string(), text.to_string());
    std::thread::spawn(move || {
        let mut dialog = rfd::MessageDialog::new()
            .set_level(kind)
            .set_title(title)
            .set_description(text)
            .set_buttons(rfd::MessageButtons::Ok);
        if let Some(parent) = &parent {
            dialog = dialog.set_parent(parent);
        }
        dialog.show();
    });
}

/// Builds a native file/folder dialog parented to the main window when open.
pub fn parented_dialog(parent: Option<&WebviewWindow>, title: &str) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(parent) = parent {
        dialog = dialog.set_parent(parent);
    }
    dialog
}

pub fn allow_phone_sync(app: &AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        let (kind, text) = match firewall::allow() {
            "ok" => (
                MessageDialogKind::Info,
                "Windows now allows your phone to connect to Memoria on private networks and Tailscale.",
            ),
            "declined" => (
                MessageDialogKind::Warning,
                "Windows did not allow the network change. Approve the administrator prompt to enable phone sync.",
            ),
            _ => (MessageDialogKind::Error, "Windows could not change the network setting."),
        };
        message(&handle, kind, "Memoria phone sync", text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_links_open_outside() {
        assert!(external_url("https://genshin.hoyoverse.com/en/news").is_some());
        for bad in [
            "http://example.com",
            "https://localhost/x",
            "https://192.168.1.1/",
            "https://user:pw@example.com/",
            "https://intranet/",
            "file:///C:/Windows",
        ] {
            assert!(external_url(bad).is_none(), "{bad}");
        }
    }
}
