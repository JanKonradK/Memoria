//! Wi-Fi sync with the Android app.
//!
//! A separate listener from the window's loopback server, on port 17820. The
//! phone pairs with a code and the pinned PC key fingerprint shown in Settings.
//! All data and pairing codes use X25519 + XChaCha20-Poly1305 authenticated
//! encryption. Every request is a POST to `/hello`, `/pair`, `/sync`, `/watch`
//! or `/disconnect`; the internet relay carries the same sealed packets.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{Method, header};
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast, oneshot};

use crate::http::{StatusError, json_response, read_json};
use crate::{Locked, SyncStore, crypto};

pub const LAN_PORT: u16 = 17820;
/// The phone and the window refuse documents larger than this.
/// Matches MAX_SYNC_BYTES in shared/src/types.ts.
pub const MAX_STATE_BYTES: usize = 8_000_000;
const CODE_TTL_MS: u64 = 5 * 60_000;
/// Pairing guesses one address may make each minute.
const PAIR_ATTEMPTS_PER_SOURCE: usize = 5;
/// Guesses all addresses together may make each minute. Well above what one
/// noisy neighbour can use up, and still about 150 guesses per 8-digit code.
const PAIR_ATTEMPTS_TOTAL: usize = 30;
const MAX_DEVICES: usize = 10;
/// Where requests carried by the internet relay seem to come from: a
/// documentation address no real device has, so relayed challenges and limits
/// never mix with a phone on the Wi-Fi.
const RELAY_PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const ROUTES: [&str; 5] = ["/hello", "/pair", "/sync", "/watch", "/disconnect"];
const UNREADABLE: &str =
    "Saved phone connections could not be read. Your progress is safe. Reset phone connections to pair again.";
const UNPROTECTED: &str = "Phone connections could not be saved: this device cannot protect the connection key.";

/// Where the PC keeps its phone connections (`devices.json` in the data
/// folder) and how it seals the private key inside. The host implements it
/// over its data folder and secret store (DPAPI on Windows).
pub trait DeviceVault: Send + Sync + 'static {
    /// The saved file, or None when there is none yet.
    fn read(&self) -> std::io::Result<Option<Vec<u8>>>;
    /// Replaces the file in one step, so a crash never leaves half of it.
    fn write(&self, bytes: &[u8]) -> std::io::Result<()>;
    /// Moves an unreadable file aside, kept for the player, before a reset.
    fn set_aside(&self) -> std::io::Result<()>;
    /// The private key sealed for this account, or None when the platform cannot seal it.
    fn protect(&self, secret: &[u8]) -> Option<Vec<u8>>;
    fn unprotect(&self, blob: &[u8]) -> Option<Vec<u8>>;
    /// Whether the key may be saved unsealed when `protect` cannot seal it.
    /// Off unless the host explicitly opts in.
    fn allows_plaintext(&self) -> bool {
        false
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fail(status: u16, message: impl Into<String>) -> StatusError {
    StatusError::new(status, message)
}

fn ipv4(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        other => other,
    }
}

/// Private IPv4 ranges, loopback, and 100.64.0.0/10, the range private network
/// apps such as Tailscale use to reach the PC away from home Wi-Fi. Anything
/// else never reaches the sync routes.
pub fn private_address(ip: IpAddr) -> bool {
    match ipv4(ip) {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 10
                || a == 127
                || (a == 192 && b == 168)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(_) => false,
    }
}

/// 100.64.0.0/10 is carrier-grade NAT space in general, not Tailscale's alone.
fn shared_address_space(ip: IpAddr) -> bool {
    matches!(ipv4(ip), IpAddr::V4(v4) if v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
}

/// Whether this PC itself has an address in 100.64.0.0/10, as it does on a
/// Tailscale network. Checked at most once a minute.
fn on_tailnet() -> bool {
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut cache = CACHE.locked();
    if let Some((at, value)) = *cache
        && at.elapsed() < Duration::from_secs(60)
    {
        return value;
    }
    let value = if_addrs::get_if_addrs()
        .map(|items| items.iter().any(|item| shared_address_space(item.ip())))
        .unwrap_or(false);
    *cache = Some((Instant::now(), value));
    value
}

/// A peer allowed to reach the sync routes: a private address, and an address
/// in 100.64.0.0/10 only while this PC is on such a network itself.
fn admitted(ip: IpAddr, tailnet: bool) -> bool {
    private_address(ip) && (tailnet || !shared_address_space(ip))
}

#[derive(Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Device {
    id: String,
    public_key: String,
    name: String,
    paired_at: f64,
}

#[derive(Clone, Serialize)]
struct Config {
    enabled: bool,
    devices: Vec<Device>,
    secret: String,
    /// The internet relay this PC also answers through; None keeps sync to
    /// Wi-Fi and private networks.
    #[serde(skip_serializing_if = "Option::is_none")]
    relay: Option<String>,
    /// Proves to the relay that this PC owns its mailbox. The relay keeps the
    /// first one it sees, so another PC cannot collect this one's requests.
    #[serde(rename = "relayToken")]
    relay_token: String,
    /// A second secret the relay requires beside the token (X-Memoria-Owner).
    /// The relay stores only a hash of both, so a caller that guesses or sees
    /// one of them still cannot claim or collect from this PC's mailbox.
    #[serde(rename = "relayOwner")]
    relay_owner: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            devices: Vec::new(),
            secret: crypto::random_hex::<32>(),
            relay: None,
            relay_token: crypto::random_hex::<32>(),
            relay_owner: crypto::random_hex::<32>(),
        }
    }
}

/// A saved 64-hex relay secret, or a fresh one when it is missing or malformed.
fn relay_secret(object: &serde_json::Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|secret| secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_string)
        .unwrap_or_else(crypto::random_hex::<32>)
}

/// A relay address as saved: https, or http to this machine for testing, with no trailing slash.
pub fn relay_url(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.len() > 200 {
        return None;
    }
    let url = reqwest::Url::parse(trimmed).ok()?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    let allowed = url.scheme() == "https" || (url.scheme() == "http" && local);
    let plain =
        url.query().is_none() && url.fragment().is_none() && url.username().is_empty() && url.password().is_none();
    (allowed && plain).then(|| trimmed.to_string())
}

/// What Settings shows about the relay connection.
struct RelayStatus {
    /// off, connecting, connected, offline or error.
    state: &'static str,
    error: Option<String>,
}

/// Where to collect relayed requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayTarget {
    pub url: String,
    /// This PC's mailbox, derived from its key fingerprint.
    pub room: String,
    /// The bearer token.
    pub token: String,
    /// The owner secret sent as `X-Memoria-Owner`.
    pub owner: String,
}

