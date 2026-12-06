//! The app's own merge and validation code, run in QuickJS.
//!
//! `desktop/dist/core.js` is the shared TypeScript package bundled by
//! `npm run build:desktop`. Running it here means the PC merges phone and
//! window edits with exactly the code the app runs, instead of a second copy
//! of the rules in Rust that could drift.
//!
//! QuickJS is not thread-safe, so one thread owns the engine and every read
//! and merge queues through it. That queue is also what serializes writes to
//! the state file and to history.json, the PC's local undo history beside it.

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

use rquickjs::{Context, Function, Object, Runtime};
use tokio::sync::{broadcast, oneshot};

use crate::store;

const SOURCE: &str = include_str!("../../dist/core.js");
/// The phone and the window refuse documents larger than this.
/// Matches MAX_SYNC_BYTES in shared/src/types.ts.
pub const MAX_STATE_BYTES: usize = 8_000_000;

#[derive(Debug)]
pub struct CoreError {
    pub status: u16,
    pub message: String,
}

impl CoreError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

enum Job {
    Read(oneshot::Sender<Result<String, CoreError>>),
    NotificationPlan(i64, oneshot::Sender<Result<String, CoreError>>),
    /// The JSON request body (`{ "state": ... }`) and a check that the caller is still allowed.
    Merge(
        String,
        Box<dyn Fn() -> bool + Send>,
        oneshot::Sender<Result<String, CoreError>>,
    ),
    /// Shared actions (`{ "actions": [...], "via": ... }`) to apply to the saved document.
    Apply(String, oneshot::Sender<Result<String, CoreError>>),
}

#[derive(Clone)]
pub struct Core {
    jobs: mpsc::Sender<Job>,
}

impl Core {
    /// `changes` hears about every write, so open windows pull right away.
    /// Local history lives in `history.json` beside the state file.
    pub fn start(state_file: PathBuf, changes: broadcast::Sender<()>) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let history_file = history_file(&state_file);
        thread::Builder::new()
            .name("memoria-core".into())
            .spawn(move || run(state_file, history_file, inbox, changes))
            .expect("start the data thread");
        Self { jobs }
    }

    /// The saved document, normalized, as JSON.
    pub async fn read(&self) -> Result<String, CoreError> {
        let (reply, answer) = oneshot::channel();
        self.send(Job::Read(reply))?;
        answer.await.map_err(|_| stopped())?
    }

    pub async fn notification_plan(&self, now: i64) -> Result<Vec<crate::reminders::Notice>, CoreError> {
        let (reply, answer) = oneshot::channel();
        self.send(Job::NotificationPlan(now, reply))?;
        let json = answer.await.map_err(|_| stopped())??;
        serde_json::from_str(&json).map_err(|_| CoreError::new(500, "The reminder plan could not be read."))
    }

    /// Merges `body` (`{ "state": ... }`) into the saved document and returns the result.
    pub async fn merge(
        &self,
        body: String,
        authorized: impl Fn() -> bool + Send + 'static,
    ) -> Result<String, CoreError> {
        let (reply, answer) = oneshot::channel();
        self.send(Job::Merge(body, Box::new(authorized), reply))?;
        answer.await.map_err(|_| stopped())?
    }

    /// Applies shared actions (shared/src/actions.ts) to the saved document with
    /// the same handlers the app runs. Returns `{ changed, changedCollections, undoActions }`.
    pub async fn apply(&self, body: String) -> Result<String, CoreError> {
        let (reply, answer) = oneshot::channel();
        self.send(Job::Apply(body, reply))?;
        answer.await.map_err(|_| stopped())?
    }

    fn send(&self, job: Job) -> Result<(), CoreError> {
        self.jobs.send(job).map_err(|_| stopped())
    }
}

/// The PC's local history, kept beside the state so the state stays small.
pub fn history_file(state_file: &std::path::Path) -> PathBuf {
    state_file.with_file_name("history.json")
}

fn stopped() -> CoreError {
    CoreError::new(500, "The local data service stopped. Restart Memoria.")
}

