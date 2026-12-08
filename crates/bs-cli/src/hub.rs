//! Agent hub: the control API core shared by the desktop app (`src-tauri/src/agent_api.rs`) and the
//! browser relay (`bspice serve`). See docs/AGENT_API.md.
//!
//! - Agents connect to `ws://127.0.0.1:47800/?token=<token>` (or send `auth` first) and speak JSON-RPC 2.0.
//! - Requests are forwarded to the UI (the webview through Tauri events, or a browser tab connected to
//!   `ws://127.0.0.1:47800/ui` in relay mode); the UI's reply goes back to the agent.
//! - The UI pushes events (`circuit.changed`, `sim.frame`, ...) which are fanned out to subscribed agents;
//!   `sim.frame` is throttled to 10 Hz per agent.
//! - A few methods are answered by the hub itself (auth, hello, subscribe, unsubscribe, ping) and some have
//!   a headless fallback when no UI is connected (list_examples, validate, simulate with `json`).
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, WebSocket};

pub const DEFAULT_PORT: u16 = 47800;
pub const UI_TIMEOUT: Duration = Duration::from_secs(30);
/// Analyses run in the window can take minutes (`bspice mcp` waits up to 600 s for them): a 30 s cap made
/// `simulate` / `run_analysis` fail with -32003 while the window was still computing.
pub const UI_TIMEOUT_LONG: Duration = Duration::from_secs(600);

/// How long the hub waits for the window's answer to `method`.
pub fn ui_timeout(method: &str) -> Duration {
    match method {
        "simulate" | "run_analysis" | "tolerance" | "temp_sweep" | "firmware_build" | "firmware_run" | "new_project" => UI_TIMEOUT_LONG,
        _ => UI_TIMEOUT,
    }
}

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// A connection that has not authenticated this long after its handshake is closed with E_AUTH (OR2 A1).
const AUTH_DEADLINE: Duration = Duration::from_secs(10);
/// Connections held at once: unauthenticated ones (handshake included) and authenticated ones (OR2 A1).
const MAX_UNAUTH: usize = 64;
const MAX_AUTH: usize = 32;
/// Largest message or frame before the connection has authenticated: an `auth` request is a few hundred bytes (OR2 A2).
const PRE_AUTH_MESSAGE: usize = 16 * 1024;
/// After authentication: tungstenite's own defaults (64 MiB message, 16 MiB frame).
const AUTH_MESSAGE: usize = 64 << 20;
const AUTH_FRAME: usize = 16 << 20;

fn ws_config(message: usize, frame: usize) -> tungstenite::protocol::WebSocketConfig {
    let mut c = tungstenite::protocol::WebSocketConfig::default();
    c.max_message_size = Some(message);
    c.max_frame_size = Some(frame);
    c
}

/// One counted connection: unauthenticated until `promote`. Dropping it frees the slot.
struct Slot {
    hub: Arc<Hub>,
    authed: bool,
}

impl Slot {
    fn take(hub: &Arc<Hub>) -> Option<Slot> {
        if hub.unauth.fetch_add(1, Ordering::SeqCst) >= hub.max_unauth.load(Ordering::SeqCst) {
            hub.unauth.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot { hub: hub.clone(), authed: false })
    }
    /// Move to the authenticated count; false when that is full.
    fn promote(&mut self) -> bool {
        if self.authed {
            return true;
        }
        if self.hub.auth.fetch_add(1, Ordering::SeqCst) >= self.hub.max_auth.load(Ordering::SeqCst) {
            self.hub.auth.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        self.hub.unauth.fetch_sub(1, Ordering::SeqCst);
        self.authed = true;
        true
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        (if self.authed { &self.hub.auth } else { &self.hub.unauth }).fetch_sub(1, Ordering::SeqCst);
    }
}

pub const EVENTS: &[&str] = &["circuit.changed", "selection.changed", "view.changed", "sim.state", "sim.diags", "sim.frame", "file.changed", "activity"];

/// Methods forwarded to the UI (and mirrored as MCP tools).
pub const METHODS: &[&str] = &[
    "open_circuit", "get_circuit", "save_circuit", "apply", "add_part", "add_wire", "set_param", "delete", "move", "select", "view_focus", "view_set",
    "open_panel", "set_mode", "show_trace", "annotate", "run_live", "pause", "simulate", "tolerance", "temp_sweep", "measure", "get_measurements", "get_energy", "get_waveform", "get_diags",
    "screenshot", "list_parts", "create_part", "list_examples", "new_project", "list_projects", "firmware_project", "firmware_read", "firmware_write", "firmware_build", "firmware_run", "improve_app", "improve_status",
];

#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError { code, message: message.into(), data: None }
    }
    pub fn to_value(&self) -> Value {
        let mut v = json!({"code": self.code, "message": self.message});
        if let Some(d) = &self.data {
            v["data"] = d.clone();
        }
        v
    }
    pub fn from_value(v: &Value) -> Self {
        RpcError {
            code: v.get("code").and_then(|c| c.as_i64()).unwrap_or(-32000),
            message: v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()).unwrap_or_else(|| v.to_string()),
            data: v.get("data").cloned(),
        }
    }
}

