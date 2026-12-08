//! In-memory hosts for tests and previews, and [`Unsupported`] for a platform
//! that lacks a service.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use crate::*;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Every service answers [`HostError::Unsupported`]; events are dropped and
/// updates are left to the platform's store.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unsupported;

impl HostEvents for Unsupported {
    fn emit(&self, _event: HostEvent) {}
}

impl Notifier for Unsupported {
    fn permission(&self) -> NotificationPermission {
        NotificationPermission::Unknown
    }
    fn request_permission(&self) -> HostResult<NotificationPermission> {
        Err(HostError::Unsupported)
    }
    fn show(&self, _notice: &Notice) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
    fn schedule(&self, _plan: &[Notice]) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
}

impl SecretStore for Unsupported {
    fn get(&self, _key: &str) -> HostResult<Option<Vec<u8>>> {
        Err(HostError::Unsupported)
    }
    fn set(&self, _key: &str, _value: &[u8]) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
    fn delete(&self, _key: &str) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
}

impl ProcessWatcher for Unsupported {
    fn snapshot(&self) -> HostResult<ProcessSnapshot> {
        Err(HostError::Unsupported)
    }
}

impl ScreenCapture for Unsupported {
    fn capture(&self, _target: CaptureTarget) -> HostResult<Capture> {
        Err(HostError::Unsupported)
    }
}

impl OcrEngine for Unsupported {
    fn max_dimension(&self) -> u32 {
        0
    }
    fn recognize(&self, _frame: &Frame) -> HostResult<OcrResult> {
        Err(HostError::Unsupported)
    }
}

impl Autostart for Unsupported {
    fn is_enabled(&self) -> HostResult<bool> {
        Err(HostError::Unsupported)
    }
    fn set_enabled(&self, _enabled: bool) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
}

impl FilePicker for Unsupported {
    fn open_file(&self, _title: &str, _filters: &[FileFilter]) -> HostResult<Option<PickedFile>> {
        Err(HostError::Unsupported)
    }
    fn save_file(&self, _suggested_name: &str, _bytes: &[u8], _filters: &[FileFilter]) -> HostResult<bool> {
        Err(HostError::Unsupported)
    }
}

impl AppUpdater for Unsupported {
    fn current_version(&self) -> String {
        env!("CARGO_PKG_VERSION").into()
    }
    fn check(&self) -> HostResult<UpdateState> {
        Ok(UpdateState::Managed)
    }
    fn stage(&self, _release: &Release, _events: &dyn HostEvents) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
    fn install_staged(&self) -> HostResult<()> {
        Err(HostError::Unsupported)
    }
}

/// Keeps every event for a test to read back.
#[derive(Debug, Default)]
pub struct RecordingEvents(Mutex<Vec<HostEvent>>);

impl RecordingEvents {
    /// The events so far, oldest first, leaving none behind.
    pub fn take(&self) -> Vec<HostEvent> {
        std::mem::take(&mut locked(&self.0))
    }
}

impl HostEvents for RecordingEvents {
    fn emit(&self, event: HostEvent) {
        locked(&self.0).push(event);
    }
}

/// Notifications held in memory. Shows and schedules only once granted.
#[derive(Debug)]
pub struct MemoryNotifier {
    permission: Mutex<NotificationPermission>,
    shown: Mutex<Vec<Notice>>,
    plan: Mutex<Vec<Notice>>,
}

impl MemoryNotifier {
    pub fn new(permission: NotificationPermission) -> Self {
        Self {
            permission: Mutex::new(permission),
            shown: Mutex::default(),
            plan: Mutex::default(),
        }
    }
    pub fn shown(&self) -> Vec<Notice> {
        locked(&self.shown).clone()
    }
    pub fn plan(&self) -> Vec<Notice> {
        locked(&self.plan).clone()
    }
    fn granted(&self) -> HostResult<()> {
        match self.permission() {
            NotificationPermission::Granted => Ok(()),
            _ => Err(HostError::Denied),
        }
    }
}

impl Notifier for MemoryNotifier {
    fn permission(&self) -> NotificationPermission {
        *locked(&self.permission)
    }
    /// A prompt is answered yes; a refusal stays.
    fn request_permission(&self) -> HostResult<NotificationPermission> {
        let mut permission = locked(&self.permission);
        if *permission == NotificationPermission::Prompt {
            *permission = NotificationPermission::Granted;
        }
        Ok(*permission)
    }
    fn show(&self, notice: &Notice) -> HostResult<()> {
        self.granted()?;
        locked(&self.shown).push(notice.clone());
        Ok(())
    }
    fn schedule(&self, plan: &[Notice]) -> HostResult<()> {
        self.granted()?;
        *locked(&self.plan) = plan.to_vec();
        Ok(())
    }
}

/// Secrets in a map.
#[derive(Debug, Default)]
pub struct MemorySecretStore(Mutex<HashMap<String, Vec<u8>>>);

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> HostResult<Option<Vec<u8>>> {
        Ok(locked(&self.0).get(key).cloned())
    }
    fn set(&self, key: &str, value: &[u8]) -> HostResult<()> {
        locked(&self.0).insert(key.into(), value.to_vec());
        Ok(())
    }
    fn delete(&self, key: &str) -> HostResult<()> {
        locked(&self.0).remove(key);
        Ok(())
    }
}

