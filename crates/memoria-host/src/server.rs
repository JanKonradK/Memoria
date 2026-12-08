//! The loopback server on 127.0.0.1.
//!
//! Every shell keeps two routes: `/api/browser-connect`, where the Browser
//! Connect helper hands over a sign-in, and `/api/calendar`, the cached event
//! calendar. The 0.9.x window adds a [`WindowBridge`]: it serves `app/dist`
//! and backs `/api/state`, `/api/sync`, `/api/events`, `/api/devices`,
//! `/api/firewall` and `/api/update`. A native shell leaves the bridge out and
//! those routes answer 404.
//!
//! The port must stay the same between launches: the window's storage is
//! scoped to its origin. `/api/*` answers only the bearer token minted fresh
//! each run; it is never on disk.

use std::convert::Infallible;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use memoria_sync::http::{read_body, read_json};
use memoria_sync::{Lan, MAX_STATE_BYTES};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::locks::Locked;
use crate::{BoxFuture, StatusError, SyncStore, update};

/// The window's commands are granted to these origins only (capabilities/main.json); keep them in step.
pub const PORTS: [u16; 3] = [17817, 17818, 17819];
pub const CALENDAR_URL: &str = "https://raw.githubusercontent.com/JanKonradK/Memoria/main/app/public/events.json";
const CALENDAR_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_CALENDAR_BYTES: usize = 524_288;
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' http://ipc.localhost ipc:; font-src 'self' data:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// The browser helper's request body is small: a provider, a code and a few cookies.
const MAX_BROWSER_CONNECT_BYTES: usize = 16 * 1024;
pub const BROWSER_CONNECT_PATH: &str = "/api/browser-connect";

/// A browser extension's own origin, and nothing else: no web page, file or opaque origin.
pub fn extension_origin(origin: &str) -> bool {
    let Some(host) = ["chrome-extension://", "moz-extension://", "edge-extension://"]
        .iter()
        .find_map(|scheme| origin.strip_prefix(scheme))
    else {
        return false;
    };
    !host.is_empty()
        && host.len() <= 128
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

/// Binds the first free port in the fixed list, always in the same order.
pub async fn bind(ports: &[u16]) -> Result<TcpListener, String> {
    let mut busy = Vec::new();
    for port in ports {
        match TcpListener::bind(("127.0.0.1", *port)).await {
            Ok(listener) => return Ok(listener),
            Err(_) => busy.push(port.to_string()),
        }
    }
    Err(format!(
        "Ports {} are all in use by other programs. Close them, then open Memoria again.",
        busy.join(", ")
    ))
}

/// Hashes of the inline scripts in index.html, so the policy allows exactly those.
pub fn inline_script_hashes(html: &str) -> Vec<String> {
    let html = html.replace("\r\n", "\n").replace('\r', "\n");
    let lower = html.to_ascii_lowercase();
    let mut hashes = Vec::new();
    let mut from = 0;
    while let Some(start) = lower[from..].find("<script").map(|i| i + from) {
        let Some(tag_end) = lower[start..].find('>').map(|i| i + start) else {
            break;
        };
        let Some(close) = lower[tag_end..].find("</script>").map(|i| i + tag_end) else {
            break;
        };
        let tag = &lower[start..tag_end];
        if !tag.contains(" src=") {
            let body = &html[tag_end + 1..close];
            let digest = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(body.as_bytes()));
            hashes.push(format!("'sha256-{digest}'"));
        }
        from = close + 9;
    }
    hashes
}

/// Signs the Browser Connect helper in: checks and spends the one-time code,
/// then connects with the cookies it sent. 0.9.x: the connectors in Tauri's app state.
pub trait BrowserConnect: Send + Sync + 'static {
    /// The helper's JSON body, `{ provider, code, cookies }`. Ok is the 200
    /// reply; Err the status and the sentence the helper shows.
    fn connect(&self, body: Value) -> BoxFuture<'_, Result<Value, StatusError>>;
}