pub const E_METHOD: i64 = -32601;
pub const E_PARAMS: i64 = -32602;
pub const E_AUTH: i64 = -32001;
pub const E_NO_UI: i64 = -32002;
pub const E_TIMEOUT: i64 = -32003;

/// A request on its way to the UI.
#[derive(Debug, Clone)]
pub struct UiRequest {
    pub rid: u64,
    pub method: String,
    pub params: Value,
    /// `ai:<name>`
    pub author: String,
}

impl UiRequest {
    pub fn to_value(&self) -> Value {
        json!({"jsonrpc": "2.0", "id": self.rid, "method": self.method, "params": self.params, "author": self.author})
    }
}

/// Where requests go: the Tauri webview or a browser tab.
pub trait UiLink: Send + Sync {
    fn send(&self, req: &UiRequest) -> Result<(), String>;
}

struct Client {
    id: u64,
    tx: Sender<String>,
    subs: Option<HashSet<String>>, // None = not subscribed
    last_frame: Option<Instant>,
}

pub struct Hub {
    token: String,
    pub token_path: Option<PathBuf>,
    /// Accept a UI connection on `/ui` (relay mode).
    accept_ui_ws: bool,
    ui: Mutex<Option<(u64, Arc<dyn UiLink>)>>,
    ui_ready: AtomicBool,
    pending: Mutex<HashMap<u64, Sender<Result<Value, RpcError>>>>,
    next: AtomicU64,
    clients: Mutex<Vec<Client>>,
    pub app_name: String,
    unauth: AtomicUsize,
    auth: AtomicUsize,
    max_unauth: AtomicUsize,
    max_auth: AtomicUsize,
    auth_deadline_ms: AtomicU64,
}

fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut s = String::new();
    for i in 0..4u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u32(std::process::id());
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s
}

/// The app's settings folder: `%APPDATA%/BetterSPICE` (Windows), `$XDG_CONFIG_HOME|~/.config/BetterSPICE` elsewhere
/// (recent files, window state, log, user parts, update.json).
pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("BetterSPICE")
}

/// The agent token. Windows: `%USERPROFILE%/.bspice/agent-token`, outside AppData on purpose. A packaged app (the Claude
/// desktop app is one) has its writes to AppData redirected into a private copy, so an agent running under it read
/// another `agent-token` than the window the user started from Explorer, and every connection was refused (found
/// 2026-11-08). The user profile outside AppData is not redirected. Elsewhere: in [`config_dir`].
pub fn token_path() -> PathBuf {
    // tests and scripts point it at a scratch file: they must never write the user's token
    if let Some(p) = std::env::var_os("BSPICE_AGENT_TOKEN").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()) {
        return PathBuf::from(home).join(".bspice").join("agent-token");
    }
    config_dir().join("agent-token")
}

/// Where the token was before 0.2.3 (Windows: `%APPDATA%/BetterSPICE/agent-token`), kept up to date for older `bspice`.
/// None when `BSPICE_AGENT_TOKEN` names the file: a run pointed at its own token file (tests, scripts) neither reads
/// nor writes the user's token, also not the old copy. Before this a scratch run without its own APPDATA adopted the
/// token of the user's running app and wrote it into the scratch file.
fn old_token_path() -> Option<PathBuf> {
    if std::env::var_os("BSPICE_AGENT_TOKEN").is_some_and(|p| !p.is_empty()) {
        return None;
    }
    Some(config_dir().join("agent-token"))
}

fn token_in(p: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|t| t.len() >= 16)
}