/// Whatever programs the test says are running.
#[derive(Debug, Default)]
pub struct FixedProcesses(Mutex<ProcessSnapshot>);

impl FixedProcesses {
    pub fn set(&self, programs: &[&str], foreground: Option<&str>) {
        *locked(&self.0) = ProcessSnapshot {
            programs: programs.iter().map(|name| program_name(name)).collect(),
            foreground: foreground.map(program_name),
        };
    }
}

impl ProcessWatcher for FixedProcesses {
    fn snapshot(&self) -> HostResult<ProcessSnapshot> {
        Ok(locked(&self.0).clone())
    }
}

/// The same capture every time.
#[derive(Clone, Debug)]
pub struct StillCapture(pub Capture);

impl ScreenCapture for StillCapture {
    fn capture(&self, _target: CaptureTarget) -> HostResult<Capture> {
        Ok(self.0.clone())
    }
}

/// The same reading for every frame.
#[derive(Clone, Debug)]
pub struct FixedOcr(pub OcrResult);

impl OcrEngine for FixedOcr {
    fn max_dimension(&self) -> u32 {
        4096
    }
    fn recognize(&self, _frame: &Frame) -> HostResult<OcrResult> {
        Ok(self.0.clone())
    }
}

/// A sign-in switch in memory.
#[derive(Debug, Default)]
pub struct MemoryAutostart(Mutex<bool>);

impl Autostart for MemoryAutostart {
    fn is_enabled(&self) -> HostResult<bool> {
        Ok(*locked(&self.0))
    }
    fn set_enabled(&self, enabled: bool) -> HostResult<()> {
        *locked(&self.0) = enabled;
        Ok(())
    }
}

/// Answers open dialogs from a queue (empty is a cancel) and keeps saved files.
#[derive(Debug, Default)]
pub struct ScriptedPicker {
    opens: Mutex<VecDeque<PickedFile>>,
    saved: Mutex<Vec<PickedFile>>,
}

impl ScriptedPicker {
    pub fn queue(&self, file: PickedFile) {
        locked(&self.opens).push_back(file);
    }
    pub fn saved(&self) -> Vec<PickedFile> {
        locked(&self.saved).clone()
    }
}

impl FilePicker for ScriptedPicker {
    fn open_file(&self, _title: &str, _filters: &[FileFilter]) -> HostResult<Option<PickedFile>> {
        Ok(locked(&self.opens).pop_front())
    }
    fn save_file(&self, suggested_name: &str, bytes: &[u8], _filters: &[FileFilter]) -> HostResult<bool> {
        locked(&self.saved).push(PickedFile {
            name: suggested_name.into(),
            bytes: bytes.to_vec(),
        });
        Ok(true)
    }
}

/// Offers one release and stages it instantly.
#[derive(Debug)]
pub struct FakeUpdater {
    current: String,
    state: Mutex<UpdateState>,
}

impl FakeUpdater {
    pub fn new(current: &str, offered: Option<Release>) -> Self {
        let state = offered.map_or(UpdateState::UpToDate, UpdateState::Available);
        Self {
            current: current.into(),
            state: Mutex::new(state),
        }
    }
}