/// A fixed page with its own, narrower policy: 0.9.x's snip window page and script.
#[derive(Clone, Copy, Debug)]
pub struct StaticPage {
    pub path: &'static str,
    pub body: &'static str,
    pub content_type: &'static str,
    pub policy: &'static str,
}

/// The 0.9.x window's routes, backed by the same services as the native shell.
pub struct WindowBridge {
    /// `app/dist`, served as the window's page.
    pub dist: PathBuf,
    /// The install root, for `/api/update`.
    pub root: PathBuf,
    pub update_paths: update::Paths,
    /// `/api/state` and `/api/sync`.
    pub store: Arc<dyn SyncStore>,
    /// `/api/devices`.
    pub lan: Lan,
    /// Every save, pushed to `/api/events`.
    pub changes: broadcast::Sender<()>,
    pub pages: Vec<StaticPage>,
}

/// The fetched calendar, cached for 15 minutes.
struct Calendar {
    url: String,
    cache: Mutex<Option<(Instant, Value)>>,
}

impl Calendar {
    async fn get(&self) -> Option<Value> {
        let cached = self.cache.locked().clone();
        if let Some((_, payload)) = cached.filter(|(at, _)| at.elapsed() < CALENDAR_TTL) {
            return Some(payload);
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .ok()?;
        let mut response = client.get(&self.url).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_CALENDAR_BYTES {
                return None;
            }
        }
        let payload = serde_json::from_slice::<Value>(&bytes).ok()?;
        *self.cache.locked() = Some((Instant::now(), payload.clone()));
        Some(payload)
    }
}

pub struct Server {
    pub port: u16,
    pub token: String,
    policy: String,
    calendar: Calendar,
    /// Attached once the connectors exist, so the browser helper can reach them.
    browser: Mutex<Option<Arc<dyn BrowserConnect>>>,
    window: Option<WindowBridge>,
}

impl Server {
    /// The routes every shell keeps: `/api/browser-connect` and `/api/calendar`.
    pub fn new(port: u16, token: String) -> Self {
        Self {
            port,
            token,
            policy: CONTENT_SECURITY_POLICY.to_string(),
            calendar: Calendar {
                url: CALENDAR_URL.to_string(),
                cache: Mutex::new(None),
            },
            browser: Mutex::new(None),
            window: None,
        }
    }

    /// Adds the 0.9.x window's routes. Fails when `dist` has no index.html.
    pub fn with_window(mut self, window: WindowBridge) -> Result<Self, String> {
        let html = std::fs::read_to_string(window.dist.join("index.html")).map_err(|_| {
            format!(
                "This install is missing app/dist. Download Memoria again from https://github.com/{}/releases/latest.",
                update::REPO
            )
        })?;
        let hashes = inline_script_hashes(&html);
        self.policy =
            CONTENT_SECURITY_POLICY.replace("script-src 'self'", &format!("script-src 'self' {}", hashes.join(" ")));
        self.window = Some(window);
        Ok(self)
    }

    /// Fetches the calendar from another address: a mirror, or a test server.
    pub fn with_calendar_url(mut self, url: impl Into<String>) -> Self {
        self.calendar.url = url.into();
        self
    }

