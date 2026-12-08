//! Device sync over the internet.
//!
//! A phone away from home cannot reach this PC directly, so it leaves its
//! sealed request in a mailbox on a small relay the owner deploys (relay/ in
//! this repository). This loop collects those requests, answers each through
//! the same routes as Wi-Fi sync, and hands the sealed reply back. The relay
//! only ever holds ciphertext: it cannot read data or forge a request, because
//! every packet is sealed to a device paired on the Wi-Fi.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::lan::{Lan, RelayTarget};

/// How long the relay holds a collect request open; a little under the HTTP timeout.
const COLLECT_TIMEOUT: Duration = Duration::from_secs(40);
/// One relayed request gets as long as a Wi-Fi one; `/watch` long-polls up to 23 s.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);
const WATCH_ANSWER_TIMEOUT: Duration = Duration::from_secs(23);
/// The second owner secret, sent beside the bearer token on every mailbox call.
pub const OWNER_HEADER: &str = "X-Memoria-Owner";
/// Empty collects in a row before the loop starts pausing between them.
const IDLE_AFTER: u32 = 3;
/// The pause grows by this much per further empty collect...
const IDLE_STEP: Duration = Duration::from_secs(5);
/// ...up to this. The relay counts a PC offline after 70 s without a collect
/// (PC_FRESH_MS) and a phone waits 25 s for an answer: a 25 s empty collect
/// plus this pause stays far inside the first, and a call that arrives during
/// the pause is still collected with most of the second left to answer it.
const MAX_IDLE_PAUSE: Duration = Duration::from_secs(10);
/// How often a loop with nothing to collect looks again, unless woken sooner.
const IDLE_CHECK: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct Failure {
    state: &'static str,
    message: String,
}

/// The pause before the next collect after `empty` empty collects in a row.
fn idle_pause(empty: u32) -> Option<Duration> {
    empty
        .checked_sub(IDLE_AFTER - 1)
        .filter(|steps| *steps > 0)
        .map(|steps| (IDLE_STEP * steps).min(MAX_IDLE_PAUSE))
}

/// Sleeps for `duration`, or less when `lan.wake_relay()` is called. True when woken.
async fn pause(lan: &Lan, duration: Duration) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(duration) => false,
        _ = lan.relay_woken() => true,
    }
}

/// Runs for the life of the app; spawn it on the shell's tokio runtime. It
/// idles while sync is paused, no relay is set or no device is paired, and
/// pauses between collects while the mailbox stays empty. Saved data
/// (`changes`) and Settings actions wake it at once.
pub async fn run(lan: Lan, mut changes: broadcast::Receiver<()>) {
    let Ok(client) = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent("Memoria relay client")
        .build()
    else {
        return;
    };
    let waker = lan.clone();
    tokio::spawn(async move {
        // Lagged still means data changed; only a closed channel ends this.
        while !matches!(changes.recv().await, Err(broadcast::error::RecvError::Closed)) {
            waker.bump_revision();
            waker.wake_relay();
        }
    });
    let mut backoff = 1;
    let mut empty = 0u32;
    loop {
        let Some(target) = lan.relay_target() else {
            backoff = 1;
            empty = 0;
            pause(&lan, IDLE_CHECK).await;
            continue;
        };
        match collect(&client, &target).await {
            Ok(message) => {
                backoff = 1;
                lan.set_relay_status("connected", None);
                if let Some(message) = message {
                    empty = 0;
                    let (lan, client) = (lan.clone(), client.clone());
                    tokio::spawn(async move { answer(&lan, &client, &target, message).await });
                } else {
                    empty = empty.saturating_add(1);
                    if let Some(duration) = idle_pause(empty)
                        && pause(&lan, duration).await
                    {
                        empty = 0;
                    }
                }
            }
            Err(failure) => {
                lan.set_relay_status(failure.state, Some(failure.message));
                if pause(&lan, Duration::from_secs(backoff)).await {
                    // A settings change may have fixed the problem: retry promptly.
                    backoff = 1;
                } else {
                    backoff = (backoff * 2).min(60);
                }
            }
        }
    }
}

