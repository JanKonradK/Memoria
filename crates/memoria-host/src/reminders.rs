//! Device-local scheduling. The shared planner owns all game and quiet-hour
//! rules; this loop only asks it for the plan and shows each notice once.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::json;
use tokio::sync::{broadcast, watch};

use crate::events::HostEvents;
use crate::{BoxFuture, StatusError, store};

const MINUTE: i64 = 60_000;
/// Rebuild at least daily; the plan itself covers a week.
const HORIZON: i64 = 24 * 60 * MINUTE;
const STALE: i64 = 5 * MINUTE;
const KEEP_FIRED: i64 = 7 * HORIZON;
/// How soon a failed plan is retried.
const RETRY: i64 = 15_000;
/// Reminders already shown, kept off sync.
pub const FIRED_FILE: &str = "desktop-reminders.json";
/// Where planning and delivery problems are reported.
pub const CHANNEL: &str = "memoria:reminders";

/// One notice of the device plan (shared/src/notification-plan.ts).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub title: String,
    pub body: String,
    pub at: i64,
    /// The deadline it warns about. Late delivery after sleep is still useful until then.
    #[serde(default)]
    pub until: Option<i64>,
    /// silent, gentle, standard or alarm. Absent on plans from older builds.
    #[serde(default)]
    pub style: Option<String>,
    /// The ring of an alarm-style notice.
    #[serde(default)]
    pub tone: Option<String>,
}

/// The device's notification plan from `now` (epoch ms): 0.9.x `Core::notification_plan`.
pub trait ReminderPlanner: Send + Sync + 'static {
    fn plan(&self, now: i64) -> BoxFuture<'_, Result<Vec<Notice>, StatusError>>;
}

/// Shows one notice now: a WinRT toast in 0.9.x. Must not block.
pub trait Notifier: Send + Sync + 'static {
    fn show(&self, notice: Notice);
}

impl<F: Fn(Notice) + Send + Sync + 'static> Notifier for F {
    fn show(&self, notice: Notice) {
        self(notice)
    }
}

/// Both clocks are supplied by the caller, so sleep and clock changes are testable.
#[derive(Clone, Copy)]
struct Clock {
    wall: i64,
    monotonic: Duration,
}

#[derive(Default)]
struct Schedule {
    plan: Vec<Notice>,
    fired: HashMap<u32, i64>,
    horizon: i64,
    last_clock: Option<Clock>,
    /// Planning attempts that failed in a row; 0 while plans are current.
    failures: u32,
}

impl Schedule {
    fn clock_changed(&mut self, now: Clock) -> bool {
        let previous = self.last_clock.replace(now);
        previous.is_some_and(|previous| {
            let elapsed = now.monotonic.saturating_sub(previous.monotonic).as_millis() as i64;
            let wall_elapsed = now.wall - previous.wall;
            // Some Windows clocks both include sleep. A missed 60-second tick
            // also means wake, even when the two clocks did not drift apart.
            (wall_elapsed - elapsed).abs() > 30_000 || elapsed > 90_000
        })
    }

    fn replace(&mut self, plan: Vec<Notice>, now: i64) {
        self.plan = plan;
        self.horizon = now + HORIZON;
        self.failures = 0;
    }

    /// A failed rebuild keeps the last good plan, whose past entries still
    /// expire as usual, rather than silently dropping every reminder, and
    /// tries again shortly. Returns how many attempts have failed in a row.
    fn planning_failed(&mut self, now: i64) -> u32 {
        self.failures = self.failures.saturating_add(1);
        self.horizon = now + RETRY;
        self.failures
    }

    fn take_due(&mut self, now: i64) -> Vec<Notice> {
        self.fired.retain(|_, fired_at| *fired_at >= now - KEEP_FIRED);
        let mut due = Vec::new();
        self.plan.retain(|notice| {
            if notice.at > now {
                return true;
            }
            // A warning is worth showing late while its deadline is still ahead,
            // for example after the PC wakes at 02:30 before a 03:00 reset.
            let useful = notice.until.map_or(notice.at >= now - STALE, |until| now < until);
            if useful && !self.fired.contains_key(&notice.id) {
                self.fired.insert(notice.id, now);
                due.push(notice.clone());
            }
            false
        });
        due
    }