    pub fn set_browser_connect(&self, handler: Arc<dyn BrowserConnect>) {
        *self.browser.locked() = Some(handler);
    }

    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Serves until the listener fails; spawn it on the shell's tokio runtime.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        let router = Router::new().fallback(handle).with_state(self);
        let _ = axum::serve(listener, router).await;
    }

    fn json(&self, status: u16, body: &Value) -> Response {
        self.raw_json(status, body.to_string())
    }

    fn raw_json(&self, status: u16, body: String) -> Response {
        (
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            [
                (header::CONTENT_TYPE, "application/json; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response()
    }

    fn error(&self, status: u16, message: &str) -> Response {
        self.json(status, &json!({ "error": message }))
    }

    async fn route(&self, request: Request) -> Response {
        let headers = request.headers();
        let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
        if host != format!("127.0.0.1:{}", self.port) && host != format!("localhost:{}", self.port) {
            return self.error(421, &format!("Host must be 127.0.0.1:{0} or localhost:{0}.", self.port));
        }
        let Some(path) = percent_decode(request.uri().path()) else {
            return self.error(400, "Malformed request URL.");
        };
        if let Some(page) = self
            .window
            .as_ref()
            .and_then(|w| w.pages.iter().find(|p| p.path == path))
        {
            return static_page(page);
        }
        // The browser helper has no bearer token: it proves itself with the
        // one-time code Memoria shows, from an extension origin only.
        if path == BROWSER_CONNECT_PATH {
            return self.browser_connect(request).await;
        }
        let is_api = path == "/api" || path.starts_with("/api/");
        if !is_api {
            return match &self.window {
                Some(window) => self.serve_file(&window.dist, &path),
                None => self.error(404, "Route not found."),
            };
        }

        // One test, so an unauthenticated caller never reaches a route by naming one the API lacks.
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or("");
        if !crate::store::secret_equals(bearer, &self.token) {
            let mut response = self.error(401, "A valid Memoria desktop bearer token is required.");
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer realm=\"Memoria desktop\""),
            );
            return response;
        }
        let method = request.method().clone();
        if [Method::POST, Method::PUT, Method::PATCH, Method::DELETE].contains(&method) {
            let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
            let site = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok());
            if origin != Some(format!("http://{host}").as_str()) || site != Some("same-origin") {
                return self.error(403, "Unsafe API requests must come from this exact loopback origin.");
            }
        }
        match (&method, path.as_str(), &self.window) {
            (&Method::GET, "/api/calendar", _) => self.calendar().await,
            (_, _, Some(window)) => self.window_route(window, method, &path, request).await,
            _ => self.error(404, "API route not found."),
        }
    }

    async fn window_route(&self, window: &WindowBridge, method: Method, path: &str, request: Request) -> Response {
        match (method, path) {
            (Method::GET, "/api/events") => events(&window.changes),
            (Method::GET, "/api/state") => match window.store.read().await {
                Ok(state) => self.raw_json(200, format!("{{\"state\":{state}}}")),
                Err(error) => self.error(500, &error.message),
            },
            (Method::POST, "/api/sync") => {
                let headers = request.headers().clone();
                let body = match read_body(&headers, request.into_body(), MAX_STATE_BYTES).await {
                    Ok(body) => body,
                    Err(error) => return self.error(error.status, &error.message),
                };
                match window.store.merge(body, Box::new(|| true)).await {
                    Ok(state) => self.raw_json(200, format!("{{\"state\":{state}}}")),
                    Err(error) => self.error(error.status, &error.message),
                }
            }
            (Method::GET, "/api/devices") => self.json(200, &window.lan.status()),
            (Method::POST, "/api/devices") => {
                let headers = request.headers().clone();
                let result = match read_json(&headers, request.into_body(), 1024).await {
                    Ok(body) => window.lan.control(&body).await,
                    Err(error) => Err(error),
                };
                match result {
                    Ok(status) => self.json(200, &status),
                    Err(error) => self.error(error.status, &error.message),
                }
            }
            (Method::GET, "/api/firewall") => {
                let status = tokio::task::spawn_blocking(crate::firewall::check)
                    .await
                    .unwrap_or_else(|_| json!({ "supported": false }));
                self.json(200, &status)
            }
            (Method::POST, "/api/firewall") => {
                let headers = request.headers().clone();
                if let Err(error) = read_json(&headers, request.into_body(), 1024).await {
                    return self.error(error.status, &error.message);
                }
                let result = tokio::task::spawn_blocking(move || {
                    let outcome = crate::firewall::allow();
                    let mut status = crate::firewall::check();
                    status["outcome"] = json!(outcome);
                    status
                })
                .await
                .unwrap_or_else(|_| json!({ "supported": false, "outcome": "failed" }));
                self.json(200, &result)
            }
            (Method::GET, "/api/update") => self.json(200, &update::status(&window.root, &window.update_paths)),
            _ => self.error(404, "API route not found."),
        }
    }

    async fn browser_connect(&self, request: Request) -> Response {
        let origin = request
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .filter(|o| extension_origin(o))
            .map(str::to_string);
        let Some(origin) = origin else {
            return self.error(403, "Only the Memoria Browser Connect helper may call this.");
        };
        let mut response = match *request.method() {
            Method::OPTIONS => StatusCode::NO_CONTENT.into_response(),
            Method::POST => self.browser_connect_post(request).await,
            _ => self.error(405, "Use POST."),
        };
        let headers = response.headers_mut();
        if let Ok(origin) = HeaderValue::from_str(&origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("POST, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("content-type"),
        );
        headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("60"));
        headers.insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static("x-memoria"),
        );
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        response
    }

    async fn browser_connect_post(&self, request: Request) -> Response {
        let headers = request.headers().clone();
        let body = match read_json(&headers, request.into_body(), MAX_BROWSER_CONNECT_BYTES).await {
            Ok(body) => body,
            Err(error) => return self.error(error.status, &error.message),
        };
        let Some(handler) = self.browser.locked().clone() else {
            return self.error(503, "Memoria is still starting. Try again in a moment.");
        };
        match handler.connect(body).await {
            Ok(reply) => self.json(200, &reply),
            Err(error) => self.error(error.status, &error.message),
        }
    }

    async fn calendar(&self) -> Response {
        match self.calendar.get().await {
            Some(payload) => self.json(200, &payload),
            None => self.error(
                502,
                "Calendar updates are unavailable. Your saved calendar is unchanged.",
            ),
        }
    }

    fn serve_file(&self, dist: &Path, path: &str) -> Response {
        if path.contains('\0') || path.contains(':') {
            return self.error(403, "Path is outside the app.");
        }
        let relative = Path::new(path.trim_start_matches('/'));
        if relative.components().any(|c| !matches!(c, Component::Normal(_))) {
            return self.error(403, "Path is outside the app.");
        }
        let mut file = dist.join(relative);
        if file.is_dir() {
            file = file.join("index.html");
        }
        if file.is_file() {
            let inside = match (dist.canonicalize(), file.canonicalize()) {
                (Ok(root), Ok(target)) => target.starts_with(root),
                _ => false,
            };
            if !inside {
                return self.error(403, "Path is outside the app.");
            }
        } else {
            // The app routes on the client, so unknown paths get the app itself.
            file = dist.join("index.html");
        }
        match std::fs::read(&file) {
            Ok(body) => (
                StatusCode::OK,
                [(header::CONTENT_TYPE, mime(&file)), (header::CACHE_CONTROL, "no-cache")],
                body,
            )
                .into_response(),
            Err(_) => self.error(404, "File is unavailable."),
        }
    }
}