/// The app's token: the shared file, else the one an older version left in the settings folder, else a new one. Written
/// to the shared place (and the old one, for older clients) on every start, so the token every client reads is the one
/// of the window that is running.
pub fn load_or_create_token() -> Result<(String, PathBuf), String> {
    let p = token_path();
    let old = old_token_path();
    let t = token_in(&p).or_else(|| old.as_deref().and_then(token_in)).unwrap_or_else(random_token);
    for f in std::iter::once(&p).chain(old.iter()) {
        if token_in(f).as_deref() == Some(t.as_str()) {
            private_to_user(f);
            continue;
        }
        let write = || -> Result<(), String> {
            if let Some(d) = f.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("Cannot create {}: {e}.", d.display()))?;
            }
            std::fs::write(f, &t).map_err(|e| format!("Cannot write the agent token file {}: {e}.", f.display()))
        };
        if f == &p {
            write()?;
        } else if let Err(e) = write() {
            eprintln!("BetterSPICE: {e} (only older bspice versions read it)");
        }
        private_to_user(f);
    }
    Ok((t, p))
}

/// The token gives control of the app: other users of the machine must not read it. (`%APPDATA%` is private on Windows;
/// on Linux the file was world-readable.)
fn private_to_user(p: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)) {
            eprintln!("BetterSPICE: cannot make the agent token {} private: {e}", p.display());
        }
    }
    #[cfg(not(unix))]
    let _ = p;
}

/// Token for clients (MCP server): the shared file, else the one older app versions write.
pub fn read_token() -> Option<String> {
    token_in(&token_path()).or_else(|| old_token_path().and_then(|o| token_in(&o)))
}

/// Percent-encode everything but RFC 3986 unreserved characters (UTF-8 bytes), for a URL query value.
pub fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Inverse of [`pct_encode`] (`%XX` escapes; `+` stays `+`). Malformed escapes are kept as typed.
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap_or(b'%'));
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((pct_decode(k), pct_decode(v)))
        })
        .collect()
}

fn origin_is_local(o: &str) -> bool {
    let o = o.to_ascii_lowercase();
    ["http://localhost", "http://127.0.0.1", "https://localhost", "http://tauri.localhost", "https://tauri.localhost", "tauri://localhost"]
        .iter()
        .any(|p| o == *p || o.starts_with(&format!("{p}:")) || o.starts_with(&format!("{p}/")))
}

/// Origins whose pages may connect as the relay's UI (`/ui`) without the token: the Vite dev server of docs/AGENT_API.md
/// (`http://localhost:5173`), plus `BSPICE_UI_ORIGIN` (comma separated). Any local page used to be accepted, so any
/// localhost site could take over as the window and receive every agent request.
fn ui_origin_ok(o: &str) -> bool {
    let o = o.trim_end_matches('/').to_ascii_lowercase();
    let extra = std::env::var("BSPICE_UI_ORIGIN").unwrap_or_default();
    ["http://localhost:5173", "http://127.0.0.1:5173"].iter().any(|a| o == *a)
        || extra.split(',').map(|s| s.trim().trim_end_matches('/').to_ascii_lowercase()).any(|a| !a.is_empty() && a == o)
}