fn run(state_file: PathBuf, history_file: PathBuf, inbox: mpsc::Receiver<Job>, changes: broadcast::Sender<()>) {
    let runtime = Runtime::new().expect("start QuickJS");
    // An 8 MB document and its parsed copies stay far below this.
    runtime.set_memory_limit(512 * 1024 * 1024);
    runtime.set_max_stack_size(4 * 1024 * 1024);
    let context = Context::full(&runtime).expect("create a QuickJS context");
    let timezone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    context.with(|ctx| {
        ctx.globals()
            .set("__memoriaTimeZone", timezone)
            .expect("set the time zone");
        // QuickJS has no Intl. Supply the IANA offsets Luxon needs for game
        // resets and quiet hours. Jiff already ships with the Windows dependency tree.
        ctx.globals()
            .set(
                "__memoriaZoneOffset",
                Function::new(ctx.clone(), |zone: String, at: f64| {
                    let zone = jiff::tz::TimeZone::get(&zone).ok()?;
                    let at = jiff::Timestamp::from_millisecond(at as i64).ok()?;
                    Some(zone.to_offset(at).seconds())
                })
                .expect("create the time zone bridge"),
            )
            .expect("set the time zone bridge");
        ctx.eval::<(), _>(include_str!("intl.js"))
            .expect("install the time zone shim");
        ctx.eval::<(), _>(SOURCE).expect("load the shared app code");
    });

    for job in inbox {
        match job {
            Job::Read(reply) => {
                // A legacy state.json may still carry its history; read() strips it.
                let result = store::read_raw_state(&state_file).and_then(|raw| call_read(&context, raw));
                let _ = reply.send(result);
            }
            Job::NotificationPlan(now, reply) => {
                let result = store::read_raw_state(&state_file).and_then(|raw| {
                    context.with(|ctx| {
                        let core: Object = ctx.globals().get("MemoriaCore").map_err(|_| exception(&ctx))?;
                        let plan: Function = core.get("notificationPlan").map_err(|_| exception(&ctx))?;
                        plan.call::<_, String>((raw, now as f64)).map_err(|_| exception(&ctx))
                    })
                });
                let _ = reply.send(result);
            }
            Job::Merge(body, authorized, reply) => {
                let result = (|| {
                    let raw_state = store::read_raw_state(&state_file)?;
                    // Local history never blocks a sync: a damaged file starts a new one.
                    let raw_history = store::read_raw(&history_file).unwrap_or_else(|error| {
                        eprintln!("Local history unreadable, starting a new one: {}", error.message);
                        None
                    });
                    if !authorized() {
                        return Err(CoreError::new(
                            401,
                            "This device is no longer connected. Pair it again.",
                        ));
                    }
                    let merged = call_write(&context, "merge", raw_state, raw_history, body)?;
                    save_written(&state_file, &history_file, &merged, &changes)?;
                    Ok(merged.state_json)
                })();
                let _ = reply.send(result);
            }
            Job::Apply(body, reply) => {
                let result = (|| {
                    let raw_state = store::read_raw_state(&state_file)?;
                    let raw_history = store::read_raw(&history_file).unwrap_or_else(|error| {
                        eprintln!("Local history unreadable, starting a new one: {}", error.message);
                        None
                    });
                    let applied = call_write(&context, "apply", raw_state, raw_history, body)?;
                    save_written(&state_file, &history_file, &applied, &changes)?;
                    Ok(applied.summary)
                })();
                let _ = reply.send(result);
            }
        }
    }
}

/// Saves what a merge or apply produced: history first, so when a legacy
/// state.json gives up its history a crash between the two writes cannot lose it.
fn save_written(
    state_file: &PathBuf,
    history_file: &PathBuf,
    written: &Written,
    changes: &broadcast::Sender<()>,
) -> Result<(), CoreError> {
    if written.state_json.len() > MAX_STATE_BYTES - 100 {
        return Err(CoreError::new(
            413,
            "Combined data exceeds the 8 MB sync limit. Export a backup and reduce old data.",
        ));
    }
    let save = |file: &PathBuf, json: &str| {
        store::write_atomic(file, json.as_bytes())
            .map_err(|error| CoreError::new(500, format!("The PC could not save data: {error}")))
    };
    if written.history_changed {
        save(history_file, &written.history_json)?;
    }
    if written.changed {
        save(state_file, &written.state_json)?;
        let _ = changes.send(());
    }
    Ok(())
}

fn exception(ctx: &rquickjs::Ctx<'_>) -> CoreError {
    let caught = ctx.catch();
    let message = caught
        .as_exception()
        .and_then(|error| error.message())
        .or_else(|| caught.as_string().and_then(|text| text.to_string().ok()))
        .unwrap_or_else(|| "The shared app code failed.".into());
    CoreError::new(500, message)
}