fn parse_config(value: &Value, vault: &dyn DeviceVault) -> Option<Config> {
    let object = value.as_object()?;
    let enabled = match object.get("enabled") {
        None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return None,
    };
    let secret = match (object.get("protectedSecret"), object.get("secret")) {
        (Some(protected), _) => {
            let blob = STANDARD.decode(protected.as_str()?).ok()?;
            String::from_utf8(vault.unprotect(&blob)?).ok()?
        }
        (None, Some(plain)) => plain.as_str()?.to_string(),
        // Legacy bearer credentials are deliberately retired. Keep the enabled preference.
        (None, None) => {
            return Some(Config {
                enabled,
                ..Config::default()
            });
        }
    };
    crypto::public_key(&secret).ok()?;
    // A bad relay address or token is dropped alone, never the paired devices.
    let relay = object.get("relay").and_then(Value::as_str).and_then(relay_url);
    let relay_token = relay_secret(object, "relayToken");
    let relay_owner = relay_secret(object, "relayOwner");
    let devices = match object.get("devices") {
        None => Vec::new(),
        Some(Value::Array(items)) => {
            let mut devices = Vec::new();
            for item in items {
                let public_key = item.get("publicKey")?.as_str()?;
                let paired_at = item.get("pairedAt")?.as_f64()?;
                if crypto::fingerprint(public_key).is_err() || !paired_at.is_finite() || paired_at < 0.0 {
                    return None;
                }
                devices.push(Device {
                    id: item.get("id")?.as_str()?.into(),
                    public_key: public_key.into(),
                    name: item.get("name")?.as_str()?.into(),
                    paired_at,
                });
            }
            devices
        }
        Some(_) => return None,
    };
    Some(Config {
        enabled,
        devices,
        secret,
        relay,
        relay_token,
        relay_owner,
    })
}

/// The config as written to disk. The private key is sealed by the vault
/// (DPAPI on Windows), so a copied `devices.json` is useless on another
/// account or PC. None when it cannot be sealed and plaintext is not allowed.
fn stored_config(config: &Config, vault: &dyn DeviceVault) -> Option<Value> {
    let mut value = serde_json::to_value(config).ok()?;
    match vault.protect(config.secret.as_bytes()) {
        Some(blob) => {
            let object = value.as_object_mut()?;
            object.shift_remove("secret");
            object.insert("protectedSecret".into(), Value::String(STANDARD.encode(blob)));
        }
        None if vault.allows_plaintext() => {}
        None => return None,
    }
    Some(value)
}

/// The config read at start, and why it could not be read.
fn load(vault: &dyn DeviceVault) -> (Config, Option<&'static str>) {
    let bytes = match vault.read() {
        Ok(None) => return (Config::default(), None),
        Err(_) => return (Config::default(), Some(UNREADABLE)),
        Ok(Some(bytes)) => bytes,
    };
    let old = serde_json::from_slice::<Value>(&bytes).ok();
    // Never write over an unreadable file until the user asks to reset it.
    let Some(config) = old.as_ref().and_then(|value| parse_config(value, vault)) else {
        return (Config::default(), Some(UNREADABLE));
    };
    // A key saved in the clear by an older version is protected now, and
    // relay secrets made on this load are kept for the next one.
    if let (Some(stored), Some(old)) = (stored_config(&config, vault), old) {
        let plain_secret = stored.get("protectedSecret").is_some() && old.get("secret").is_some();
        let new_token =
            old.get("relayToken") != stored.get("relayToken") || old.get("relayOwner") != stored.get("relayOwner");
        if plain_secret || new_token {
            let _ = vault.write(stored.to_string().as_bytes());
        }
    }
    (config, None)
}

struct Pairing {
    code: String,
    expires_at: u64,
}

struct Inner {
    config: Config,
    load_error: Option<&'static str>,
    pairing: Option<Pairing>,
    /// Recent pairing attempts and where they came from.
    failures: Vec<(u64, IpAddr)>,
    challenges: Vec<(String, IpAddr, u64)>,
    /// The bound port and the switch that stops the listener.
    running: Option<(u16, oneshot::Sender<()>)>,
    /// When each device last synced, since Memoria started.
    seen: HashMap<String, u64>,
    relay: RelayStatus,
}

/// Wi-Fi sync: Settings' controls, the :17820 listener and relayed requests.
#[derive(Clone)]
pub struct Lan {
    inner: Arc<Mutex<Inner>>,
    /// Settings commands run one at a time, so double clicks cannot start a stray listener.
    control_lock: Arc<tokio::sync::Mutex<()>>,
    vault: Arc<dyn DeviceVault>,
    store: Arc<dyn SyncStore>,
    port: u16,
    /// Wakes the relay loop from an idle pause: settings changed or a device synced.
    relay_wake: Arc<Notify>,
    /// Monotonic local state revision + broadcast channel for instant `/watch` push to paired devices.
    revision: Arc<AtomicU64>,
    watch_tx: broadcast::Sender<()>,
}

impl Lan {
    /// `port` 0 binds any free port (tests); the app passes [`LAN_PORT`].
    pub fn new(vault: Arc<dyn DeviceVault>, store: Arc<dyn SyncStore>, port: u16) -> Self {
        let (config, load_error) = load(vault.as_ref());
        let (watch_tx, _) = broadcast::channel(32);
        Self {
            inner: Arc::new(Mutex::new(Inner {
                config,
                load_error,
                pairing: None,
                failures: Vec::new(),
                challenges: Vec::new(),
                running: None,
                seen: HashMap::new(),
                relay: RelayStatus {
                    state: "off",
                    error: None,
                },
            })),
            control_lock: Arc::new(tokio::sync::Mutex::new(())),
            vault,
            store,
            port,
            relay_wake: Arc::new(Notify::new()),
            revision: Arc::new(AtomicU64::new(1)),
            watch_tx,
        }
    }

    /// Current monotonic state revision.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    /// Marks local state changed and immediately wakes any paired devices waiting on `/watch`.
    pub fn bump_revision(&self) -> u64 {
        let next = self.revision.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        let _ = self.watch_tx.send(());
        next
    }

    /// Ends the relay loop's idle pause, so it collects right away.
    pub fn wake_relay(&self) {
        self.relay_wake.notify_one();
    }

    /// Resolves when `wake_relay` is called (or was, since the last wait).
    pub async fn relay_woken(&self) {
        self.relay_wake.notified().await;
    }

    fn save(&self, next: &Config) -> Result<(), StatusError> {
        let stored = stored_config(next, self.vault.as_ref()).ok_or_else(|| fail(500, UNPROTECTED))?;
        self.vault
            .write(stored.to_string().as_bytes())
            .map_err(|error| fail(500, format!("Phone connections could not be saved: {error}")))
    }

    /// Keep what Settings shows in step with disk: a failed write leaves the old config in place.
    fn commit(&self, inner: &mut Inner, next: Config) -> Result<(), StatusError> {
        self.save(&next)?;
        inner.config = next;
        self.wake_relay();
        Ok(())
    }