/// A ping whenever the state file changes, so open windows pull right away.
fn events(changes: &broadcast::Sender<()>) -> Response {
    let first = tokio_stream::once(Ok::<_, Infallible>(Event::default().retry(Duration::from_secs(2))));
    let pings = BroadcastStream::new(changes.subscribe()).filter_map(|change| {
        change
            .ok()
            .map(|_| Ok::<_, Infallible>(Event::default().data("changed")))
    });
    let mut response = Sse::new(first.chain(pings))
        .keep_alive(KeepAlive::default())
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

async fn handle(State(server): State<Arc<Server>>, request: Request) -> Response {
    let mut response = server.route(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=(), payment=()",
        ),
        ("x-memoria", "1"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // A route with its own, narrower policy (the snip page) keeps it.
    if !headers.contains_key("content-security-policy")
        && let Ok(policy) = HeaderValue::from_str(&server.policy)
    {
        headers.insert("content-security-policy", policy);
    }
    response
}

fn static_page(page: &StaticPage) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, page.content_type),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, page.policy),
        ],
        page.body,
    )
        .into_response()
}

fn mime(file: &Path) -> &'static str {
    match file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("webmanifest") => "application/manifest+json; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn percent_decode(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dpapi::Plaintext;
    use crate::store::DevicesFile;

    const SNIP: StaticPage = StaticPage {
        path: "/__memoria-snip.html",
        body: "<p>snip</p>",
        content_type: "text/html; charset=utf-8",
        policy: "default-src 'none'; script-src 'self'; img-src 'self' data:",
    };

    /// The data service: keeps the state; refuses documents from a newer app.
    struct Store(Mutex<Value>);

    impl SyncStore for Store {
        fn read(&self) -> BoxFuture<'_, Result<String, StatusError>> {
            Box::pin(async move { Ok(self.0.locked().to_string()) })
        }
        fn merge(
            &self,
            body: String,
            _authorized: Box<dyn Fn() -> bool + Send>,
        ) -> BoxFuture<'_, Result<String, StatusError>> {
            Box::pin(async move {
                let body: Value = serde_json::from_str(&body).map_err(|_| StatusError::new(400, "Bad body."))?;
                if body["state"]["schemaVersion"].as_u64() > Some(14) {
                    return Err(StatusError::new(426, "Update Memoria to open this data."));
                }
                *self.0.locked() = body["state"].clone();
                Ok(self.0.locked().to_string())
            })
        }
    }

    /// Accepts code "ABCDEF" for HoYoLAB and SKPORT, as the connectors would.
    struct Connectors;

    impl BrowserConnect for Connectors {
        fn connect(&self, body: Value) -> BoxFuture<'_, Result<Value, StatusError>> {
            Box::pin(async move {
                let provider = body["provider"].as_str().filter(|p| ["hoyolab", "skport"].contains(p));
                let Some(provider) = provider else {
                    return Err(StatusError::new(400, "Choose HoYoLAB or SKPORT."));
                };
                if body["code"] != "ABCDEF" {
                    return Err(StatusError::new(401, "That code has expired."));
                }
                Ok(json!({ "ok": true, "provider": provider, "rolesCount": 1 }))
            })
        }
    }

    async fn start(server: Server) -> (Arc<Server>, String) {
        let listener = bind(&[0]).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = Arc::new(Server { port, ..server });
        tokio::spawn(server.clone().serve(listener));
        (server, format!("http://127.0.0.1:{port}"))
    }

    async fn window_server(dir: &Path) -> (Arc<Server>, String, broadcast::Sender<()>) {
        let dist = dir.join("dist");
        std::fs::create_dir_all(dist.join("assets")).unwrap();
        std::fs::write(
            dist.join("index.html"),
            "<html><head><script>x()</script></head></html>",
        )
        .unwrap();
        std::fs::write(dist.join("assets/app.js"), "console.log(1)").unwrap();
        std::fs::write(dir.join("secret.txt"), "no").unwrap();
        let (changes, _) = broadcast::channel(8);
        let store: Arc<dyn SyncStore> = Arc::new(Store(Mutex::new(json!({ "schemaVersion": 14, "games": [] }))));
        let lan = Lan::new(Arc::new(DevicesFile::new(dir, Arc::new(Plaintext))), store.clone(), 0);
        let window = WindowBridge {
            dist,
            root: dir.to_path_buf(),
            update_paths: update::Paths::new(dir),
            store,
            lan,
            changes: changes.clone(),
            pages: vec![SNIP],
        };
        let server = Server::new(0, crate::store::new_token()).with_window(window).unwrap();
        let (server, base) = start(server).await;
        (server, base, changes)
    }

    #[test]
    fn hashes_only_inline_scripts() {
        let html = "<head><script>a()</script><script type=\"module\" src=\"/x.js\"></script>\r\n<script>b()\r\n</script></head>";
        let hashes = inline_script_hashes(html);
        assert_eq!(hashes.len(), 2);
        let expected = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(b"b()\n"));
        assert_eq!(hashes[1], format!("'sha256-{expected}'"));
    }

    #[test]
    fn decodes_paths() {
        assert_eq!(percent_decode("/a%20b").as_deref(), Some("/a b"));
        assert_eq!(percent_decode("/%zz"), None);
        assert_eq!(percent_decode("/%2"), None);
    }

    #[test]
    fn a_missing_app_folder_is_a_clear_error() {
        let dir = crate::store::scratch("server-missing");
        let (changes, _) = broadcast::channel(1);
        let store: Arc<dyn SyncStore> = Arc::new(Store(Mutex::new(json!({}))));
        let window = WindowBridge {
            dist: dir.join("dist"),
            root: dir.clone(),
            update_paths: update::Paths::new(&dir),
            lan: Lan::new(Arc::new(DevicesFile::new(&dir, Arc::new(Plaintext))), store.clone(), 0),
            store,
            changes,
            pages: Vec::new(),
        };
        let error = Server::new(1, "t".into()).with_window(window).err().unwrap();
        assert!(error.contains("missing app/dist"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn browser_connect_accepts_extension_origins_only() {
        assert!(extension_origin("chrome-extension://abcdefghijklmnopabcdefghijklmnop"));
        assert!(extension_origin("moz-extension://1b2c3d4e-0000-4000-8000-123456789abc"));
        assert!(extension_origin("edge-extension://abc"));
        for bad in [
            "",
            "null",
            "http://127.0.0.1:17817",
            "https://www.hoyolab.com",
            "file://",
            "chrome-extension://",
            "chrome-extension://abc def",
            "chrome-extension://abc/evil",
            "xchrome-extension://abc",
        ] {
            assert!(!extension_origin(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn browser_connect_needs_an_extension_and_a_live_handler() {
        let (server, base) = start(Server::new(0, crate::store::new_token())).await;
        let client = reqwest::Client::new();
        let url = format!("{base}{BROWSER_CONNECT_PATH}");
        let body = json!({ "provider": "hoyolab", "code": "ABCDEF", "cookies": "ltuid_v2=1" });
        for origin in [
            None,
            Some("https://www.hoyolab.com"),
            Some("null"),
            Some("http://127.0.0.1:1"),
        ] {
            let mut request = client.post(&url).json(&body);
            if let Some(origin) = origin {
                request = request.header("origin", origin);
            }
            let response = request.send().await.unwrap();
            assert_eq!(response.status(), 403);
            assert!(response.headers().get("access-control-allow-origin").is_none());
        }
        let extension = "chrome-extension://abcdefghijklmnop";
        let preflight = client
            .request(Method::OPTIONS, &url)
            .header("origin", extension)
            .header("access-control-request-method", "POST")
            .send()
            .await
            .unwrap();
        assert_eq!(preflight.status(), 204);
        assert_eq!(preflight.headers()["access-control-allow-origin"], extension);
        assert_eq!(preflight.headers()["access-control-allow-methods"], "POST, OPTIONS");
        assert_eq!(preflight.headers()["access-control-allow-headers"], "content-type");
        assert_eq!(preflight.headers()["access-control-expose-headers"], "x-memoria");
        assert_eq!(preflight.headers()["vary"], "Origin");
        let get = client.get(&url).header("origin", extension).send().await.unwrap();
        assert_eq!(get.status(), 405);
        // Without connectors yet there is nobody to hand the cookies to.
        let early = client
            .post(&url)
            .header("origin", extension)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(early.status(), 503);
        assert_eq!(early.headers()["access-control-allow-origin"], extension);
        let text = client
            .post(&url)
            .header("origin", extension)
            .header("content-type", "text/plain")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(text.status(), 415);
        let huge = json!({ "cookies": "x".repeat(MAX_BROWSER_CONNECT_BYTES) });
        let large = client
            .post(&url)
            .header("origin", extension)
            .json(&huge)
            .send()
            .await
            .unwrap();
        assert_eq!(large.status(), 413);

        server.set_browser_connect(Arc::new(Connectors));
        let unknown = client
            .post(&url)
            .header("origin", extension)
            .json(&json!({ "provider": "other" }))
            .send()
            .await
            .unwrap();
        assert_eq!(unknown.status(), 400);
        let expired = client
            .post(&url)
            .header("origin", extension)
            .json(&json!({ "provider": "skport", "code": "nope" }))
            .send()
            .await
            .unwrap();
        assert_eq!(expired.status(), 401);
        assert_eq!(
            expired.json::<Value>().await.unwrap()["error"],
            "That code has expired."
        );
        let connected = client
            .post(&url)
            .header("origin", extension)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(connected.status(), 200);
        assert_eq!(connected.headers()["x-memoria"], "1");
        assert_eq!(connected.json::<Value>().await.unwrap()["provider"], "hoyolab");
    }

    #[tokio::test]
    async fn a_native_shell_keeps_only_browser_connect_and_the_calendar() {
        let calendar = Arc::new(Mutex::new((200u16, r#"{"events":[1]}"#.to_string())));
        let served = calendar.clone();
        let feed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let feed_url = format!("http://{}/events.json", feed.local_addr().unwrap());
        let router = Router::new().fallback(move || {
            let served = served.clone();
            async move {
                let (status, body) = served.locked().clone();
                (StatusCode::from_u16(status).unwrap(), body)
            }
        });
        tokio::spawn(async move { axum::serve(feed, router).await.unwrap() });
        let (server, base) = start(Server::new(0, crate::store::new_token()).with_calendar_url(&feed_url)).await;
        let client = reqwest::Client::new();

        let page = client.get(format!("{base}/")).send().await.unwrap();
        assert_eq!(page.status(), 404);
        assert_eq!(page.headers()["content-security-policy"], CONTENT_SECURITY_POLICY);
        assert_eq!(
            client
                .get(format!("{base}/api/calendar"))
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
        for route in [
            "/api/state",
            "/api/events",
            "/api/devices",
            "/api/update",
            "/api/firewall",
        ] {
            let response = client
                .get(format!("{base}{route}"))
                .bearer_auth(&server.token)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 404, "{route}");
        }
        let get = |token: &str| {
            client
                .get(format!("{base}/api/calendar"))
                .bearer_auth(token.to_string())
                .send()
        };
        let fetched = get(&server.token).await.unwrap();
        assert_eq!(fetched.status(), 200);
        assert_eq!(fetched.json::<Value>().await.unwrap()["events"][0], 1);
        // Cached for 15 minutes: an outage upstream does not reach the app.
        calendar.locked().0 = 500;
        assert_eq!(get(&server.token).await.unwrap().status(), 200);
        *server.calendar.cache.locked() = None;
        let unavailable = get(&server.token).await.unwrap();
        assert_eq!(unavailable.status(), 502);
        assert!(
            unavailable.json::<Value>().await.unwrap()["error"]
                .as_str()
                .unwrap()
                .contains("unchanged")
        );
        *calendar.locked() = (200, "x".repeat(MAX_CALENDAR_BYTES + 1));
        assert_eq!(get(&server.token).await.unwrap().status(), 502);
        assert_eq!(get("wrong").await.unwrap().status(), 401);
    }

    #[tokio::test]
    async fn serves_the_app_and_guards_the_api() {
        let dir = crate::store::scratch("server");
        let (server, base, changes) = window_server(&dir).await;
        let client = reqwest::Client::new();

        let page = client.get(format!("{base}/some/route")).send().await.unwrap();
        assert_eq!(page.status(), 200);
        assert!(
            page.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("'sha256-")
        );
        assert_eq!(page.headers()["x-frame-options"], "DENY");
        assert!(page.text().await.unwrap().contains("x()"));
        let script = client.get(format!("{base}/assets/app.js")).send().await.unwrap();
        assert_eq!(script.headers()["content-type"], "text/javascript; charset=utf-8");
        let escape = client.get(format!("{base}/..%5csecret.txt")).send().await.unwrap();
        assert_eq!(escape.status(), 403);
        let snip = client.get(format!("{base}{}", SNIP.path)).send().await.unwrap();
        assert_eq!(snip.headers()["content-security-policy"], SNIP.policy);
        assert_eq!(snip.headers()["cache-control"], "no-store");
        assert_eq!(snip.text().await.unwrap(), SNIP.body);

        let state = client.get(format!("{base}/api/state")).send().await.unwrap();
        assert_eq!(state.status(), 401);
        assert_eq!(state.headers()["www-authenticate"], "Bearer realm=\"Memoria desktop\"");
        let state = client
            .get(format!("{base}/api/state"))
            .bearer_auth(&server.token)
            .send()
            .await
            .unwrap();
        assert_eq!(state.status(), 200);
        assert_eq!(state.headers()["content-type"], "application/json; charset=utf-8");
        let state: Value = state.json().await.unwrap();
        assert_eq!(state["state"]["schemaVersion"], 14);

        // A write from another site is refused even with the token.
        let foreign = client
            .post(format!("{base}/api/sync"))
            .bearer_auth(&server.token)
            .header("origin", "https://example.com")
            .json(&state)
            .send()
            .await
            .unwrap();
        assert_eq!(foreign.status(), 403);
        let write = |path: &str, body: Vec<u8>, content_type: &'static str| {
            client
                .post(format!("{base}{path}"))
                .bearer_auth(&server.token)
                .header("origin", base.as_str())
                .header("sec-fetch-site", "same-origin")
                .header("content-type", content_type)
                .body(body)
                .send()
        };
        let synced = write("/api/sync", state.to_string().into_bytes(), "application/json")
            .await
            .unwrap();
        assert_eq!(synced.status(), 200);
        assert_eq!(synced.json::<Value>().await.unwrap()["state"]["games"], json!([]));

        let wrong_host = client
            .get(format!("{base}/"))
            .header("host", "evil.test")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_host.status(), 421);

        // An unknown API route never falls through to the app page.
        let unknown = client
            .get(format!("{base}/api/nothing"))
            .bearer_auth(&server.token)
            .send()
            .await
            .unwrap();
        assert_eq!(unknown.status(), 404);
        assert_eq!(unknown.json::<Value>().await.unwrap()["error"], "API route not found.");

        assert_eq!(
            write("/api/sync", b"{}".to_vec(), "text/plain").await.unwrap().status(),
            415
        );
        // Prove rejection before upload. Sending the body races the early 413
        // against a Windows socket write error when the server closes it.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", server.port))
            .await
            .unwrap();
        let headers = format!(
            "POST /api/sync HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nOrigin: {base}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            server.port,
            server.token,
            MAX_STATE_BYTES + 10
        );
        socket.write_all(headers.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), socket.read_to_end(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8(response).unwrap().starts_with("HTTP/1.1 413 "));
        // A document from a newer version of the app is refused with the data service's status.
        let mut newer = state["state"].clone();
        newer["schemaVersion"] = json!(999);
        let refused = write(
            "/api/sync",
            json!({ "state": newer }).to_string().into_bytes(),
            "application/json",
        )
        .await
        .unwrap();
        assert_eq!(refused.status(), 426);

        // Settings: devices and updates.
        let devices = client
            .get(format!("{base}/api/devices"))
            .bearer_auth(&server.token)
            .send()
            .await
            .unwrap();
        assert_eq!(devices.json::<Value>().await.unwrap()["enabled"], false);
        let unknown_action = write("/api/devices", br#"{"action":"dance"}"#.to_vec(), "application/json")
            .await
            .unwrap();
        assert_eq!(unknown_action.status(), 400);
        assert_eq!(
            unknown_action.json::<Value>().await.unwrap()["error"],
            "Unknown device action."
        );
        let update = client
            .get(format!("{base}/api/update"))
            .bearer_auth(&server.token)
            .send()
            .await
            .unwrap();
        assert_eq!(update.json::<Value>().await.unwrap()["mode"], "manual");

        // Every save pings open windows.
        let mut stream = client
            .get(format!("{base}/api/events"))
            .bearer_auth(&server.token)
            .send()
            .await
            .unwrap();
        assert_eq!(stream.headers()["content-type"], "text/event-stream");
        assert_eq!(stream.headers()["cache-control"], "no-cache");
        let first = stream.chunk().await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&first).contains("retry: 2000"));
        changes.send(()).unwrap();
        let ping = tokio::time::timeout(Duration::from_secs(5), stream.chunk())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&ping).contains("data: changed"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
