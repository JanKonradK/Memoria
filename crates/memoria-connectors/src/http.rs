//! The requests the connectors make, as plain values, and the host's way of sending them.
//!
//! Builders return a [`Request`]; the host sends it with its own HTTP client through [`Transport`]
//! and hands back the [`Response`]. A header marked sensitive (a cookie, a token, a signature) never
//! reaches `Debug` output, and neither does a URL's query, which can carry an authkey.

use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Header {
    /// Lowercase, as HTTP/2 sends it.
    pub name: &'static str,
    pub value: String,
    /// A secret: the host should mark it sensitive in its own client too.
    pub sensitive: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<Header>,
    /// A JSON body, for a POST.
    pub body: Option<String>,
    /// How long the whole exchange may take.
    pub timeout: Duration,
}

impl Request {
    pub fn get(url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            method: Method::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout,
        }
    }

    /// A POST with a JSON body.
    pub fn post(url: impl Into<String>, body: String, timeout: Duration) -> Self {
        Self {
            body: Some(body),
            method: Method::Post,
            ..Self::get(url, timeout)
        }
        .header("content-type", "application/json")
    }

    /// Sets a header, replacing any earlier value.
    pub fn header(self, name: &'static str, value: impl Into<String>) -> Self {
        self.put(name, value.into(), false)
    }

    /// Sets a secret header, replacing any earlier value.
    pub fn secret(self, name: &'static str, value: impl Into<String>) -> Self {
        self.put(name, value.into(), true)
    }

    fn put(mut self, name: &'static str, value: String, sensitive: bool) -> Self {
        self.headers.retain(|header| header.name != name);
        self.headers.push(Header { name, value, sensitive });
        self
    }

    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| header.name == name)
            .map(|header| header.value.as_str())
    }

    pub fn is_sensitive(&self, name: &str) -> bool {
        self.headers
            .iter()
            .any(|header| header.name == name && header.sensitive)
    }
}

impl fmt::Debug for Header {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.sensitive {
            "Sensitive"
        } else {
            self.value.as_str()
        };
        write!(f, "{}: {value}", self.name)
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let url = match self.url.split_once('?') {
            Some((base, _)) => format!("{base}?…"),
            None => self.url.clone(),
        };
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &url)
            .field("headers", &self.headers)
            .field("body", &self.body.as_ref().map(|_| "…"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
        }
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

/// The request never got an answer: no connection, a timeout, a refused TLS handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportError;

/// The host's HTTP client.
pub trait Transport {
    fn send(&self, request: Request) -> impl Future<Output = Result<Response, TransportError>> + Send;

    /// Waits between pages of a long read, so a server is not hammered. A host without a timer may skip it.
    fn pause(&self, _duration: Duration) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
}

/// Runs two futures side by side on one task.
pub(crate) async fn join<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let (mut a, mut b) = (pin!(a), pin!(b));
    let (mut left, mut right) = (None, None);
    poll_fn(|cx| {
        if left.is_none()
            && let Poll::Ready(out) = a.as_mut().poll(cx)
        {
            left = Some(out);
        }
        if right.is_none()
            && let Poll::Ready(out) = b.as_mut().poll(cx)
        {
            right = Some(out);
        }
        match (left.take(), right.take()) {
            (Some(l), Some(r)) => Poll::Ready((l, r)),
            (l, r) => {
                (left, right) = (l, r);
                Poll::Pending
            }
        }
    })
    .await
}

/// A future being joined, and its output once it is ready.
type Slot<F> = (std::pin::Pin<Box<F>>, Option<<F as Future>::Output>);

/// Runs futures side by side on one task, keeping their order.
pub(crate) async fn join_all<F: Future>(futures: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut slots: Vec<Slot<F>> = futures.into_iter().map(|future| (Box::pin(future), None)).collect();
    poll_fn(|cx| {
        let mut pending = false;
        for (future, out) in &mut slots {
            if out.is_none() {
                match future.as_mut().poll(cx) {
                    Poll::Ready(value) => *out = Some(value),
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending { Poll::Pending } else { Poll::Ready(()) }
    })
    .await;
    slots.into_iter().filter_map(|(_, out)| out).collect()
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
pub(crate) mod testing {
    //! A transport that answers from a script, for the flows' tests.

    use std::sync::Mutex;
    use std::task::{Context, Waker};

    use super::*;

    pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    /// Answers each request with the first rule whose URL fragment it contains, and records it.
    #[derive(Default)]
    pub(crate) struct Script {
        rules: Vec<(String, Result<Response, TransportError>)>,
        pub(crate) sent: Mutex<Vec<Request>>,
    }

    impl Script {
        pub(crate) fn on(mut self, fragment: &str, status: u16, body: Value) -> Self {
            self.rules
                .push((fragment.into(), Ok(Response::new(status, body.to_string()))));
            self
        }

        pub(crate) fn offline(mut self, fragment: &str) -> Self {
            self.rules.push((fragment.into(), Err(TransportError)));
            self
        }

        pub(crate) fn urls(&self) -> Vec<String> {
            self.sent
                .lock()
                .unwrap()
                .iter()
                .map(|request| request.url.clone())
                .collect()
        }
    }

    impl Transport for Script {
        async fn send(&self, request: Request) -> Result<Response, TransportError> {
            let answer = self
                .rules
                .iter()
                .find(|(fragment, _)| request.url.contains(fragment.as_str()))
                .map_or(Err(TransportError), |(_, answer)| answer.clone());
            self.sent.lock().unwrap().push(request);
            answer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::block_on;
    use super::*;

    #[test]
    fn debug_hides_secrets_and_queries() {
        let request = Request::get("https://example.com/log?authkey=SECRET", Duration::from_secs(1))
            .secret("cookie", "ltoken_v2=SECRET")
            .header("accept", "application/json");
        let shown = format!("{request:?}");
        assert!(!shown.contains("SECRET"), "{shown}");
        assert!(shown.contains("cookie: Sensitive") && shown.contains("accept: application/json"));
        assert!(request.is_sensitive("cookie") && !request.is_sensitive("accept"));
        let post =
            Request::post("https://example.com", "{}".into(), Duration::ZERO).header("content-type", "text/plain");
        assert_eq!(post.header_value("content-type"), Some("text/plain"));
        assert_eq!(post.headers.len(), 1);
    }

    #[test]
    fn joins_run_side_by_side() {
        assert_eq!(block_on(join(async { 1 }, async { "a" })), (1, "a"));
        assert_eq!(block_on(join_all((0..3).map(|n| async move { n * 2 }))), [0, 2, 4]);
        assert!(Response::new(204, "").is_success() && !Response::new(500, "").is_success());
    }
}