    /// What Settings shows: `/api/devices` in 0.9.x.
    pub fn status(&self) -> Value {
        status_of(&self.inner.locked(), self.port)
    }

    pub fn enabled(&self) -> bool {
        self.inner.locked().running.is_some()
    }

    /// Starts the listener again if the user left Wi-Fi sync on. A bind
    /// failure does not block local work; the caller logs it.
    pub async fn restore(&self) -> Result<(), StatusError> {
        let enabled = self.inner.locked().config.enabled;
        if enabled {
            self.start().await?;
        }
        Ok(())
    }

    /// A Settings action: `{ action: reset | start | relay | stop | code | revoke, ... }`.
    pub async fn control(&self, body: &Value) -> Result<Value, StatusError> {
        let _serial = self.control_lock.lock().await;
        self.wake_relay();
        let action = body.get("action").and_then(Value::as_str).unwrap_or("");
        let load_error = self.inner.locked().load_error;
        if let Some(message) = load_error
            && action != "reset"
        {
            return Err(fail(409, message));
        }
        match action {
            "reset" => {
                if load_error.is_none() {
                    return Err(fail(409, "Phone connections do not need to be reset."));
                }
                self.vault.set_aside().map_err(|e| fail(500, e.to_string()))?;
                let mut inner = self.inner.locked();
                self.commit(&mut inner, Config::default())?;
                inner.load_error = None;
                Ok(status_of(&inner, self.port))
            }
            "start" => self.start().await,
            "relay" => {
                let url = match body.get("url").and_then(Value::as_str).map(str::trim) {
                    None | Some("") => None,
                    Some(input) => Some(relay_url(input).ok_or_else(|| {
                        fail(
                            400,
                            "Enter the relay address from your Cloudflare deploy, starting with https://.",
                        )
                    })?),
                };
                let mut inner = self.inner.locked();
                let mut next = inner.config.clone();
                next.relay = url;
                self.commit(&mut inner, next)?;
                let state = if inner.config.relay.is_some() {
                    "connecting"
                } else {
                    "off"
                };
                inner.relay = RelayStatus { state, error: None };
                Ok(status_of(&inner, self.port))
            }
            "stop" => self.stop(),
            "code" => self.new_code(),
            "revoke" => {
                let id = body.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let mut inner = self.inner.locked();
                let mut next = inner.config.clone();
                next.devices.retain(|device| device.id != id);
                self.commit(&mut inner, next)?;
                Ok(status_of(&inner, self.port))
            }
            _ => Err(fail(400, "Unknown device action.")),
        }
    }

    fn new_code(&self) -> Result<Value, StatusError> {
        let mut inner = self.inner.locked();
        if inner.running.is_none() {
            return Err(fail(409, "Turn on Wi-Fi sync first."));
        }
        let code = format!("{:08}", rand::random_range(0..100_000_000u32));
        inner.pairing = Some(Pairing {
            code,
            expires_at: now_ms() + CODE_TTL_MS,
        });
        Ok(status_of(&inner, self.port))
    }