    fn wait(&self, now: i64) -> Duration {
        let next = self.plan.iter().map(|notice| notice.at).min().unwrap_or(self.horizon);
        Duration::from_millis((next.min(self.horizon) - now).clamp(1, MINUTE) as u64)
    }
}

/// The reminder loop, for the life of the app; spawn it on the shell's tokio
/// runtime. `changes` hears every save, `enabled` is the "reminders on this
/// PC" preference, and `data` holds [`FIRED_FILE`]. Ends when either channel closes.
pub async fn run(
    planner: impl ReminderPlanner,
    notifier: impl Notifier,
    events: impl HostEvents,
    mut changes: broadcast::Receiver<()>,
    mut enabled: watch::Receiver<bool>,
    data: PathBuf,
) {
    let fired_file = data.join(FIRED_FILE);
    let mut schedule = Schedule {
        fired: store::read_json(&fired_file)
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default(),
        ..Schedule::default()
    };
    let started = Instant::now();
    let mut rebuild = true;
    loop {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let clock_changed = schedule.clock_changed(Clock {
            wall: now,
            monotonic: started.elapsed(),
        });
        let on = *enabled.borrow_and_update();
        if on {
            // Data changes replace pending work before delivery, so deleted
            // reminders and new quiet hours take effect immediately.
            if rebuild {
                match planner.plan(now).await {
                    Ok(plan) => schedule.replace(plan, now),
                    Err(error) => {
                        let failures = schedule.planning_failed(now);
                        events.emit(
                            CHANNEL,
                            json!({
                                "error": format!(
                                    "Reminder planning failed ({failures} in a row): {}. Keeping the last plan \
                                     ({} reminders) and retrying in {} s.",
                                    error.message,
                                    schedule.plan.len(),
                                    RETRY / 1000
                                ),
                                "failures": failures,
                            }),
                        );
                    }
                }
            }
            let pending = schedule.plan.len();
            let due = schedule.take_due(now);
            let consumed = pending != schedule.plan.len();
            if !due.is_empty() && *enabled.borrow() {
                // Record before showing, so even a restart during delivery
                // cannot repeat the same toast. Keep this file off sync.
                if let Err(error) = store::write_json(&fired_file, &json!(schedule.fired)) {
                    events.emit(
                        CHANNEL,
                        json!({ "error": format!("Reminder delivery skipped: {error}") }),
                    );
                } else {
                    for notice in due {
                        if !*enabled.borrow() {
                            break;
                        }
                        notifier.show(notice);
                    }
                }
            }
            // Deliver recent due work before a wake rebuild drops past
            // entries. Refill after delivery too: plans have a 32-item limit.
            rebuild = clock_changed || now >= schedule.horizon || consumed;
            if rebuild {
                continue;
            }
        } else {
            schedule.plan.clear();
            rebuild = true;
        }
        let wait = if on {
            schedule.wait(now)
        } else {
            Duration::from_secs(60)
        };
        tokio::select! {
            _ = tokio::time::sleep(wait) => {},
            change = changes.recv() => {
                if matches!(change, Err(broadcast::error::RecvError::Closed)) { break; }
                // Lagged means at least one save occurred, so rebuild too.
                rebuild = true;
            },
            preference = enabled.changed() => {
                if preference.is_err() { break; }
                rebuild = true;
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::tests::recorder;
    use std::sync::{Arc, Mutex};
    use tokio::sync::mpsc;

    fn notice(id: u32, at: i64) -> Notice {
        Notice {
            id,
            at,
            title: "Memoria".into(),
            body: "Reminder".into(),
            until: None,
            style: None,
            tone: None,
        }
    }

    #[test]
    fn selects_due_once_and_keeps_future_work() {
        let mut schedule = Schedule::default();
        schedule.replace(vec![notice(1, 1000), notice(2, 2000)], 0);
        assert!(schedule.take_due(999).is_empty());
        assert_eq!(schedule.take_due(1000)[0].id, 1);
        assert_eq!(schedule.wait(1000), Duration::from_millis(1000));
        assert!(schedule.take_due(1000).is_empty());
        assert_eq!(schedule.take_due(2000)[0].id, 2);
    }

    #[test]
    fn deduplicates_after_rebuild_and_restart() {
        let mut schedule = Schedule::default();
        schedule.replace(vec![notice(1, 1000), notice(1, 1000)], 0);
        assert_eq!(schedule.take_due(1000).len(), 1);
        let saved = serde_json::to_string(&schedule.fired).unwrap();
        let mut restarted = Schedule {
            fired: serde_json::from_str(&saved).unwrap(),
            ..Schedule::default()
        };
        restarted.replace(vec![notice(1, 1000)], 1000);
        assert!(restarted.take_due(1001).is_empty());
        assert_eq!(restarted.fired.len(), 1);
        restarted.take_due(1001 + KEEP_FIRED);
        assert!(restarted.fired.is_empty());
    }

    #[test]
    fn skips_stale_work_after_sleep_but_delivers_recent_work() {
        let mut schedule = Schedule::default();
        schedule.replace(vec![notice(1, 1000), notice(2, 1001), notice(3, 300_000)], 0);
        let due = schedule.take_due(1001 + STALE);
        assert_eq!(due.iter().map(|notice| notice.id).collect::<Vec<_>>(), vec![2, 3]);
        assert!(schedule.plan.is_empty());
        assert!(!schedule.fired.contains_key(&1));
    }

    #[test]
    fn delivers_late_work_after_sleep_while_its_deadline_is_still_ahead() {
        let mut schedule = Schedule::default();
        let mut daily = notice(1, 1000);
        daily.until = Some(1000 + 60 * MINUTE);
        let mut missed = notice(2, 1000);
        missed.until = Some(2000);
        schedule.replace(vec![daily, missed], 0);
        let due = schedule.take_due(1000 + 30 * MINUTE);
        assert_eq!(due.iter().map(|notice| notice.id).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn detects_forward_backward_clock_jumps_and_sleep() {
        let mut schedule = Schedule::default();
        let clock = |wall, seconds| Clock {
            wall,
            monotonic: Duration::from_secs(seconds),
        };
        assert!(!schedule.clock_changed(clock(0, 0)));
        assert!(!schedule.clock_changed(clock(60_000, 60)));
        assert!(schedule.clock_changed(clock(3_720_000, 120)));
        assert!(schedule.clock_changed(clock(180_000, 180)));
        assert!(schedule.clock_changed(clock(3_780_000, 3780)));
        assert!(!schedule.clock_changed(clock(3_840_000, 3840)));
    }

    #[test]
    fn replaces_cancelled_work_and_expires_the_horizon_even_for_an_empty_plan() {
        let mut schedule = Schedule::default();
        schedule.replace(vec![notice(1, 1000)], 0);
        schedule.replace(vec![], 500);
        assert!(schedule.take_due(1000).is_empty());
        assert_eq!(schedule.horizon, 500 + HORIZON);
        assert_eq!(schedule.wait(schedule.horizon - 10), Duration::from_millis(10));
        assert_eq!(schedule.wait(500), Duration::from_secs(60));
    }

    #[test]
    fn a_failed_rebuild_keeps_the_last_plan_and_retries_soon() {
        let mut schedule = Schedule::default();
        schedule.replace(vec![notice(1, 1000), notice(2, 100_000)], 0);
        assert_eq!(schedule.planning_failed(500), 1);
        assert_eq!(schedule.planning_failed(600), 2);
        assert_eq!(schedule.plan.len(), 2);
        assert_eq!(schedule.horizon, 600 + RETRY);
        assert_eq!(schedule.wait(600), Duration::from_millis(400));
        // Known reminders still fire while planning is down.
        assert_eq!(schedule.take_due(1000)[0].id, 1);
        assert_eq!(schedule.wait(1000), Duration::from_millis((600 + RETRY - 1000) as u64));
        schedule.replace(vec![notice(2, 100_000)], 20_000);
        assert_eq!(schedule.failures, 0);
    }

    #[test]
    fn reads_plans_from_older_builds() {
        let plan: Vec<Notice> =
            serde_json::from_str(r#"[{"id":7,"title":"T","body":"B","at":5,"gameId":"g"}]"#).unwrap();
        assert_eq!(plan[0].style, None);
        assert_eq!(plan[0].until, None);
    }

    /// Plans from a queue of answers; repeats the last one.
    struct Planner(Mutex<Vec<Result<Vec<Notice>, StatusError>>>);

    impl ReminderPlanner for Planner {
        fn plan(&self, now: i64) -> BoxFuture<'_, Result<Vec<Notice>, StatusError>> {
            let mut answers = self.0.lock().unwrap();
            let answer = if answers.len() > 1 {
                answers.remove(0)
            } else {
                answers[0].clone()
            };
            // Plans are relative to the call, so tests need no fixed clock.
            let answer = answer.map(|plan| {
                plan.into_iter()
                    .map(|mut n| {
                        n.at += now;
                        n
                    })
                    .collect()
            });
            Box::pin(async move { answer })
        }
    }

    #[tokio::test]
    async fn the_loop_shows_each_notice_once_and_reports_failures() {
        let dir = crate::store::scratch("reminders");
        let planner = Planner(Mutex::new(vec![
            Err(StatusError::new(500, "core stopped")),
            Ok(vec![notice(1, 150), notice(2, 60 * MINUTE)]),
        ]));
        let (shown, mut heard) = mpsc::unbounded_channel();
        let (events, log) = recorder();
        let (changes, receiver) = broadcast::channel(4);
        let (enabled, preference) = watch::channel(true);
        let task = tokio::spawn(run(
            planner,
            move |notice: Notice| shown.send(notice.id).unwrap(),
            events,
            receiver,
            preference,
            dir.clone(),
        ));
        // The first plan fails and is reported; a save rebuilds at once.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            log.lock().unwrap()[0].1["error"]
                .as_str()
                .unwrap()
                .contains("core stopped")
        );
        changes.send(()).unwrap();
        let first = tokio::time::timeout(Duration::from_secs(5), heard.recv())
            .await
            .unwrap();
        assert_eq!(first, Some(1));
        let fired = crate::store::read_json(&dir.join(FIRED_FILE)).unwrap();
        assert!(fired["1"].is_i64());
        // Rebuilt plans hand out notice 1 again; it is never shown twice.
        changes.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(heard.try_recv().is_err());
        // Turned off, nothing is planned or shown; closing the channel ends the loop.
        enabled.send(false).unwrap();
        drop(changes);
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_restart_remembers_what_was_already_shown() {
        let dir = crate::store::scratch("reminders-restart");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        crate::store::write_json(&dir.join(FIRED_FILE), &json!({ "9": now, "8": now - KEEP_FIRED - 1 })).unwrap();
        let planner = Planner(Mutex::new(vec![
            Ok(vec![notice(8, -10), notice(9, -10), notice(10, -10)]),
            Ok(vec![]),
        ]));
        let shown = Arc::new(Mutex::new(Vec::new()));
        let seen = shown.clone();
        let (events, _) = recorder();
        let (_changes, receiver) = broadcast::channel(4);
        let (enabled, preference) = watch::channel(true);
        let task = tokio::spawn(run(
            planner,
            move |notice: Notice| seen.lock().unwrap().push(notice.id),
            events,
            receiver,
            preference,
            dir.clone(),
        ));
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(enabled);
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        // 9 was shown just before the restart; 8's record is older than a week and pruned.
        assert_eq!(*shown.lock().unwrap(), vec![8, 10]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