fn call_read(context: &Context, raw: Option<String>) -> Result<String, CoreError> {
    context.with(|ctx| {
        let core: Object = ctx.globals().get("MemoriaCore").map_err(|_| exception(&ctx))?;
        let read: Function = core.get("read").map_err(|_| exception(&ctx))?;
        read.call::<_, String>((raw,)).map_err(|_| exception(&ctx))
    })
}

/// What one merge or apply produced. `state_json` never carries local history.
struct Written {
    state_json: String,
    history_json: String,
    changed: bool,
    history_changed: bool,
    /// apply's `{ changed, changedCollections, undoActions }` as JSON; empty for merge.
    summary: String,
}

/// Calls `merge` or `apply` in the shared core; both take (state, history, body).
fn call_write(
    context: &Context,
    name: &str,
    raw_state: Option<String>,
    raw_history: Option<String>,
    body: String,
) -> Result<Written, CoreError> {
    context.with(|ctx| {
        let core: Object = ctx.globals().get("MemoriaCore").map_err(|_| exception(&ctx))?;
        let write: Function = core.get(name).map_err(|_| exception(&ctx))?;
        let result: Object = write
            .call((raw_state, raw_history, body))
            .map_err(|_| exception(&ctx))?;
        let status: u16 = result.get("status").map_err(|_| exception(&ctx))?;
        if status != 200 {
            let message: String = result
                .get("error")
                .unwrap_or_else(|_| "The data could not be saved.".into());
            return Err(CoreError::new(status, message));
        }
        // apply() also sends a summary for its caller; merge() returns the state instead.
        let summary: Option<String> = result.get("summaryJson").unwrap_or(None);
        Ok(Written {
            state_json: result.get("stateJson").map_err(|_| exception(&ctx))?,
            history_json: result.get("historyJson").map_err(|_| exception(&ctx))?,
            changed: result.get("changed").map_err(|_| exception(&ctx))?,
            history_changed: result.get("historyChanged").map_err(|_| exception(&ctx))?,
            summary: summary.unwrap_or_default(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("memoria-core-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("state.json")
    }

    #[tokio::test]
    async fn reads_defaults_and_merges_a_game() {
        let file = scratch("merge");
        let (changes, mut heard) = broadcast::channel(4);
        let core = Core::start(file.clone(), changes);
        let empty: serde_json::Value = serde_json::from_str(&core.read().await.unwrap()).unwrap();
        assert_eq!(empty["games"].as_array().unwrap().len(), 0);

        let mut incoming = empty.clone();
        incoming["games"] = serde_json::json!([{
            "id": "g1", "name": "Genshin Impact", "short": "GI", "color": "#88bbff", "icon": "",
            "platform": "both", "tz": "UTC", "dailyResetHour": 4, "weeklyResetDay": 1,
            "monthlyResetDay": 1, "paused": false, "sort": 0, "updatedAt": 1_700_000_000_000u64
        }]);
        let merged = core
            .merge(serde_json::json!({ "state": incoming }).to_string(), || true)
            .await
            .unwrap();
        let merged: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(merged["games"][0]["name"], "Genshin Impact");
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["games"][0]["id"], "g1");
        assert!(heard.try_recv().is_ok());
        // Local history goes to its own file and never into the state.
        assert!(saved.get("localHistory").is_none());
        assert!(merged.get("localHistory").is_none());
        let history: serde_json::Value =
            serde_json::from_slice(&std::fs::read(history_file(&file)).unwrap()).unwrap();
        assert_eq!(history["checkpoints"][0]["label"], "Daily checkpoint");
        assert_eq!(history["journal"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn recovers_an_oversized_legacy_state_with_history_inside() {
        let file = scratch("legacy");
        let core = Core::start(file.clone(), broadcast::channel(4).0);
        let mut state: serde_json::Value = serde_json::from_str(&core.read().await.unwrap()).unwrap();
        // An older version kept up to 16 MB of history inside state.json.
        let padding = "x".repeat(2_000_000);
        let checkpoints: Vec<serde_json::Value> = (0..6)
            .map(|i| {
                serde_json::json!({
                    "id": format!("c{i}"), "at": i, "label": "Before sync", "state": { "padding": padding }
                })
            })
            .collect();
        state["localHistory"] = serde_json::json!({
            "deviceId": "PC core",
            "journal": [{ "id": "old", "at": 1, "label": "Edit: Old", "changes": [] }],
            "checkpoints": checkpoints,
        });
        store::write_json(&file, &state).unwrap();
        let size = std::fs::metadata(&file).unwrap().len();
        assert!(size > store::MAX_RAW_BYTES, "{size}");
        assert!(store::read_raw(&file).is_err());

        // Reads still work, and never show the history.
        let read: serde_json::Value = serde_json::from_str(&core.read().await.unwrap()).unwrap();
        assert!(read.get("localHistory").is_none());

        // The next sync splits the file into a small state and a bounded history.
        let mut incoming = read.clone();
        incoming["reminders"] = serde_json::json!([{
            "id": "r1", "gameId": null, "message": "Hi", "at": 100, "updatedAt": 1
        }]);
        core.merge(serde_json::json!({ "state": incoming }).to_string(), || true)
            .await
            .unwrap();
        let saved = std::fs::read(&file).unwrap();
        assert!(saved.len() < MAX_STATE_BYTES);
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        assert!(saved.get("localHistory").is_none());
        assert_eq!(saved["reminders"][0]["id"], "r1");
        let history = std::fs::read(history_file(&file)).unwrap();
        assert!(history.len() < 4_200_000, "{}", history.len());
        let history: serde_json::Value = serde_json::from_slice(&history).unwrap();
        assert_eq!(history["journal"][0]["id"], "old");
        assert!(history["checkpoints"].as_array().unwrap().len() <= 6);
        // Both files are back within the normal read limit.
        assert!(store::read_raw(&history_file(&file)).is_ok());
        assert!(store::read_raw(&file).is_ok());
    }

    /// The PC applies shared actions with the app's own handlers (shared/src/actions.ts):
    /// the same inputs give the values shared/test/actions.test.ts expects.
    #[tokio::test]
    async fn applies_shared_actions_like_the_app() {
        let file = scratch("apply");
        let (changes, mut heard) = broadcast::channel(16);
        let core = Core::start(file.clone(), changes);
        let now = 1_791_288_000_000i64;
        let mut state: serde_json::Value = serde_json::from_str(&core.read().await.unwrap()).unwrap();
        state["games"] = serde_json::json!([{
            "id": "g1", "name": "Genshin Impact", "short": "GI", "color": "#88bbff", "icon": "",
            "platform": "both", "tz": "UTC", "dailyResetHour": 4, "weeklyResetDay": 1,
            "monthlyResetDay": 1, "paused": false, "sort": 0, "updatedAt": 1,
            "codes": [{ "id": "c1", "code": "HourofRuin", "addedAt": 1 }]
        }]);
        state["resources"] = serde_json::json!([{
            "id": "r1", "gameId": "g1", "name": "Resin", "cap": 200, "regenMinutes": 8,
            "reserveCap": 0, "sort": 0, "updatedAt": 1
        }]);
        state["snapshots"] = serde_json::json!([{ "id": "s1", "resourceId": "r1", "value": 160, "takenAt": now }]);
        state["tasks"] = serde_json::json!([{
            "id": "t1", "gameId": "g1", "name": "Dailies", "cadence": "daily",
            "intervalDays": 1, "anchorAt": 0, "sort": 0, "updatedAt": 1
        }]);
        store::write_json(&file, &state).unwrap();
        let apply = |actions: serde_json::Value| {
            let core = core.clone();
            let file = file.clone();
            async move {
                let body = serde_json::json!({ "actions": actions, "via": "widget", "now": now }).to_string();
                let summary: serde_json::Value = serde_json::from_str(&core.apply(body).await?).unwrap();
                let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
                Ok::<_, CoreError>((summary, saved))
            }
        };

        let (summary, saved) = apply(serde_json::json!([
            { "kind": "track.mark", "gameId": "g1", "ref": "archon-ch7-act5|1", "state": "done" },
            { "kind": "track.markMany", "gameId": "g1", "marks": [
                { "ref": "ev:genshin:21970", "state": "partial" },
                { "ref": "ach:1", "state": "done" }
            ] },
            { "kind": "daily.complete", "taskId": "t1", "periodKey": "2026-10-06", "done": true },
            { "kind": "code.redeem", "gameId": "g1", "codeId": "c1", "redeemed": true },
            { "kind": "energy.spend", "resourceId": "r1", "amount": 40, "opId": "press-1" }
        ]))
        .await
        .unwrap();
        assert_eq!(summary["changed"], true);
        let marks = saved["questMarks"].as_array().unwrap();
        assert_eq!(marks.len(), 2, "achievements are not stored as quest marks");
        assert_eq!(marks[0]["id"], "g1|archon-ch7-act5|1");
        assert_eq!(marks[0]["partId"], "1");
        assert_eq!(marks[1]["id"], "g1|ev:genshin:21970");
        assert_eq!(marks[1]["state"], "partial");
        // The PC stamps every changed row with its own clock, as the app's store does.
        assert_eq!(marks[0]["hlc"]["device"], "PC core");
        assert_eq!(saved["completions"][0]["id"], "t1|2026-10-06");
        assert_eq!(saved["completions"][0]["done"], true);
        assert_eq!(saved["completions"][0]["provenance"]["kind"], "manual");
        assert_eq!(saved["games"][0]["codes"][0]["redeemed"], true);
        let spent = saved["snapshots"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(spent["id"], "op:press-1");
        assert_eq!(spent["value"], 120);
        assert!(heard.try_recv().is_ok());
        let undo = summary["undoActions"].as_array().unwrap();
        assert_eq!(
            undo[0],
            serde_json::json!({ "kind": "energy.set", "resourceId": "r1", "value": 160 })
        );
        let history: serde_json::Value = serde_json::from_slice(&std::fs::read(history_file(&file)).unwrap()).unwrap();
        assert!(
            history["journal"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["label"].as_str().unwrap_or_default().contains("5 actions"))
        );

        // Replaying the same queue changes nothing: absolute states and one spend per press.
        let before = std::fs::read(&file).unwrap();
        let (again, _) = apply(serde_json::json!([
            { "kind": "track.mark", "gameId": "g1", "ref": "archon-ch7-act5|1", "state": "done" },
            { "kind": "daily.complete", "taskId": "t1", "periodKey": "2026-10-06", "done": true },
            { "kind": "code.redeem", "gameId": "g1", "codeId": "c1", "redeemed": true },
            { "kind": "energy.spend", "resourceId": "r1", "amount": 40, "opId": "press-1" }
        ]))
        .await
        .unwrap();
        assert_eq!(again["changed"], false);
        assert_eq!(std::fs::read(&file).unwrap(), before);

        // An absolute energy reading, clamped to the cap.
        let (_, saved) = apply(serde_json::json!([{ "kind": "energy.set", "resourceId": "r1", "value": 999 }]))
            .await
            .unwrap();
        assert_eq!(saved["snapshots"].as_array().unwrap().last().unwrap()["value"], 200);

        // One invalid action rejects the batch before anything is written.
        let before = std::fs::read(&file).unwrap();
        let error = apply(serde_json::json!([
            { "kind": "track.mark", "gameId": "g1", "ref": "q", "state": "done" },
            { "kind": "track.mark", "gameId": "g1", "ref": "q", "state": "toggle" }
        ]))
        .await
        .unwrap_err();
        assert_eq!(error.status, 400);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(core.apply("not json".into()).await.unwrap_err().status, 400);
    }

    /// Achievement ledgers merge key by key in the PC's QuickJS exactly as in
    /// the app (shared/test/schema14.test.ts uses the same three documents).
    #[tokio::test]
    async fn merges_achievement_ledgers_like_the_app() {
        use serde_json::{Value, json};
        let base: Value = serde_json::from_str(
            &Core::start(scratch("ach-base"), broadcast::channel(4).0)
                .read()
                .await
                .unwrap(),
        )
        .unwrap();
        let ledger = |game: &str, entries: Value, wall: u64, device: &str| {
            json!({
                "id": format!("ach:{game}"), "gameId": game, "e": entries, "updatedAt": wall,
                "hlc": { "wall": wall, "counter": 0, "device": device }, "deviceId": device
            })
        };
        let doc = |ledgers: Value| {
            let mut state = base.clone();
            state["achievementLedgers"] = ledgers;
            state
        };
        let skew = 4_102_444_800_000u64; // A phone whose clock reads 2100.
        let a = doc(json!([ledger(
            "g1",
            json!({ "a1": [1, 100, 0, "A"], "a2": [0, 300, 0, "A"], "x": [1, 500, 0, "A"] }),
            500,
            "A"
        )]));
        let b = doc(json!([ledger(
            "g1",
            json!({ "a1": [0, 200, 0, "B"], "a2": [1, 250, 0, "B"], "b1": [2, 100, 0, "B"], "x": [3, 500, 0, "A"] }),
            600,
            "B"
        )]));
        let c = doc(json!([
            ledger(
                "g1",
                json!({ "a1": [3, skew, 0, "C"], "c1": [1, 50, 7, "C"] }),
                400,
                "C"
            ),
            ledger("g2", json!({ "z": [1, 10, 0, "C"] }), 10, "C")
        ]));
        async fn merged(name: &str, docs: &[&Value]) -> Value {
            let core = Core::start(scratch(name), broadcast::channel(16).0);
            for state in docs {
                core.merge(json!({ "state": state }).to_string(), || true)
                    .await
                    .unwrap();
            }
            serde_json::from_str(&core.read().await.unwrap()).unwrap()
        }
        let abc = merged("ach-abc", &[&a, &b, &c]).await;
        let cba = merged("ach-cba", &[&c, &b, &a]).await;
        let bac = merged("ach-bac", &[&b, &a, &c]).await;
        let bc = merged("ach-bc", &[&b, &c]).await;
        let a_bc = merged("ach-a-bc", &[&a, &bc]).await;
        let ab = merged("ach-ab", &[&a, &b]).await;
        let ab_c = merged("ach-ab-c", &[&ab, &c]).await;
        let again = merged("ach-again", &[&a, &b, &c, &a, &b, &c, &abc]).await;
        let ledgers = &abc["achievementLedgers"];
        for other in [&cba, &bac, &a_bc, &ab_c, &again] {
            assert_eq!(&other["achievementLedgers"], ledgers);
        }
        assert_eq!(
            ledgers[0]["e"],
            json!({
                "a1": [3, skew, 0, "C"], "a2": [0, 300, 0, "A"], "b1": [2, 100, 0, "B"],
                "c1": [1, 50, 7, "C"], "x": [1, 500, 0, "A"]
            })
        );
        assert_eq!(ledgers[0]["hlc"]["device"], "B");
        assert_eq!(ledgers[1]["id"], "ach:g2");

        // A Schema 13 file migrates to the same ev: mark as on the phone.
        let file = scratch("ach-v13");
        let mut old = base.clone();
        old["schemaVersion"] = json!(13);
        old.as_object_mut().unwrap().remove("achievementLedgers");
        old["events"] = json!([{
            "id": "e1", "gameId": "g1", "name": "Hour of Ruin", "type": "event", "start": 1, "end": 2,
            "dailyTouch": false, "notify": false, "notes": "", "done": true, "sourceKey": "genshin:21970",
            "updatedAt": 77, "hlc": { "wall": 77, "counter": 3, "device": "phone" }, "deviceId": "phone"
        }]);
        store::write_json(&file, &old).unwrap();
        let read: Value =
            serde_json::from_str(&Core::start(file, broadcast::channel(4).0).read().await.unwrap()).unwrap();
        assert_eq!(read["schemaVersion"], 14);
        assert_eq!(read["achievementLedgers"], json!([]));
        assert_eq!(
            read["questMarks"],
            json!([{
                "id": "g1|ev:genshin:21970", "gameId": "g1", "questId": "ev:genshin:21970", "state": "done",
                "updatedAt": 77, "hlc": { "wall": 77, "counter": 3, "device": "phone" }, "deviceId": "phone"
            }])
        );
    }

    #[tokio::test]
    async fn rejects_invalid_documents_and_revoked_devices() {
        let core = Core::start(scratch("invalid"), broadcast::channel(4).0);
        let error = core
            .merge(r#"{"state":{"schemaVersion":14,"games":"no"}}"#.into(), || true)
            .await
            .unwrap_err();
        assert_eq!(error.status, 400);
        let error = core.merge("not json".into(), || true).await.unwrap_err();
        assert_eq!(error.status, 400);
        let state = core.read().await.unwrap();
        let error = core
            .merge(format!(r#"{{"state":{state}}}"#), || false)
            .await
            .unwrap_err();
        assert_eq!(error.status, 401);
    }

    #[tokio::test]
    async fn plans_reminders_and_energy_from_disk_with_real_quiet_hours() {
        let file = scratch("reminders");
        let core = Core::start(file.clone(), broadcast::channel(4).0);
        let now = 1_791_288_000_000i64; // 2026-10-06 12:00 UTC
        assert!(core.notification_plan(now).await.unwrap().is_empty());
        let mut state: serde_json::Value = serde_json::from_str(&core.read().await.unwrap()).unwrap();
        state["settings"] = serde_json::json!({
            "quietStart": null, "quietEnd": null, "localTz": "UTC", "sleepHours": 8, "updatedAt": 1
        });
        state["games"] = serde_json::json!([{
            "id": "g1", "name": "Test", "short": "T", "color": "#88bbff", "icon": "",
            "platform": "both", "tz": "Asia/Tokyo", "dailyResetHour": 4, "weeklyResetDay": 1,
            "monthlyResetDay": 1, "paused": false, "sort": 0, "updatedAt": 1
        }]);
        state["resources"] = serde_json::json!([{
            "id": "r1", "gameId": "g1", "name": "Energy", "cap": 100, "regenMinutes": 6,
            "reserveCap": 0, "sort": 0, "updatedAt": 1
        }]);
        state["snapshots"] = serde_json::json!([{
            "id": "s1", "resourceId": "r1", "value": 60, "takenAt": now
        }]);
        state["reminders"] = serde_json::json!([{
            "id": "reminder", "gameId": null, "message": "Check in", "at": now + 3_600_000, "updatedAt": 1
        }]);
        store::write_json(&file, &state).unwrap();
        let plan = core.notification_plan(now).await.unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].body, "Check in");
        // Full in four hours, warned two hours ahead.
        assert_eq!(plan[1].at, now + 120 * 60_000);

        // 14:00 UTC is 23:00 in Tokyo: inside quiet hours, so it moves to the
        // minute before they begin instead of being dropped.
        state["settings"]["quietStart"] = serde_json::json!(23 * 60);
        state["settings"]["quietEnd"] = serde_json::json!(7 * 60);
        state["settings"]["quietHoursChosen"] = serde_json::json!(true);
        state["settings"]["localTz"] = serde_json::json!("Asia/Tokyo");
        store::write_json(&file, &state).unwrap();
        let quiet = core.notification_plan(now).await.unwrap();
        assert_eq!(quiet.len(), 2);
        assert_eq!(quiet[1].at, now + 119 * 60_000);
        state["settings"]["localTz"] = serde_json::json!("UTC");
        store::write_json(&file, &state).unwrap();
        assert_eq!(core.notification_plan(now).await.unwrap()[1].at, now + 120 * 60_000);
    }

    #[tokio::test]
    async fn plans_game_resets_across_both_dst_transitions() {
        let file = scratch("reminder-dst");
        let core = Core::start(file.clone(), broadcast::channel(4).0);
        let mut state: serde_json::Value = serde_json::from_str(&core.read().await.unwrap()).unwrap();
        state["settings"] = serde_json::json!({
            "quietStart": null, "quietEnd": null, "localTz": "UTC", "sleepHours": 8, "updatedAt": 1
        });
        state["games"] = serde_json::json!([{
            "id": "g1", "name": "Test", "short": "T", "color": "#88bbff", "icon": "",
            "platform": "both", "tz": "America/New_York", "dailyResetHour": 4, "weeklyResetDay": 1,
            "monthlyResetDay": 1, "paused": false, "sort": 0, "updatedAt": 1
        }]);
        state["tasks"] = serde_json::json!([{
            "id": "t1", "gameId": "g1", "name": "Dailies", "cadence": "daily",
            "intervalDays": 1, "anchorAt": 0, "sort": 0, "updatedAt": 1
        }]);
        store::write_json(&file, &state).unwrap();
        // An hour before each 04:00 New York reset, on both sides of a DST change.
        for (now, first, second) in [
            ("2026-03-08T05:00:00Z", "2026-03-08T07:00:00Z", "2026-03-09T07:00:00Z"),
            ("2026-11-01T04:00:00Z", "2026-11-01T08:00:00Z", "2026-11-02T08:00:00Z"),
        ] {
            let millis = |text: &str| text.parse::<jiff::Timestamp>().unwrap().as_millisecond();
            let plan = core.notification_plan(millis(now)).await.unwrap();
            assert_eq!(plan.len(), 28);
            assert_eq!(plan[0].at, millis(first));
            assert_eq!(plan[1].at, millis(second));
        }
    }
}