    async fn start(&self) -> Result<Value, StatusError> {
        if self.enabled() {
            return Ok(self.status());
        }
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", self.port))
            .await
            .map_err(|error| fail(500, format!("Wi-Fi sync could not start: {error}")))?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(self.port);
        {
            let mut inner = self.inner.locked();
            let mut next = inner.config.clone();
            next.enabled = true;
            self.commit(&mut inner, next)?;
        }
        let (stop, stopped) = oneshot::channel::<()>();
        let router = Router::new().fallback(handle).with_state(self.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await;
        });
        self.inner.locked().running = Some((port, stop));
        self.new_code()
    }

    fn stop(&self) -> Result<Value, StatusError> {
        let mut inner = self.inner.locked();
        let mut next = inner.config.clone();
        next.enabled = false;
        self.commit(&mut inner, next)?;
        inner.pairing = None;
        if let Some((_, stop)) = inner.running.take() {
            let _ = stop.send(());
        }
        Ok(status_of(&inner, self.port))
    }

    /// A paired device counts only while the listener runs and the device is still on the list.
    fn active(&self, device_id: &str) -> bool {
        let inner = self.inner.locked();
        inner.running.is_some() && inner.config.devices.iter().any(|d| d.id == device_id)
    }

    async fn route(&self, peer: IpAddr, request: Request) -> Result<Value, StatusError> {
        let path = request
            .uri()
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_default();
        if request.method() != Method::POST || !ROUTES.contains(&path.as_str()) {
            return Err(fail(404, "Route not found."));
        }
        if path == "/hello" {
            return self.hello(peer);
        }
        let headers = request.headers().clone();
        let envelope = read_json(&headers, request.into_body(), MAX_STATE_BYTES * 2 + 2048).await?;
        self.route_packet(peer, &path, envelope).await
    }

    /// A one-use challenge and this PC's key, the first step of every request.
    fn hello(&self, peer: IpAddr) -> Result<Value, StatusError> {
        let mut inner = self.inner.locked();
        inner.challenges.retain(|(_, _, expires)| *expires > now_ms());
        if inner.challenges.len() >= 256 || inner.challenges.iter().filter(|(_, ip, _)| *ip == peer).count() >= 8 {
            return Err(fail(429, "Too many connection requests. Try again in a minute."));
        }
        let challenge = crypto::random_hex::<32>();
        inner.challenges.push((challenge.clone(), peer, now_ms() + 60_000));
        let public_key = crypto::public_key(&inner.config.secret).map_err(|e| fail(500, e.to_string()))?;
        Ok(json!({ "publicKey": public_key, "challenge": challenge }))
    }

    /// A sealed request: checks its challenge, opens it, runs it, and seals the reply.
    async fn route_packet(&self, peer: IpAddr, path: &str, envelope: Value) -> Result<Value, StatusError> {
        let packet: crypto::Packet = serde_json::from_value(envelope)
            .map_err(|_| fail(400, "Encrypted sync is required. Update both devices and pair again."))?;
        let (pc, keys) = {
            let mut inner = self.inner.locked();
            let index = inner
                .challenges
                .iter()
                .position(|(c, ip, expires)| c == &packet.challenge && *ip == peer && *expires > now_ms())
                .ok_or_else(|| fail(403, "Sync challenge expired or was already used."))?;
            inner.challenges.swap_remove(index);
            let pc = crypto::public_key(&inner.config.secret).map_err(|e| fail(500, e.to_string()))?;
            let keys = crypto::lan_keys(&inner.config.secret, &packet.public_key, &pc, &packet.public_key)
                .map_err(|e| fail(403, e.to_string()))?;
            (pc, keys)
        };
        let body = crypto::open(&keys.request, path, &packet, "").map_err(|e| fail(403, e.to_string()))?;
        let body = match self.route_decrypted(peer, path, &packet.public_key, body).await {
            Ok(body) => body,
            Err(error) => json!({ "error": error.message, "status": error.status }),
        };
        let reply = crypto::seal(&keys.response, path, &pc, &packet.challenge, &body, &packet.nonce)
            .map_err(|e| fail(500, e.to_string()))?;
        serde_json::to_value(reply).map_err(|e| fail(500, e.to_string()))
    }

    /// A request the internet relay carried, answered exactly as on Wi-Fi.
    /// Pairing stays on Wi-Fi: a code is never guessable from the internet.
    pub async fn relayed(&self, path: &str, envelope: Value) -> Result<Value, StatusError> {
        if !self.enabled() {
            return Err(fail(503, "Device sync is paused on the PC."));
        }
        match path {
            "/hello" => self.hello(RELAY_PEER),
            "/sync" | "/watch" | "/disconnect" => self.route_packet(RELAY_PEER, path, envelope).await,
            "/pair" => Err(fail(
                403,
                "Pair on the same Wi-Fi as the PC first. After that, sync works anywhere.",
            )),
            _ => Err(fail(404, "Route not found.")),
        }
    }

    /// Where to collect relayed requests. None while sync is paused, no relay
    /// is set or no device is paired: only a paired phone can use the mailbox,
    /// so an empty list has nothing to collect.
    pub fn relay_target(&self) -> Option<RelayTarget> {
        let inner = self.inner.locked();
        inner.running.as_ref()?;
        let url = inner.config.relay.clone()?;
        if inner.config.devices.is_empty() {
            return None;
        }
        let fingerprint = crypto::public_key(&inner.config.secret)
            .and_then(|p| crypto::fingerprint(&p))
            .ok()?;
        Some(RelayTarget {
            url,
            room: crypto::relay_room(&fingerprint),
            token: inner.config.relay_token.clone(),
            owner: inner.config.relay_owner.clone(),
        })
    }

    pub fn set_relay_status(&self, state: &'static str, error: Option<String>) {
        self.inner.locked().relay = RelayStatus { state, error };
    }

    fn mark_seen(&self, device_id: String) {
        self.inner.locked().seen.insert(device_id, now_ms());
    }

    async fn route_decrypted(
        &self,
        peer: IpAddr,
        path: &str,
        phone_key: &str,
        body: Value,
    ) -> Result<Value, StatusError> {
        if path == "/pair" {
            return self.pair(peer, phone_key, &body);
        }
        let device_id = self
            .inner
            .locked()
            .config
            .devices
            .iter()
            .find(|d| d.public_key == phone_key)
            .map(|d| d.id.clone());
        let Some(device_id) = device_id.filter(|id| self.active(id)) else {
            return Err(fail(401, "This phone is no longer paired. Pair it again in Settings."));
        };
        match path {
            "/disconnect" => {
                let mut inner = self.inner.locked();
                let mut next = inner.config.clone();
                next.devices.retain(|d| d.id != device_id);
                self.commit(&mut inner, next)?;
                Ok(json!({ "ok": true }))
            }
            "/watch" => self.watch(device_id, &body).await,
            _ => self.sync(device_id, &body).await,
        }
    }

    fn pair(&self, peer: IpAddr, phone_key: &str, body: &Value) -> Result<Value, StatusError> {
        if !pairing_allowed(&mut self.inner.locked().failures, peer, now_ms()) {
            return Err(fail(429, "Too many pairing attempts. Wait one minute and try again."));
        }
        if serde_json::to_vec(body).unwrap_or_default().len() > 1024 {
            return Err(fail(413, "Pairing request is too large."));
        }
        let candidate: String = body
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let mut inner = self.inner.locked();
        let valid = candidate.len() == 8
            && candidate.bytes().all(|b| b.is_ascii_digit())
            && inner
                .pairing
                .as_ref()
                .is_some_and(|p| p.expires_at > now_ms() && crypto::secret_equals(&candidate, &p.code));
        if !valid {
            return Err(fail(
                401,
                "The pairing code is wrong or has expired. Get a new code from PC Settings.",
            ));
        }
        if inner.config.devices.len() >= MAX_DEVICES {
            return Err(fail(
                409,
                "Remove an old device from PC Settings before pairing another.",
            ));
        }
        let name = body
            .get("name")
            .and_then(Value::as_str)
            .map(|n| n.trim().chars().take(60).collect::<String>())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Android phone".into());
        let device = Device {
            id: crypto::random_hex::<12>(),
            public_key: phone_key.into(),
            name,
            paired_at: now_ms() as f64,
        };
        let mut next = inner.config.clone();
        next.devices.retain(|d| d.public_key != phone_key);
        next.devices.push(device.clone());
        self.commit(&mut inner, next)?;
        inner.pairing = None;
        Ok(json!({ "deviceId": device.id }))
    }

    /// Long-polls until local state moves past `since`, or `waitMs` passes.
    async fn watch(&self, device_id: String, body: &Value) -> Result<Value, StatusError> {
        let since = body.get("since").and_then(Value::as_u64).unwrap_or(0);
        let wait_ms = body
            .get("waitMs")
            .and_then(Value::as_u64)
            .unwrap_or(20_000)
            .clamp(250, 22_000);
        let mut rx = self.watch_tx.subscribe();
        let current = self.revision();
        if current > since {
            self.mark_seen(device_id);
            return Ok(json!({ "changed": true, "revision": current }));
        }
        let woken = tokio::time::timeout(Duration::from_millis(wait_ms), rx.recv()).await;
        if !self.active(&device_id) {
            return Err(fail(401, "This device was disconnected."));
        }
        self.mark_seen(device_id);
        let revision = self.revision();
        let changed = matches!(woken, Ok(Ok(())) | Ok(Err(broadcast::error::RecvError::Lagged(_)))) || revision > since;
        Ok(json!({ "changed": changed, "revision": revision }))
    }

    async fn sync(&self, device_id: String, body: &Value) -> Result<Value, StatusError> {
        let body = serde_json::to_string(body).map_err(|e| fail(400, e.to_string()))?;
        if body.len() > MAX_STATE_BYTES {
            return Err(fail(413, "Request exceeds the sync size limit."));
        }
        let lan = self.clone();
        let check = device_id.clone();
        let merged = self.store.merge(body, Box::new(move || lan.active(&check))).await?;
        if !self.active(&device_id) {
            return Err(fail(401, "This device was disconnected."));
        }
        let revision = self.bump_revision();
        self.mark_seen(device_id);
        let state: Value = serde_json::from_str(&merged).map_err(|e| fail(500, e.to_string()))?;
        // The phone keeps the address list, so it still finds the PC after its
        // address changes or when it switches between home Wi-Fi and a private
        // network app. The device list lets every device show what is connected.
        let status = self.status();
        Ok(json!({
            "state": state,
            "revision": revision,
            "addresses": status["addresses"],
            "pc": status["name"],
            "devices": status["devices"],
            // Phones keep this, so away from home they reach the PC through the relay.
            "relay": status["relay"]["url"],
        }))
    }
}