impl AppUpdater for FakeUpdater {
    fn current_version(&self) -> String {
        self.current.clone()
    }
    fn check(&self) -> HostResult<UpdateState> {
        Ok(locked(&self.state).clone())
    }
    fn stage(&self, release: &Release, events: &dyn HostEvents) -> HostResult<()> {
        events.emit(HostEvent::UpdateProgress {
            received: 1,
            total: Some(1),
        });
        *locked(&self.state) = UpdateState::Staged {
            version: release.version.clone(),
        };
        events.emit(HostEvent::UpdateReady {
            version: release.version.clone(),
        });
        Ok(())
    }
    fn install_staged(&self) -> HostResult<()> {
        match &*locked(&self.state) {
            UpdateState::Staged { .. } => Ok(()),
            _ => Err(HostError::Failed("No update is ready to install.".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn notice(id: u32) -> Notice {
        Notice {
            id,
            title: "Resin is full".into(),
            body: "Genshin Impact".into(),
            at: 1_000,
            until: None,
            style: NotificationStyle::Alarm,
            tone: Some(AlarmTone::Chime),
            game_id: Some("g1".into()),
        }
    }

    #[test]
    fn unsupported_refuses_everything_without_panicking() {
        let host = Unsupported;
        host.emit(HostEvent::OpenGame { game_id: "g1".into() });
        assert_eq!(Notifier::permission(&host), NotificationPermission::Unknown);
        assert_eq!(host.show(&notice(1)), Err(HostError::Unsupported));
        assert_eq!(SecretStore::get(&host, "k"), Err(HostError::Unsupported));
        assert_eq!(host.snapshot(), Err(HostError::Unsupported));
        assert_eq!(
            host.capture(CaptureTarget::ForegroundWindow),
            Err(HostError::Unsupported)
        );
        assert_eq!(host.is_enabled(), Err(HostError::Unsupported));
        assert_eq!(host.pick_folder("Screenshots"), Err(HostError::Unsupported));
        assert_eq!(host.check(), Ok(UpdateState::Managed));
    }

    #[test]
    fn notifier_shows_and_schedules_only_once_granted() {
        let notifier = MemoryNotifier::new(NotificationPermission::Prompt);
        assert_eq!(notifier.show(&notice(1)), Err(HostError::Denied));
        assert_eq!(notifier.request_permission(), Ok(NotificationPermission::Granted));
        notifier.show(&notice(1)).unwrap();
        notifier.schedule(&[notice(2), notice(3)]).unwrap();
        notifier.schedule(&[notice(4)]).unwrap();
        assert_eq!(notifier.shown(), [notice(1)]);
        assert_eq!(notifier.plan(), [notice(4)]);
        let refused = MemoryNotifier::new(NotificationPermission::DeniedForApp);
        assert_eq!(refused.request_permission(), Ok(NotificationPermission::DeniedForApp));
    }

    #[test]
    fn secrets_are_set_read_and_deleted() {
        let store = MemorySecretStore::default();
        assert_eq!(store.get("lan.secret"), Ok(None));
        store.set("lan.secret", b"abc").unwrap();
        assert_eq!(store.get("lan.secret"), Ok(Some(b"abc".to_vec())));
        store.delete("lan.secret").unwrap();
        assert_eq!(store.get("lan.secret"), Ok(None));
    }

    #[test]
    fn processes_capture_ocr_and_autostart_report_what_they_were_given() {
        let processes = FixedProcesses::default();
        processes.set(&["GenshinImpact.exe", "explorer.exe"], Some("GenshinImpact.exe"));
        let snapshot = processes.snapshot().unwrap();
        assert!(snapshot.programs.contains("genshinimpact"));
        assert_eq!(snapshot.foreground.as_deref(), Some("genshinimpact"));

        let frame = Frame::new(1, 1, vec![0, 0, 0, 255]).unwrap();
        let capture = Capture {
            frame: frame.clone(),
            window: None,
            process_name: Some("starrail".into()),
        };
        assert_eq!(
            StillCapture(capture.clone()).capture(CaptureTarget::ForegroundMonitor),
            Ok(capture)
        );
        let line = TextBox {
            text: "61/240".into(),
            left: 40.0,
            top: 3.0,
            right: 90.0,
            bottom: 20.0,
        };
        let reading = OcrResult {
            lines: vec![line.clone()],
            words: vec![line],
        };
        assert_eq!(FixedOcr(reading.clone()).recognize(&frame), Ok(reading));

        let autostart = MemoryAutostart::default();
        assert_eq!(autostart.is_enabled(), Ok(false));
        autostart.set_enabled(true).unwrap();
        assert_eq!(autostart.is_enabled(), Ok(true));
    }

    #[test]
    fn picker_answers_from_its_queue_and_keeps_saves() {
        let picker = ScriptedPicker::default();
        let backup = PickedFile {
            name: "memoria.json".into(),
            bytes: b"{}".to_vec(),
        };
        picker.queue(backup.clone());
        let filters = [FileFilter {
            name: "Memoria backup".into(),
            extensions: vec!["json".into()],
        }];
        assert_eq!(picker.open_file("Restore", &filters), Ok(Some(backup.clone())));
        assert_eq!(picker.open_file("Restore", &filters), Ok(None));
        assert_eq!(picker.save_file("memoria.json", b"{}", &filters), Ok(true));
        assert_eq!(picker.saved(), [backup]);
    }

    #[test]
    fn updater_stages_and_reports_through_host_events() {
        let release = Release {
            version: "0.9.4".into(),
            notes: String::new(),
            page_url: "https://example.com".into(),
        };
        let updater = FakeUpdater::new("0.9.3", Some(release.clone()));
        assert_eq!(
            updater.install_staged(),
            Err(HostError::Failed("No update is ready to install.".into()))
        );
        let events = Arc::new(RecordingEvents::default());
        let host_events: Arc<dyn HostEvents> = events.clone();
        assert_eq!(updater.check(), Ok(UpdateState::Available(release.clone())));
        updater.stage(&release, host_events.as_ref()).unwrap();
        assert_eq!(
            updater.check(),
            Ok(UpdateState::Staged {
                version: "0.9.4".into()
            })
        );
        assert_eq!(updater.install_staged(), Ok(()));
        assert_eq!(
            events.take(),
            [
                HostEvent::UpdateProgress {
                    received: 1,
                    total: Some(1)
                },
                HostEvent::UpdateReady {
                    version: "0.9.4".into()
                },
            ]
        );
        assert!(events.take().is_empty());
        assert_eq!(FakeUpdater::new("0.9.3", None).check(), Ok(UpdateState::UpToDate));
    }
}
