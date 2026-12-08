//! Control API for AI agents: WebSocket JSON-RPC 2.0 on 127.0.0.1:47800 (docs/AGENT_API.md).
//!
//! The protocol core is `bs_cli::hub::Hub` (shared with the `bspice serve` browser relay). Here it is
//! wired to the webview:
//! - agent request -> Tauri event `agent://request` `{ rid, method, params, author }` to the window;
//! - the in-webview bridge (ui/src/agent/bridge.ts) answers with the `agent_reply` command;
//! - the bridge pushes editor events with `agent_emit(event, data)`; the hub fans them out to agents.
//! The token lives in `%USERPROFILE%/.bspice/agent-token` on Windows (bs_cli::hub::token_path says why), created on first run.
use bs_cli::hub::{Hub, UiLink, UiRequest};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};
use tauri::{Emitter, Manager};

static HUB: OnceLock<Arc<Hub>> = OnceLock::new();
static START_ERROR: OnceLock<String> = OnceLock::new();

pub fn hub() -> Option<&'static Arc<Hub>> {
    HUB.get()
}

/// Why agents cannot reach this window (another one has the port), if they cannot.
pub fn start_error() -> Option<&'static String> {
    START_ERROR.get()
}

struct WebviewLink(tauri::AppHandle);

impl UiLink for WebviewLink {
    fn send(&self, req: &UiRequest) -> Result<(), String> {
        let w = self.0.get_webview_window("main").ok_or("the main window is closed")?;
        w.emit("agent://request", json!({"rid": req.rid, "method": req.method, "params": req.params, "author": req.author}))
            .map_err(|e| e.to_string())
    }
}

pub fn start(app: tauri::AppHandle) {
    let port = bs_cli::mcp::env_port();
    let (token, path) = match bs_cli::hub::load_or_create_token() {
        Ok(t) => t,
        Err(e) => {
            log!("BetterSPICE control API disabled: {e}");
            let _ = START_ERROR.set(e);
            return;
        }
    };
    let hub = Hub::new(token, Some(path), false, "BetterSPICE desktop");
    hub.set_ui(Arc::new(WebviewLink(app.clone())));
    if let Err(e) = hub.listen(port) {
        log!("BetterSPICE control API disabled: {e}");
        let _ = START_ERROR.set(e);
    } else {
        log!("BetterSPICE control API listening on ws://127.0.0.1:{port}");
    }
    let _ = HUB.set(hub);
}

/// Bridge -> hub: reply to request `rid` (exactly one of `result` / `error`).
#[tauri::command]
pub fn agent_reply(rid: u64, result: Option<Value>, error: Option<Value>) {
    if let Some(h) = hub() {
        h.reply(rid, result, error);
    }
}

/// Bridge -> hub: an editor event (`circuit.changed`, `sim.frame`, ...). `bridge.ready` marks the UI as connected.
/// `bridge.closed` (the page unloads: reload or close) also sends files from later Explorer launches back to the
/// queue until the reloaded page collects them (`take_open_requests`), instead of to a page that no longer listens.
#[tauri::command]
pub fn agent_emit<R: tauri::Runtime>(app: tauri::AppHandle<R>, event: String, data: Value) {
    if event == "bridge.closed" {
        crate::desktop::page_unloading(&app);
    }
    if let Some(h) = hub() {
        h.emit(&event, data);
    }
}

/// Status for the UI (agent presence, settings): port, token file, connected agents, start error.
#[tauri::command]
pub fn agent_info() -> Value {
    match hub() {
        Some(h) => json!({
            "listening": START_ERROR.get().is_none(),
            "port": bs_cli::mcp::env_port(),
            "tokenPath": h.token_path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "agents": h.agent_count(),
            "uiReady": h.ui_connected(),
            "error": START_ERROR.get(),
        }),
        // still starting on its thread (setup spawns it): not an error yet
        None if START_ERROR.get().is_none() => json!({"listening": null, "starting": true}),
        None => json!({"listening": false, "error": START_ERROR.get()}),
    }
}