fn status_of(inner: &Inner, default_port: u16) -> Value {
    let port = inner.running.as_ref().map(|(port, _)| *port).unwrap_or(default_port);
    let addresses: Vec<String> = if inner.running.is_some() {
        let mut found: Vec<(u8, String)> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| !i.is_loopback() && i.ip().is_ipv4() && private_address(i.ip()) && !virtual_adapter(&i.name))
            .map(|i| (address_rank(i.ip()), format!("http://{}:{port}", i.ip())))
            .collect();
        found.sort();
        found.dedup();
        found.into_iter().map(|(_, address)| address).collect()
    } else {
        Vec::new()
    };
    let pairing = inner.pairing.as_ref().filter(|p| p.expires_at > now_ms());
    json!({
        "enabled": inner.running.is_some(),
        "fingerprint": crypto::public_key(&inner.config.secret).and_then(|p| crypto::fingerprint(&p)).ok(),
        "error": inner.load_error,
        "port": port,
        "addresses": addresses,
        "code": pairing.map(|p| p.code.clone()),
        "expiresAt": pairing.map(|p| p.expires_at),
        "name": pc_name(),
        "relay": {
            "url": inner.config.relay,
            "state": match (&inner.config.relay, &inner.running) {
                (None, _) => "off",
                (Some(_), None) => "paused",
                _ => inner.relay.state,
            },
            "error": inner.relay.error,
        },
        "devices": inner.config.devices.iter()
            .map(|d| json!({
                "id": d.id,
                "name": d.name,
                "pairedAt": d.paired_at,
                "lastSeenAt": inner.seen.get(&d.id),
            }))
            .collect::<Vec<_>>(),
    })
}

/// What phones call this PC.
fn pc_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|name| name.trim().chars().take(60).collect::<String>())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "This PC".into())
}

/// Network adapters a phone can never reach: WSL, Hyper-V, Docker and other VMs.
fn virtual_adapter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["vethernet", "wsl", "hyper-v", "virtualbox", "vmware", "docker", "vbox"]
        .iter()
        .any(|word| name.contains(word))
}

/// Home Wi-Fi addresses first, then Tailscale, then the rest. The phone tries them in this order.
fn address_rank(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(v4) => match v4.octets() {
            [192, 168, ..] => 0,
            [10, ..] => 1,
            [100, ..] => 2,
            _ => 3,
        },
        IpAddr::V6(_) => 4,
    }
}

/// Records one pairing attempt unless its address, or everyone together, is over the limit.
/// Per-address limits keep one device on the network from locking everyone else out.
fn pairing_allowed(attempts: &mut Vec<(u64, IpAddr)>, peer: IpAddr, now: u64) -> bool {
    attempts.retain(|(at, _)| *at + 60_000 > now);
    let from_peer = attempts.iter().filter(|(_, ip)| *ip == peer).count();
    if from_peer >= PAIR_ATTEMPTS_PER_SOURCE || attempts.len() >= PAIR_ATTEMPTS_TOTAL {
        return false;
    }
    attempts.push((now, peer));
    true
}