impl Hub {
    pub fn new(token: String, token_path: Option<PathBuf>, accept_ui_ws: bool, app_name: &str) -> Arc<Hub> {
        Arc::new(Hub {
            token,
            token_path,
            accept_ui_ws,
            ui: Mutex::new(None),
            ui_ready: AtomicBool::new(false),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            clients: Mutex::new(vec![]),
            app_name: app_name.into(),
            unauth: AtomicUsize::new(0),
            auth: AtomicUsize::new(0),
            max_unauth: AtomicUsize::new(MAX_UNAUTH),
            max_auth: AtomicUsize::new(MAX_AUTH),
            auth_deadline_ms: AtomicU64::new(AUTH_DEADLINE.as_millis() as u64),
        })
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// Install the UI link (Tauri). `ready` turns true when the bridge announces itself (`bridge.ready` event).
    pub fn set_ui(&self, link: Arc<dyn UiLink>) {
        *self.ui.lock().unwrap() = Some((0, link));
    }

    pub fn ui_connected(&self) -> bool {
        self.ui.lock().unwrap().is_some() && self.ui_ready.load(Ordering::SeqCst)
    }

    pub fn agent_count(&self) -> usize {
        self.clients.lock().unwrap().len()
    }

    /// Forward a request to the UI and wait for its reply.
    pub fn request_ui(&self, method: &str, params: Value, author: &str, timeout: Duration) -> Result<Value, RpcError> {
        let link = self.ui.lock().unwrap().as_ref().map(|(_, l)| l.clone());
        let Some(link) = link.filter(|_| self.ui_ready.load(Ordering::SeqCst)) else {
            return Err(RpcError::new(
                E_NO_UI,
                format!("No BetterSPICE window is connected to the control API, so `{method}` cannot run in the UI. Open the desktop app (or a browser tab on the dev server with `bspice serve` running) and wait for the agent bridge to load."),
            ));
        };
        let rid = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(rid, tx);
        let req = UiRequest { rid, method: method.into(), params, author: author.into() };
        if let Err(e) = link.send(&req) {
            self.pending.lock().unwrap().remove(&rid);
            return Err(RpcError::new(E_NO_UI, format!("Could not pass `{method}` to the BetterSPICE window: {e}.")));
        }
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                self.pending.lock().unwrap().remove(&rid);
                Err(RpcError::new(
                    E_TIMEOUT,
                    format!("The BetterSPICE window did not answer `{method}` within {} s. It may be busy or the agent bridge (ui/src/agent/bridge.ts) is not loaded. Reload the window and retry.", timeout.as_secs()),
                ))
            }
        }
    }

    /// Answer every request still waiting for the window with `why` (E_NO_UI): a reloaded or closed window never
    /// replies, and agents used to wait for the full timeout (up to 600 s for an analysis).
    pub fn fail_pending(&self, why: &str) {
        let waiting: Vec<_> = self.pending.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
        for (_, tx) in waiting {
            let _ = tx.send(Err(RpcError::new(E_NO_UI, why))); // the waiter may have timed out already
        }
    }

    /// The UI's reply to request `rid`.
    pub fn reply(&self, rid: u64, result: Option<Value>, error: Option<Value>) {
        if let Some(tx) = self.pending.lock().unwrap().remove(&rid) {
            let r = match error {
                Some(e) if !e.is_null() => Err(RpcError::from_value(&e)),
                _ => Ok(result.unwrap_or(Value::Null)),
            };
            let _ = tx.send(r);
        }
    }

    /// An event from the UI: fan out to subscribed agents (sim.frame throttled to 10 Hz per agent).
    pub fn emit(&self, event: &str, data: Value) {
        if event == "bridge.ready" {
            self.ui_ready.store(true, Ordering::SeqCst);
        } else if event == "bridge.closed" {
            self.ui_ready.store(false, Ordering::SeqCst);
            self.fail_pending("the BetterSPICE window reloaded or closed before it answered. Call again once it is back");
        }
        let msg = json!({"jsonrpc": "2.0", "method": event, "params": data}).to_string();
        let mut cl = self.clients.lock().unwrap();
        let now = Instant::now();
        cl.retain_mut(|c| {
            let Some(subs) = &c.subs else { return true };
            if !(subs.contains("*") || subs.contains(event)) {
                return true;
            }
            if event == "sim.frame" {
                if let Some(t) = c.last_frame {
                    if now.duration_since(t) < Duration::from_millis(100) {
                        return true;
                    }
                }
                c.last_frame = Some(now);
            }
            c.tx.send(msg.clone()).is_ok()
        });
    }

    fn hello(&self, agent: &str) -> Value {
        json!({
            "app": self.app_name,
            "version": env!("CARGO_PKG_VERSION"),
            "agent": agent,
            "author": format!("ai:{agent}"),
            "ui": self.ui_connected(),
            "methods": METHODS,
            "events": EVENTS,
        })
    }

    /// Handle one agent request (already authenticated).
    pub fn handle(&self, client: u64, agent: &mut String, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "hello" | "auth" => {
                if let Some(a) = params.get("agent").and_then(|v| v.as_str()) {
                    *agent = sanitize_agent(a);
                }
                Ok(self.hello(agent))
            }
            "ping" => Ok(json!("pong")),
            "subscribe" => {
                let evs: HashSet<String> = match params.get("events").and_then(|v| v.as_array()) {
                    Some(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect(),
                    None => ["*".to_string()].into_iter().collect(),
                };
                for e in &evs {
                    if e != "*" && !EVENTS.contains(&e.as_str()) {
                        return Err(RpcError::new(E_PARAMS, format!("Unknown event `{e}`. Events: {}.", EVENTS.join(", "))));
                    }
                }
                let mut cl = self.clients.lock().unwrap();
                if let Some(c) = cl.iter_mut().find(|c| c.id == client) {
                    c.subs = Some(evs.clone());
                }
                Ok(json!({"subscribed": evs.into_iter().collect::<Vec<_>>()}))
            }
            "unsubscribe" => {
                let mut cl = self.clients.lock().unwrap();
                if let Some(c) = cl.iter_mut().find(|c| c.id == client) {
                    c.subs = None;
                }
                Ok(json!({"subscribed": []}))
            }
            _ => {
                let author = format!("ai:{agent}");
                let p = if params.is_null() { json!({}) } else { params };
                match self.request_ui(method, p.clone(), &author, ui_timeout(method)) {
                    Err(e) if e.code == E_NO_UI || e.code == E_METHOD => match native(method, &p) {
                        Some(r) => r,
                        None if e.code == E_METHOD => Err(RpcError::new(E_METHOD, format!("Unknown method `{method}`. Methods: {}.", METHODS.join(", ")))),
                        None => Err(e),
                    },
                    other => other,
                }
            }
        }
    }

    /// Start listening on 127.0.0.1:`port` (background thread). Errors name the port and the likely cause.
    pub fn listen(self: &Arc<Self>, port: u16) -> Result<(), String> {
        let l = TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
            format!("Cannot listen on 127.0.0.1:{port}: {e}. Another BetterSPICE window or `bspice serve` probably owns the port. Close it or pass --port.")
        })?;
        let hub = self.clone();
        std::thread::Builder::new()
            .name("bs-agent-accept".into())
            .spawn(move || {
                for s in l.incoming().flatten() {
                    let h = hub.clone();
                    let Some(slot) = Slot::take(&hub) else {
                        // too many connections that have not authenticated: drop this one without a thread
                        continue;
                    };
                    if let Err(e) = std::thread::Builder::new().name("bs-agent-conn".into()).spawn(move || h.connection(s, slot)) {
                        eprintln!("BetterSPICE control API: cannot start a thread for a new connection ({e}). It was dropped");
                    }
                }
            })
            .map_err(|e| format!("Cannot start the control API thread: {e}."))?;
        Ok(())
    }

    fn connection(self: Arc<Self>, stream: TcpStream, mut slot: Slot) {
        // a client that connects and says nothing held a thread for good, and one that stops reading blocked its thread
        // in `send` while its events piled up in memory: the handshake has a deadline, and a stuck write ends the connection
        let _ = stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let mut path = String::from("/");
        let mut query = HashMap::new();
        let mut origin: Option<String> = None;
        let mut bearer: Option<String> = None;
        let cb = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
            path = req.uri().path().to_string();
            query = parse_query(req.uri().query().unwrap_or(""));
            origin = req.headers().get("origin").and_then(|v| v.to_str().ok()).map(|s| s.to_string());
            bearer = req.headers().get("authorization").and_then(|v| v.to_str().ok()).and_then(|s| s.strip_prefix("Bearer ")).map(|s| s.to_string());
            Ok(resp)
        };
        let Ok(mut ws) = tungstenite::accept_hdr_with_config(stream, cb, Some(ws_config(PRE_AUTH_MESSAGE, PRE_AUTH_MESSAGE))) else { return };
        let token_ok = query.get("token").map(|t| t == &self.token).unwrap_or(false) || bearer.as_deref() == Some(self.token.as_str());
        // Browsers always send Origin; reject cross-site pages that are not local.
        if let Some(o) = &origin {
            if !origin_is_local(o) && !token_ok {
                let _ = ws.send(Message::text(json!({"jsonrpc":"2.0","method":"error","params":{"message": format!("Origin {o} is not allowed to use the BetterSPICE control API.")}}).to_string()));
                let _ = ws.close(None);
                return;
            }
        }
        if path.trim_end_matches('/') == "/ui" {
            if !self.accept_ui_ws {
                let _ = ws.send(Message::text(json!({"jsonrpc":"2.0","method":"error","params":{"message":"This server is the desktop app. The UI side is the app's own window. /ui is only served by `bspice serve`."}}).to_string()));
                let _ = ws.close(None);
                return;
            }
            if origin.as_deref().map(ui_origin_ok).unwrap_or(false) || token_ok {
                drop(slot);
                ws.set_config(|c| {
                    c.max_message_size = Some(AUTH_MESSAGE);
                    c.max_frame_size = Some(AUTH_FRAME);
                });
                self.ui_connection(ws);
            } else {
                let _ = ws.close(None);
            }
            return;
        }
        let agent = query.get("agent").map(|a| sanitize_agent(a)).unwrap_or_else(|| "agent".into());
        if token_ok && !slot.promote() {
            let _ = ws.send(Message::text(json!({"jsonrpc":"2.0","method":"error","params":{"code":E_AUTH,"message":"Too many connections to the BetterSPICE control API."}}).to_string()));
            let _ = ws.close(None);
            return;
        }
        if token_ok {
            ws.set_config(|c| {
                c.max_message_size = Some(AUTH_MESSAGE);
                c.max_frame_size = Some(AUTH_FRAME);
            });
        }
        self.agent_connection(ws, token_ok, agent, slot);
    }

    fn agent_connection(self: Arc<Self>, mut ws: WebSocket<TcpStream>, mut authed: bool, mut agent: String, mut slot: Slot) {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel::<String>();
        self.clients.lock().unwrap().push(Client { id, tx: tx.clone(), subs: None, last_frame: None });
        let _ = ws.get_ref().set_read_timeout(Some(Duration::from_millis(25)));
        let deadline = Instant::now() + Duration::from_millis(self.auth_deadline_ms.load(Ordering::SeqCst));
        // Requests are handled on worker threads so a slow UI call never blocks events or other requests.
        loop {
            if !authed && Instant::now() >= deadline {
                // an idle unauthenticated socket held a thread for good (OR2 A1)
                let _ = ws.send(Message::text(json!({"jsonrpc":"2.0","id":null,"error":{"code":E_AUTH,"message":"Not authenticated in time: the connection was closed. Connect with ?token=<token> or call auth {token} within a few seconds."}}).to_string()));
                let _ = ws.close(None);
                let _ = ws.flush();
                break;
            }
            match ws.read() {
                Ok(Message::Text(t)) => {
                    if !authed && t.len() > 4096 {
                        // never parse a big message from a client that has not authenticated (OR2 A2)
                        let _ = ws.send(Message::text(json!({"jsonrpc":"2.0","id":null,"error":{"code":E_AUTH,"message":"Not authenticated: the message is too large for a client that has not called auth {token}."}}).to_string()));
                        let _ = ws.close(None);
                        let _ = ws.flush();
                        break;
                    }
                    let Ok(v) = serde_json::from_str::<Value>(&t) else {
                        let _ = tx.send(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error: the message is not valid JSON."}}).to_string());
                        continue;
                    };
                    if v.is_array() {
                        let _ = tx.send(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Batch requests are not supported: send one JSON-RPC request per message."}}).to_string());
                        continue;
                    }
                    let rid = v.get("id").cloned().unwrap_or(Value::Null);
                    // a request without a string `method` was forwarded to the window as `` and answered "no window
                    // is connected" (or nothing at all)
                    let Some(method) = v.get("method").and_then(|m| m.as_str()).filter(|m| !m.is_empty()).map(|m| m.to_string()) else {
                        if !rid.is_null() || v.get("result").is_none() && v.get("error").is_none() {
                            let _ = tx.send(json!({"jsonrpc":"2.0","id":rid,"error":{"code":-32600,"message":"Invalid Request: the message needs a string `method` (see docs/AGENT_API.md)."}}).to_string());
                        }
                        continue;
                    };
                    let params = v.get("params").cloned().unwrap_or(Value::Null);
                    if !authed {
                        if method == "auth" && params.get("token").and_then(|t| t.as_str()) == Some(self.token.as_str()) {
                            if !slot.promote() {
                                let _ = tx.send(json!({"jsonrpc":"2.0","id":rid,"error":{"code":E_AUTH,"message":"Too many connections to the BetterSPICE control API."}}).to_string());
                                let _ = drain(&mut ws, &rx);
                                break;
                            }
                            authed = true;
                            ws.set_config(|c| {
                                c.max_message_size = Some(AUTH_MESSAGE);
                                c.max_frame_size = Some(AUTH_FRAME);
                            });
                        } else {
                            let path = self.token_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| token_path().display().to_string());
                            let _ = tx.send(json!({"jsonrpc":"2.0","id":rid,"error":{"code":E_AUTH,"message":format!("Not authenticated. Connect with ?token=<token> or call auth {{token}} first. The token is in {path}.")}}).to_string());
                            continue;
                        }
                    }
                    if method == "hello" || method == "auth" || method == "subscribe" || method == "unsubscribe" || method == "ping" {
                        let r = self.handle(id, &mut agent, &method, params);
                        if !rid.is_null() {
                            let _ = tx.send(rpc_response(&rid, r).to_string());
                        }
                        continue;
                    }
                    let hub = self.clone();
                    let tx2 = tx.clone();
                    let mut ag = agent.clone();
                    std::thread::spawn(move || {
                        let r = hub.handle(id, &mut ag, &method, params);
                        if !rid.is_null() {
                            let _ = tx2.send(rpc_response(&rid, r).to_string());
                        }
                    });
                }
                Ok(Message::Ping(p)) => {
                    let _ = ws.send(Message::Pong(p));
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
                Err(_) => break,
            }
            if !drain(&mut ws, &rx) {
                break;
            }
        }
        self.clients.lock().unwrap().retain(|c| c.id != id);
    }

    /// Relay mode: a browser tab is the UI. Requests go out as JSON-RPC requests; replies and events come back.
    fn ui_connection(self: Arc<Self>, mut ws: WebSocket<TcpStream>) {
        let (tx, rx) = channel::<String>();
        struct WsLink(Mutex<Sender<String>>);
        impl UiLink for WsLink {
            fn send(&self, req: &UiRequest) -> Result<(), String> {
                self.0.lock().unwrap().send(req.to_value().to_string()).map_err(|_| "the browser tab disconnected".to_string())
            }
        }
        let link_id = self.next.fetch_add(1, Ordering::SeqCst);
        *self.ui.lock().unwrap() = Some((link_id, Arc::new(WsLink(Mutex::new(tx)))));
        self.ui_ready.store(true, Ordering::SeqCst);
        eprintln!("bspice serve: browser UI connected");
        let _ = ws.get_ref().set_read_timeout(Some(Duration::from_millis(25)));
        loop {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                    if let Some(id) = v.get("id").and_then(|i| i.as_u64()) {
                        if v.get("method").is_none() {
                            self.reply(id, v.get("result").cloned(), v.get("error").cloned());
                            continue;
                        }
                    }
                    if let Some(m) = v.get("method").and_then(|m| m.as_str()) {
                        let data = v.get("params").cloned().unwrap_or(Value::Null);
                        if m == "event" {
                            let ev = data.get("event").and_then(|e| e.as_str()).unwrap_or("").to_string();
                            self.emit(&ev, data.get("data").cloned().unwrap_or(Value::Null));
                        } else {
                            self.emit(m, data);
                        }
                    }
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
                Err(_) => break,
            }
            if !drain(&mut ws, &rx) {
                break;
            }
        }
        let mut ui = self.ui.lock().unwrap();
        if ui.as_ref().map(|(i, _)| *i == link_id).unwrap_or(false) {
            *ui = None;
            self.ui_ready.store(false, Ordering::SeqCst);
            drop(ui);
            self.fail_pending("the browser tab disconnected before it answered. Call again once it is back");
        }
        eprintln!("bspice serve: browser UI disconnected");
    }
}