/// Waits for the next request in this PC's mailbox. None when the wait ends empty.
async fn collect(client: &reqwest::Client, target: &RelayTarget) -> Result<Option<Value>, Failure> {
    let response = client
        .get(format!("{}/v1/rooms/{}/next", target.url, target.room))
        .bearer_auth(&target.token)
        .header(OWNER_HEADER, &target.owner)
        .timeout(COLLECT_TIMEOUT + Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| Failure {
            state: "offline",
            message: "The relay cannot be reached. Check the address and this PC's internet connection.".into(),
        })?;
    match response.status().as_u16() {
        200 => response.json::<Value>().await.map(Some).map_err(|_| Failure {
            state: "error",
            message: "The relay sent something unreadable. Deploy the relay from this version of Memoria.".into(),
        }),
        204 => Ok(None),
        403 => Err(Failure {
            state: "error",
            message: "Another PC already answers through this relay mailbox.".into(),
        }),
        404 | 405 => Err(Failure {
            state: "error",
            message: "That address is not a Memoria relay. Check it in Settings.".into(),
        }),
        _ => Err(Failure {
            state: "offline",
            message: "The relay is not answering right now. Memoria keeps trying.".into(),
        }),
    }
}

/// Runs one relayed request and posts the reply, sealed exactly as on Wi-Fi.
async fn answer(lan: &Lan, client: &reqwest::Client, target: &RelayTarget, message: Value) {
    let Some(id) = message
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    else {
        return;
    };
    let path = message.get("path").and_then(Value::as_str).unwrap_or("");
    let body = message.get("body").cloned().unwrap_or(Value::Null);
    let timeout = if path == "/watch" {
        WATCH_ANSWER_TIMEOUT
    } else {
        ANSWER_TIMEOUT
    };
    let (status, body) = match tokio::time::timeout(timeout, lan.relayed(path, body)).await {
        Ok(Ok(body)) => (200, body),
        // The same wording as a Wi-Fi reply: nothing internal leaves the PC.
        Ok(Err(error)) if error.status >= 500 => (
            error.status,
            json!({ "error": "PC sync could not save data. Check the PC and try again." }),
        ),
        Ok(Err(error)) => (error.status, json!({ "error": error.message })),
        Err(_) => (408, json!({ "error": "The request took too long." })),
    };
    let _ = client
        .post(format!("{}/v1/rooms/{}/reply/{id}", target.url, target.room))
        .bearer_auth(&target.token)
        .header(OWNER_HEADER, &target.owner)
        .timeout(Duration::from_secs(30))
        .json(&json!({ "status": status, "body": body }))
        .send()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Locked;
    use crate::lan::tests::{MemoryVault, Phone, lan_with, started};
    use axum::extract::{Request, State};
    use axum::http::HeaderMap;
    use axum::response::{IntoResponse, Response};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use tokio::sync::Notify;

    /// A relay that hands out queued mailbox messages and records replies.
    #[derive(Default)]
    struct MockRelay {
        queue: Mutex<VecDeque<(u16, String)>>,
        replies: Mutex<Vec<(String, HeaderMap, Value)>>,
        replied: Notify,
    }

    async fn relay_route(State(mock): State<Arc<MockRelay>>, request: Request) -> Response {
        let path = request.uri().path().to_string();
        let headers = request.headers().clone();
        if path.contains("/reply/") {
            let bytes = axum::body::to_bytes(request.into_body(), 1 << 20).await.unwrap();
            mock.replies
                .locked()
                .push((path, headers, serde_json::from_slice(&bytes).unwrap()));
            mock.replied.notify_one();
            return axum::http::StatusCode::NO_CONTENT.into_response();
        }
        let next = mock.queue.locked().pop_front();
        match next {
            Some((status, body)) => (axum::http::StatusCode::from_u16(status).unwrap(), body).into_response(),
            None => {
                tokio::time::sleep(Duration::from_millis(20)).await;
                axum::http::StatusCode::NO_CONTENT.into_response()
            }
        }
    }

    async fn mock_relay() -> (Arc<MockRelay>, String) {
        let mock = Arc::new(MockRelay::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = axum::Router::new().fallback(relay_route).with_state(mock.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (mock, base)
    }

    fn target(url: &str) -> RelayTarget {
        RelayTarget {
            url: url.into(),
            room: "room".into(),
            token: "token".into(),
            owner: "owner".into(),
        }
    }

    #[test]
    fn idle_pauses_start_after_three_empty_collects_and_stay_short() {
        assert_eq!(idle_pause(0), None);
        assert_eq!(idle_pause(1), None);
        assert_eq!(idle_pause(2), None);
        assert_eq!(idle_pause(3), Some(Duration::from_secs(5)));
        assert_eq!(idle_pause(4), Some(Duration::from_secs(10)));
        assert_eq!(idle_pause(5), Some(MAX_IDLE_PAUSE));
        assert_eq!(idle_pause(u32::MAX), Some(MAX_IDLE_PAUSE));
        // A 25 s empty collect plus the longest pause keeps the PC well inside
        // the relay's 70 s freshness window.
        assert!(Duration::from_secs(25) + MAX_IDLE_PAUSE < Duration::from_secs(70));
    }

    #[tokio::test]
    async fn collect_reads_each_mailbox_answer() {
        let (mock, base) = mock_relay().await;
        let client = reqwest::Client::new();
        let target = target(&base);
        mock.queue.locked().extend([
            (200, r#"{"id":"1","path":"/hello"}"#.to_string()),
            (403, String::new()),
            (404, String::new()),
            (405, String::new()),
            (500, String::new()),
            (200, "not json".to_string()),
        ]);
        assert_eq!(collect(&client, &target).await.unwrap().unwrap()["id"], "1");
        let states: Vec<(&str, String)> = {
            let mut states = Vec::new();
            for _ in 0..5 {
                let failure = collect(&client, &target).await.unwrap_err();
                states.push((failure.state, failure.message));
            }
            states
        };
        assert_eq!(
            states[0],
            ("error", "Another PC already answers through this relay mailbox.".into())
        );
        assert_eq!(
            states[1].1,
            "That address is not a Memoria relay. Check it in Settings."
        );
        assert_eq!(states[2].0, "error");
        assert_eq!(states[3].0, "offline");
        assert!(states[4].1.contains("unreadable"));
        // An empty queue: the wait ends with nothing.
        assert!(collect(&client, &target).await.unwrap().is_none());
        // Nothing listening at all.
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gone = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        assert_eq!(
            collect(&client, &super::tests::target(&gone)).await.unwrap_err().state,
            "offline"
        );
    }

    #[tokio::test]
    async fn answers_relayed_requests_with_the_mailbox_credentials() {
        let (mock, base) = mock_relay().await;
        let lan = lan_with(Arc::new(MemoryVault::default()));
        let (wifi, code) = started(&lan).await;
        let client = reqwest::Client::new();
        let phone = Phone::new(&lan);
        phone.send(&client, &wifi, "/pair", json!({ "code": code })).await;
        lan.control(&json!({ "action": "relay", "url": base })).await.unwrap();
        let target = lan.relay_target().unwrap();
        mock.queue.locked().extend([
            (200, r#"{"id":"bad id!","path":"/hello"}"#.to_string()),
            (200, r#"{"id":"abc-1","path":"/hello","body":null}"#.to_string()),
            (200, r#"{"id":"abc-2","path":"/pair","body":{}}"#.to_string()),
        ]);
        let (changes, receiver) = broadcast::channel(4);
        let task = tokio::spawn(run(lan.clone(), receiver));
        let replies = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                mock.replied.notified().await;
                if mock.replies.locked().len() >= 2 {
                    break mock.replies.locked().clone();
                }
            }
        })
        .await
        .unwrap();
        let mut replies = replies;
        replies.sort_by(|a, b| a.0.cmp(&b.0));
        // The malformed id never got an answer.
        assert_eq!(replies.len(), 2);
        let (path, headers, hello) = &replies[0];
        assert_eq!(path, &format!("/v1/rooms/{}/reply/abc-1", target.room));
        assert_eq!(headers["authorization"], format!("Bearer {}", target.token).as_str());
        assert_eq!(headers[OWNER_HEADER], target.owner.as_str());
        assert_eq!(hello["status"], 200);
        assert_eq!(hello["body"]["publicKey"], phone.pc.as_str());
        let (_, _, pair) = &replies[1];
        assert_eq!(pair["status"], 403);
        assert!(
            pair["body"]["error"]
                .as_str()
                .unwrap()
                .starts_with("Pair on the same Wi-Fi")
        );
        assert_eq!(lan.status()["relay"]["state"], "connected");

        // Saved data anywhere wakes paired phones waiting on /watch.
        let before = lan.revision();
        changes.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while lan.revision() == before {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        task.abort();
        lan.control(&json!({ "action": "stop" })).await.unwrap();
    }

    #[tokio::test]
    async fn reports_a_refused_mailbox_in_settings() {
        let (mock, base) = mock_relay().await;
        let lan = lan_with(Arc::new(MemoryVault::default()));
        let (wifi, code) = started(&lan).await;
        Phone::new(&lan)
            .send(&reqwest::Client::new(), &wifi, "/pair", json!({ "code": code }))
            .await;
        lan.control(&json!({ "action": "relay", "url": base })).await.unwrap();
        mock.queue.locked().push_back((403, String::new()));
        let task = tokio::spawn(run(lan.clone(), broadcast::channel(1).1));
        let relay = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let status = lan.status();
                if status["relay"]["state"] == "error" {
                    break status["relay"].clone();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(relay["error"], "Another PC already answers through this relay mailbox.");
        task.abort();
        lan.control(&json!({ "action": "stop" })).await.unwrap();
    }
}