async fn handle(State(lan): State<Lan>, ConnectInfo(peer): ConnectInfo<SocketAddr>, request: Request) -> Response {
    // A native HTTP client sends no Origin. Browser pages are never admitted,
    // even when someone shares a pairing code with a page by accident.
    let headers = request.headers();
    if headers.contains_key(header::ORIGIN)
        || headers.contains_key("sec-fetch-site")
        || !admitted(peer.ip(), shared_address_space(peer.ip()) && on_tailnet())
    {
        return json_response(
            403,
            &json!({ "error": "Use the Memoria Android app on your home Wi-Fi or private network." }),
        );
    }
    let timeout = if request.uri().path() == "/watch" {
        Duration::from_secs(26)
    } else {
        Duration::from_secs(15)
    };
    match tokio::time::timeout(timeout, lan.route(peer.ip(), request)).await {
        Ok(Ok(body)) => json_response(200, &body),
        Ok(Err(error)) => {
            let message = if error.status >= 500 {
                "PC sync could not save data. Check the PC and try again.".to_string()
            } else {
                error.message
            };
            json_response(error.status, &json!({ "error": message }))
        }
        Err(_) => json_response(408, &json!({ "error": "The request took too long." })),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::BoxFuture;

    /// devices.json in memory. "Sealing" reverses the bytes behind a marker,
    /// so tests can tell a sealed key from a plain one.
    #[derive(Default)]
    pub struct MemoryVault {
        pub file: Mutex<Option<Vec<u8>>>,
        pub aside: Mutex<Vec<Vec<u8>>>,
        pub cannot_seal: bool,
        pub plaintext: bool,
    }

    const SEALED: &[u8] = b"sealed:";

    impl DeviceVault for MemoryVault {
        fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
            Ok(self.file.locked().clone())
        }
        fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
            *self.file.locked() = Some(bytes.to_vec());
            Ok(())
        }
        fn set_aside(&self) -> std::io::Result<()> {
            if let Some(bytes) = self.file.locked().take() {
                self.aside.locked().push(bytes);
            }
            Ok(())
        }
        fn protect(&self, secret: &[u8]) -> Option<Vec<u8>> {
            (!self.cannot_seal).then(|| SEALED.iter().chain(secret.iter().rev()).copied().collect())
        }
        fn unprotect(&self, blob: &[u8]) -> Option<Vec<u8>> {
            Some(blob.strip_prefix(SEALED)?.iter().rev().copied().collect())
        }
        fn allows_plaintext(&self) -> bool {
            self.plaintext
        }
    }

    impl MemoryVault {
        pub fn saved(&self) -> Value {
            serde_json::from_slice(self.file.locked().as_ref().unwrap()).unwrap()
        }
    }

    /// The data service: keeps the last merged state and returns it.
    pub struct MemoryStore(pub Mutex<Value>);

    impl Default for MemoryStore {
        fn default() -> Self {
            Self(Mutex::new(json!({ "schemaVersion": 14, "games": [] })))
        }
    }

    impl SyncStore for MemoryStore {
        fn read(&self) -> BoxFuture<'_, Result<String, StatusError>> {
            Box::pin(async move { Ok(self.0.locked().to_string()) })
        }
        fn merge(
            &self,
            body: String,
            authorized: Box<dyn Fn() -> bool + Send>,
        ) -> BoxFuture<'_, Result<String, StatusError>> {
            Box::pin(async move {
                let body: Value = serde_json::from_str(&body).map_err(|_| fail(400, "Bad body."))?;
                if !authorized() {
                    return Err(fail(401, "This device was disconnected."));
                }
                let mut state = self.0.locked();
                if body["state"].is_object() {
                    *state = body["state"].clone();
                }
                Ok(state.to_string())
            })
        }
    }

    pub fn lan_with(vault: Arc<MemoryVault>) -> Lan {
        // Port 0: any free port, so the test never clashes with a running Memoria.
        Lan::new(vault, Arc::new(MemoryStore::default()), 0)
    }

    /// A phone: its key, and the session keys it shares with this PC.
    pub struct Phone {
        pub public: String,
        pub keys: crypto::LanKeys,
        pub pc: String,
    }

    impl Phone {
        pub fn new(lan: &Lan) -> Self {
            let secret = crypto::random_hex::<32>();
            let public = crypto::public_key(&secret).unwrap();
            let pc = crypto::public_key(&lan.inner.locked().config.secret).unwrap();
            let keys = crypto::lan_keys(&secret, &pc, &pc, &public).unwrap();
            Self { public, keys, pc }
        }

        /// One sealed request over HTTP: `/hello`, then `path`. Also checks replay is refused.
        pub async fn send(&self, client: &reqwest::Client, base: &str, path: &str, body: Value) -> Value {
            let hello: Value = client
                .post(format!("{base}/hello"))
                .json(&json!({}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(hello["publicKey"], self.pc.as_str());
            let packet = crypto::seal(
                &self.keys.request,
                path,
                &self.public,
                hello["challenge"].as_str().unwrap(),
                &body,
                "",
            )
            .unwrap();
            let reply: crypto::Packet = client
                .post(format!("{base}{path}"))
                .json(&packet)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            // Replaying the exact packet is rejected before it reaches the merge.
            let replay = client.post(format!("{base}{path}")).json(&packet).send().await.unwrap();
            assert_eq!(replay.status(), 403);
            crypto::open(&self.keys.response, path, &reply, &packet.nonce).unwrap()
        }
    }

    /// Starts Wi-Fi sync on a free port: the base URL and the pairing code.
    pub async fn started(lan: &Lan) -> (String, String) {
        let status = lan.control(&json!({ "action": "start" })).await.unwrap();
        let port = status["port"].as_u64().unwrap();
        (
            format!("http://127.0.0.1:{port}"),
            status["code"].as_str().unwrap().to_string(),
        )
    }

    #[test]
    fn admits_shared_address_space_only_on_a_tailnet() {
        let tailscale: IpAddr = "100.101.2.3".parse().unwrap();
        let home: IpAddr = "192.168.1.20".parse().unwrap();
        let public: IpAddr = "8.8.8.8".parse().unwrap();
        assert!(admitted(home, false));
        assert!(!admitted(tailscale, false));
        assert!(admitted(tailscale, true));
        assert!(!admitted(public, true));
        assert!(shared_address_space("::ffff:100.64.0.1".parse().unwrap()));
    }

    #[test]
    fn one_noisy_address_cannot_lock_out_pairing() {
        let (noisy, phone): (IpAddr, IpAddr) = ("192.168.1.66".parse().unwrap(), "192.168.1.20".parse().unwrap());
        let mut attempts = Vec::new();
        for _ in 0..PAIR_ATTEMPTS_PER_SOURCE {
            assert!(pairing_allowed(&mut attempts, noisy, 1_000));
        }
        assert!(!pairing_allowed(&mut attempts, noisy, 1_000));
        assert!(pairing_allowed(&mut attempts, phone, 1_000));
        // A minute later the noisy address may try again.
        assert!(pairing_allowed(&mut attempts, noisy, 61_001));
    }

    #[test]
    fn many_addresses_together_still_hit_a_ceiling() {
        let mut attempts = Vec::new();
        for n in 0..PAIR_ATTEMPTS_TOTAL {
            let ip: IpAddr = format!("10.0.0.{}", n + 1).parse().unwrap();
            assert!(pairing_allowed(&mut attempts, ip, 5));
        }
        assert!(!pairing_allowed(&mut attempts, "10.0.1.1".parse().unwrap(), 5));
    }

    #[test]
    fn addresses_skip_virtual_adapters_and_put_home_wifi_first() {
        assert!(virtual_adapter("vEthernet (WSL (Hyper-V firewall))"));
        assert!(virtual_adapter("vEthernet (Default Switch)"));
        assert!(!virtual_adapter("WiFi"));
        assert!(!virtual_adapter("Ethernet"));
        let mut ranks = ["172.22.144.1", "100.101.2.3", "192.168.1.17", "10.0.0.4"]
            .map(|ip| (address_rank(ip.parse().unwrap()), ip));
        ranks.sort();
        assert_eq!(
            ranks.map(|(_, ip)| ip),
            ["192.168.1.17", "10.0.0.4", "100.101.2.3", "172.22.144.1"]
        );
    }

    #[test]
    fn private_ranges() {
        for ip in [
            "10.1.2.3",
            "192.168.0.4",
            "172.16.0.1",
            "172.31.255.1",
            "127.0.0.1",
            "100.101.2.3",
        ] {
            assert!(private_address(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "100.63.0.1", "100.128.0.1", "::1"] {
            assert!(!private_address(ip.parse().unwrap()), "{ip}");
        }
        assert!(private_address("::ffff:192.168.1.2".parse().unwrap()));
    }

    #[test]
    fn relay_addresses_must_be_https_or_this_machine() {
        assert_eq!(
            relay_url(" https://relay.example.workers.dev/ ").as_deref(),
            Some("https://relay.example.workers.dev")
        );
        assert_eq!(
            relay_url("http://127.0.0.1:8787").as_deref(),
            Some("http://127.0.0.1:8787")
        );
        assert_eq!(relay_url("http://localhost").as_deref(), Some("http://localhost"));
        for bad in [
            "",
            "http://relay.example",
            "https://relay.example/?token=1",
            "https://user:pw@relay.example",
            "https://relay.example/#x",
            "ftp://relay.example",
        ] {
            assert!(relay_url(bad).is_none(), "{bad}");
        }
        assert!(relay_url(&format!("https://{}.dev", "a".repeat(200))).is_none());
    }

    #[test]
    fn stores_the_private_key_protected_and_reads_both_forms() {
        let vault = MemoryVault::default();
        let config = Config::default();
        let stored = stored_config(&config, &vault).unwrap();
        assert!(stored.get("secret").is_none());
        assert!(!stored.to_string().contains(&config.secret));
        assert_eq!(parse_config(&stored, &vault).unwrap().secret, config.secret);
        let legacy = json!({ "enabled": true, "devices": [], "secret": config.secret });
        assert_eq!(parse_config(&legacy, &vault).unwrap().secret, config.secret);
        // A blob sealed on another account does not open: the file is unreadable, not reset.
        let foreign = json!({ "protectedSecret": STANDARD.encode(b"other account") });
        assert!(parse_config(&foreign, &vault).is_none());
    }

    #[test]
    fn never_saves_the_key_in_the_clear_without_an_explicit_opt_in() {
        let refusing = MemoryVault {
            cannot_seal: true,
            ..MemoryVault::default()
        };
        assert!(stored_config(&Config::default(), &refusing).is_none());
        let opted_in = MemoryVault {
            cannot_seal: true,
            plaintext: true,
            ..MemoryVault::default()
        };
        let config = Config::default();
        assert_eq!(
            stored_config(&config, &opted_in).unwrap()["secret"],
            config.secret.as_str()
        );
    }

    #[tokio::test]
    async fn a_device_that_cannot_seal_refuses_to_save_rather_than_leak_the_key() {
        let vault = Arc::new(MemoryVault {
            cannot_seal: true,
            ..MemoryVault::default()
        });
        let lan = lan_with(vault.clone());
        let error = lan.control(&json!({ "action": "start" })).await.unwrap_err();
        assert_eq!((error.status, error.message.as_str()), (500, UNPROTECTED));
        assert!(vault.file.locked().is_none());
        assert!(!lan.enabled());
    }

    #[test]
    fn upgrades_a_plain_key_and_keeps_fresh_relay_secrets() {
        let secret = crypto::random_hex::<32>();
        let vault = Arc::new(MemoryVault::default());
        vault
            .write(
                json!({ "enabled": false, "devices": [], "secret": secret, "relay": "http://bad" })
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        let lan = lan_with(vault.clone());
        assert!(lan.status()["error"].is_null());
        let saved = vault.saved();
        assert!(saved.get("secret").is_none() && saved["protectedSecret"].is_string());
        assert!(saved.get("relay").is_none());
        assert_eq!(saved["relayToken"].as_str().unwrap().len(), 64);
        // Reading it again changes nothing.
        let before = vault.file.locked().clone();
        let again = lan_with(vault.clone());
        assert_eq!(*vault.file.locked(), before);
        assert_eq!(again.inner.locked().config.secret, secret);
    }

    #[test]
    fn rejects_malformed_device_lists_whole() {
        let vault = MemoryVault::default();
        let secret = crypto::random_hex::<32>();
        let phone = crypto::public_key(&crypto::random_hex::<32>()).unwrap();
        let good = json!({ "id": "a", "publicKey": phone, "name": "Pixel", "pairedAt": 1.0 });
        let ok = json!({ "secret": secret, "devices": [good] });
        assert_eq!(parse_config(&ok, &vault).unwrap().devices.len(), 1);
        for bad in [
            json!({ "secret": secret, "devices": [{ "id": "a", "publicKey": "zz", "name": "x", "pairedAt": 1 }] }),
            json!({ "secret": secret, "devices": [{ "id": "a", "publicKey": phone, "name": "x", "pairedAt": -1 }] }),
            json!({ "secret": secret, "devices": {} }),
            json!({ "secret": "short" }),
            json!({ "enabled": "yes", "secret": secret }),
        ] {
            assert!(parse_config(&bad, &vault).is_none(), "{bad}");
        }
        // Legacy bearer files keep only the enabled preference.
        let legacy = parse_config(&json!({ "enabled": true, "token": "old" }), &vault).unwrap();
        assert!(legacy.enabled && legacy.devices.is_empty());
    }

    #[tokio::test]
    async fn pairs_syncs_and_revokes_a_phone() {
        let vault = Arc::new(MemoryVault::default());
        let lan = lan_with(vault.clone());
        let (base, code) = started(&lan).await;
        let client = reqwest::Client::new();

        let wrong = client
            .post(format!("{base}/pair"))
            .json(&json!({ "code": "00000000" }))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 400);
        let browser = client
            .post(format!("{base}/pair"))
            .header("origin", "https://example.com")
            .json(&json!({ "code": code }))
            .send()
            .await
            .unwrap();
        assert_eq!(browser.status(), 403);

        let phone = Phone::new(&lan);
        let bad_code = phone
            .send(&client, &base, "/pair", json!({ "code": "1234 5678" }))
            .await;
        assert_eq!(bad_code["status"], 401);
        let paired = phone
            .send(
                &client,
                &base,
                "/pair",
                json!({ "code": code, "name": "  Galaxy S23  " }),
            )
            .await;
        assert_eq!(paired["deviceId"].as_str().unwrap().len(), 24);
        assert_eq!(lan.status()["devices"][0]["name"], "Galaxy S23");
        // The code is used up.
        assert!(lan.status()["code"].is_null());
        let state = json!({ "schemaVersion": 14, "games": [{ "id": "g" }] });
        let synced = phone.send(&client, &base, "/sync", json!({ "state": state })).await;
        assert_eq!(synced["state"]["games"][0]["id"], "g");
        assert!(synced["addresses"].is_array());
        assert!(synced["pc"].is_string());
        assert_eq!(synced["revision"], 2);
        assert_eq!(synced["devices"][0]["name"], "Galaxy S23");
        assert!(synced["devices"][0]["lastSeenAt"].is_u64());
        assert!(synced["relay"].is_null());

        // The same phone through the internet relay: same sealing, same answers.
        assert!(lan.relay_target().is_none());
        let bad = lan
            .control(&json!({ "action": "relay", "url": "http://relay.example" }))
            .await;
        assert_eq!(bad.unwrap_err().status, 400);
        let set = lan
            .control(&json!({ "action": "relay", "url": " https://relay.example.workers.dev/ " }))
            .await
            .unwrap();
        assert_eq!(set["relay"]["url"], "https://relay.example.workers.dev");
        assert_eq!(set["relay"]["state"], "connecting");
        let target = lan.relay_target().unwrap();
        assert_eq!(target.url, "https://relay.example.workers.dev");
        assert_eq!(
            target.room,
            crypto::relay_room(&crypto::fingerprint(&phone.pc).unwrap())
        );
        assert_eq!(target.token.len(), 64);
        assert_eq!(target.owner.len(), 64);
        assert_ne!(target.owner, target.token);
        assert!(target.owner.bytes().all(|b| b.is_ascii_hexdigit()));
        let hello = lan.relayed("/hello", Value::Null).await.unwrap();
        let packet = crypto::seal(
            &phone.keys.request,
            "/sync",
            &phone.public,
            hello["challenge"].as_str().unwrap(),
            &json!({ "state": state }),
            "",
        )
        .unwrap();
        let sealed = lan
            .relayed("/sync", serde_json::to_value(&packet).unwrap())
            .await
            .unwrap();
        let reply: crypto::Packet = serde_json::from_value(sealed).unwrap();
        let relayed = crypto::open(&phone.keys.response, "/sync", &reply, &packet.nonce).unwrap();
        assert!(relayed["state"]["games"].is_array());
        assert_eq!(relayed["relay"], "https://relay.example.workers.dev");
        // A relayed challenge is spent like a Wi-Fi one, and pairing never crosses the relay.
        let replay = lan.relayed("/sync", serde_json::to_value(&packet).unwrap()).await;
        assert_eq!(replay.unwrap_err().status, 403);
        assert_eq!(lan.relayed("/pair", json!({})).await.unwrap_err().status, 403);
        assert_eq!(lan.relayed("/other", json!({})).await.unwrap_err().status, 404);
        let saved = vault.saved();
        assert_eq!(saved["relayToken"], target.token.as_str());
        assert_eq!(saved["relayOwner"], target.owner.as_str());
        let id = paired["deviceId"].as_str().unwrap();
        lan.control(&json!({"action":"revoke","id":id})).await.unwrap();
        // With no paired device left there is nothing to collect.
        assert!(lan.relay_target().is_none());
        let revoked = phone.send(&client, &base, "/sync", json!({ "state": state })).await;
        assert_eq!(revoked["status"], 401);

        // Saved settings survive a restart.
        lan.control(&json!({ "action": "stop" })).await.unwrap();
        let saved = vault.saved();
        assert_eq!(saved["enabled"], false);
        assert_eq!(saved["devices"].as_array().unwrap().len(), 0);
        assert_eq!(lan.relayed("/hello", Value::Null).await.unwrap_err().status, 503);
    }

    #[tokio::test]
    async fn watch_wakes_on_local_changes_and_disconnect_unpairs() {
        let lan = lan_with(Arc::new(MemoryVault::default()));
        let (base, code) = started(&lan).await;
        let client = reqwest::Client::new();
        let phone = Phone::new(&lan);
        phone.send(&client, &base, "/pair", json!({ "code": code })).await;

        // Already behind: answers at once.
        let behind = phone.send(&client, &base, "/watch", json!({ "since": 0 })).await;
        assert_eq!(behind, json!({ "changed": true, "revision": 1 }));
        // Up to date: waits until the PC's state changes.
        let waker = lan.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            waker.bump_revision();
        });
        let started = Instant::now();
        let woken = phone
            .send(&client, &base, "/watch", json!({ "since": 1, "waitMs": 10_000 }))
            .await;
        assert_eq!(woken, json!({ "changed": true, "revision": 2 }));
        assert!(started.elapsed() < Duration::from_secs(5));
        // Nothing changes: the wait ends quietly after waitMs (at least 250 ms).
        let quiet = phone
            .send(&client, &base, "/watch", json!({ "since": 2, "waitMs": 1 }))
            .await;
        assert_eq!(quiet, json!({ "changed": false, "revision": 2 }));

        assert_eq!(
            phone.send(&client, &base, "/disconnect", json!({})).await,
            json!({ "ok": true })
        );
        assert!(lan.status()["devices"].as_array().unwrap().is_empty());
        let gone = phone.send(&client, &base, "/sync", json!({})).await;
        assert_eq!(gone["status"], 401);
    }

    #[tokio::test]
    async fn only_post_to_known_routes_with_json_and_few_challenges() {
        let lan = lan_with(Arc::new(MemoryVault::default()));
        let (base, _) = started(&lan).await;
        let client = reqwest::Client::new();
        assert_eq!(client.get(format!("{base}/hello")).send().await.unwrap().status(), 404);
        let unknown = client
            .post(format!("{base}/state"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(unknown.status(), 404);
        assert_eq!(unknown.json::<Value>().await.unwrap()["error"], "Route not found.");
        let query = client
            .post(format!("{base}/sync?x=1"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(query.status(), 404);
        let text = client
            .post(format!("{base}/sync"))
            .header("content-type", "text/plain")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(text.status(), 415);
        assert_eq!(text.headers()["cache-control"], "no-store");
        let fetch = client
            .post(format!("{base}/hello"))
            .header("sec-fetch-site", "cross-site")
            .send()
            .await
            .unwrap();
        assert_eq!(fetch.status(), 403);
        // Eight open challenges per address, then a pause.
        for _ in 0..8 {
            assert_eq!(client.post(format!("{base}/hello")).send().await.unwrap().status(), 200);
        }
        let limited = client.post(format!("{base}/hello")).send().await.unwrap();
        assert_eq!(limited.status(), 429);
        // Stopping closes the listener.
        lan.control(&json!({ "action": "stop" })).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            reqwest::Client::new()
                .post(format!("{base}/hello"))
                .send()
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn settings_actions_need_a_running_listener_and_known_names() {
        let vault = Arc::new(MemoryVault::default());
        let lan = lan_with(vault.clone());
        assert_eq!(lan.control(&json!({ "action": "code" })).await.unwrap_err().status, 409);
        assert_eq!(
            lan.control(&json!({ "action": "dance" })).await.unwrap_err().status,
            400
        );
        assert_eq!(
            lan.control(&json!({ "action": "reset" })).await.unwrap_err().status,
            409
        );
        lan.restore().await.unwrap();
        assert!(!lan.enabled());
        let (_, first) = started(&lan).await;
        // Starting twice keeps the one listener.
        let again = lan.control(&json!({ "action": "start" })).await.unwrap();
        assert_eq!(again["code"], first.as_str());
        let fresh = lan.control(&json!({ "action": "code" })).await.unwrap();
        assert_eq!(fresh["code"].as_str().unwrap().len(), 8);
        assert!(fresh["expiresAt"].as_u64().unwrap() > now_ms());
        // The preference survives: a restart turns the listener back on.
        assert_eq!(vault.saved()["enabled"], true);
        let restarted = lan_with(vault.clone());
        restarted.restore().await.unwrap();
        assert!(restarted.enabled());
        assert_eq!(restarted.status()["relay"]["state"], "off");
        lan.control(&json!({ "action": "stop" })).await.unwrap();
        restarted.control(&json!({ "action": "stop" })).await.unwrap();
    }

    #[tokio::test]
    async fn an_unreadable_file_waits_for_a_reset() {
        let vault = Arc::new(MemoryVault::default());
        vault.write(b"{broken").unwrap();
        let lan = lan_with(vault.clone());
        assert_eq!(lan.status()["error"], UNREADABLE);
        assert_eq!(
            lan.control(&json!({ "action": "start" })).await.unwrap_err().status,
            409
        );
        // Nothing was written over it.
        assert_eq!(vault.file.locked().as_deref(), Some(&b"{broken"[..]));
        lan.control(&json!({ "action": "reset" })).await.unwrap();
        assert!(lan.status()["error"].is_null());
        assert_eq!(vault.aside.locked().as_slice(), [b"{broken".to_vec()]);
        assert!(vault.saved()["protectedSecret"].is_string());
    }
}