fn drain(ws: &mut WebSocket<TcpStream>, rx: &Receiver<String>) -> bool {
    loop {
        match rx.recv_timeout(Duration::from_millis(0)) {
            Ok(m) => {
                if ws.send(Message::text(m)).is_err() {
                    return false;
                }
            }
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return true,
        }
    }
}

pub fn rpc_response(id: &Value, r: Result<Value, RpcError>) -> Value {
    match r {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e.to_value()}),
    }
}

pub fn sanitize_agent(a: &str) -> String {
    let s: String = a.chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ')).take(40).collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "agent".into()
    } else {
        s
    }
}

/// Headless fallbacks used when no UI is connected (or the UI does not implement the method).
/// `list_examples` filters: `query` (every word must appear in the name, file, category or description),
/// `category` (exact, case-insensitive), then `offset` / `limit`.
pub fn filter_examples(list: Vec<crate::examples::ExampleInfo>, p: &Value) -> Vec<crate::examples::ExampleInfo> {
    let words: Vec<String> = p.get("query").and_then(|v| v.as_str()).unwrap_or("").to_lowercase().split_whitespace().map(|s| s.to_string()).collect();
    let cat = p.get("category").and_then(|v| v.as_str()).map(|s| s.to_lowercase());
    let offset = p.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let limit = p.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize).unwrap_or(usize::MAX);
    list.into_iter()
        .filter(|e| cat.as_ref().is_none_or(|c| e.category.to_lowercase() == *c))
        .filter(|e| {
            let hay = format!("{} {} {} {}", e.name, e.file, e.category, e.description).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .skip(offset)
        .take(limit)
        .collect()
}

pub fn native(method: &str, p: &Value) -> Option<Result<Value, RpcError>> {
    let diag_err = |d: Vec<crate::diag::DiagJson>| {
        let first = d.iter().find(|x| x.is_error()).or(d.first()).map(|x| format!("{} {}", x.message, x.fix)).unwrap_or_default();
        RpcError { code: -32010, message: first, data: Some(json!({"diags": d})) }
    };
    match method {
        "list_examples" => Some(match crate::examples::find_examples_dir() {
            Some(d) => Ok(serde_json::to_value(filter_examples(crate::examples::list_examples(&d), p)).unwrap_or(Value::Null)),
            None => Err(RpcError::new(-32010, "No examples folder found. Set BSPICE_EXAMPLES to the folder holding the .bsc examples.")),
        }),
        "list_parts" | "create_part" => Some(crate::mcp::Headless::default().call(method, p)),
        "validate" => {
            let j = p.get("json").map(|v| if v.is_string() { v.as_str().unwrap().to_string() } else { v.to_string() })?;
            Some(Ok(json!({"diags": crate::sim::validate(&j)})))
        }
        "simulate" => {
            let j = p.get("json").map(|v| if v.is_string() { v.as_str().unwrap().to_string() } else { v.to_string() })?;
            let a = p.get("analysis").and_then(|v| v.as_str()).unwrap_or("op");
            Some(crate::sim::simulate(&j, a, p.get("params").unwrap_or(p)).map_err(diag_err))
        }
        _ => None,
    }
}

#[cfg(all(test, unix))]
mod token_tests {
    #[test]
    fn the_token_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("bs-token-{}", std::process::id()));
        std::fs::write(&p, "x").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        super::private_to_user(&p);
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod conn_tests {
    use super::*;

    fn free_port() -> u16 {
        TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
    }

    fn connect(port: u16) -> WebSocket<TcpStream> {
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tungstenite::client(format!("ws://127.0.0.1:{port}/"), s).unwrap().0
    }

    /// An error reply that carries E_AUTH, or the end of the connection.
    fn expect_auth_error_then_close(ws: &mut WebSocket<TcpStream>) {
        let mut saw = false;
        for _ in 0..4 {
            match ws.read() {
                Ok(Message::Text(t)) => saw |= t.contains(&E_AUTH.to_string()),
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
        assert!(saw, "no E_AUTH error before the close");
    }

    #[test]
    fn idle_unauthenticated_connection_is_closed_with_e_auth() {
        let hub = Hub::new("tok".into(), None, false, "t");
        hub.auth_deadline_ms.store(600, Ordering::SeqCst);
        let port = free_port();
        hub.listen(port).unwrap();
        let mut ws = connect(port);
        let t0 = Instant::now();
        expect_auth_error_then_close(&mut ws);
        assert!(t0.elapsed() < Duration::from_secs(4), "took {:?}", t0.elapsed());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(hub.unauth.load(Ordering::SeqCst), 0, "the slot was not freed");
    }

    #[test]
    fn unauthenticated_connections_are_capped() {
        let hub = Hub::new("tok".into(), None, false, "t");
        hub.max_unauth.store(3, Ordering::SeqCst);
        let port = free_port();
        hub.listen(port).unwrap();
        let mut keep: Vec<_> = (0..3).map(|_| connect(port)).collect();
        // the fourth is dropped before the handshake answers
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        assert!(tungstenite::client(format!("ws://127.0.0.1:{port}/"), s).is_err());
        // an authenticated connection leaves its slot free
        keep[0].send(Message::text(json!({"jsonrpc":"2.0","id":1,"method":"auth","params":{"token":"tok"}}).to_string())).unwrap();
        let _ = keep[0].read();
        std::thread::sleep(Duration::from_millis(200));
        let _ok = connect(port);
    }

    #[test]
    fn a_big_message_before_auth_is_refused_not_parsed() {
        let hub = Hub::new("tok".into(), None, false, "t");
        let port = free_port();
        hub.listen(port).unwrap();
        let mut ws = connect(port);
        // 2 MiB of a JSON array: over the pre-auth limit
        let big = format!("[{}0]", "1,".repeat(1 << 20));
        let _ = ws.send(Message::text(big));
        let mut parsed = false;
        for _ in 0..4 {
            match ws.read() {
                Ok(Message::Text(t)) => parsed |= t.contains("Batch requests"),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        assert!(!parsed, "the message was parsed before authentication");
        // the same size works after auth (limit lifted)
        let mut ws = connect(port);
        ws.send(Message::text(json!({"jsonrpc":"2.0","id":1,"method":"auth","params":{"token":"tok"}}).to_string())).unwrap();
        let _ = ws.read();
        let big = format!("[{}0]", "1,".repeat(1 << 20));
        ws.send(Message::text(big)).unwrap();
        let mut batch = false;
        for _ in 0..4 {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    batch |= t.contains("Batch requests");
                    if batch {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        assert!(batch, "an authenticated client's big message was not answered");
    }
}
