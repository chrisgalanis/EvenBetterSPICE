//! Vendor-model commands (AG11, crates/bs-models, docs/MODELS.md).
//!
//! - `simulate_accurate({ json, analysis, params?, baseDir? }) -> { engine: "ngspice", analysis, netlist, waves, diags }`
//!   Exports the circuit with every vendor-model part (`p.model` + `p.lib` | `p.modelId`, optional
//!   `p.pinmap`) replaced by the extracted vendor definition and runs it in ngspice. Rejects with Diag[].
//! - `needs_accurate({ json }) -> bool`: true when the circuit has vendor-model or `subckt` parts, i.e.
//!   Simulate should call `simulate_accurate` instead of the engine.
use serde_json::Value;

use bs_cli::models_cmd::bs_models;

#[tauri::command]
pub async fn simulate_accurate(json: String, analysis: String, params: Option<Value>, base_dir: Option<String>) -> Result<Value, Value> {
    let params = params.unwrap_or(Value::Null);
    let base = std::path::PathBuf::from(base_dir.unwrap_or_else(|| ".".into()));
    let res = tauri::async_runtime::spawn_blocking(move || bs_models::accurate::simulate_accurate(&json, &analysis, &params, &base)).await;
    match res {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(diags)) => Err(serde_json::to_value(diags).unwrap_or(Value::Null)),
        Err(e) => Err(Value::String(format!("The accurate-mode simulation thread crashed: {e}. Save the circuit and report it with the file attached."))),
    }
}

/// `export_accurate_deck({ json, path? })`: the netlist with the vendor definitions spliced in, for File > Export SPICE
/// netlist; null when the circuit has no vendor-model part. `path` is the circuit's file, for models next to it.
#[tauri::command]
pub async fn export_accurate_deck(json: String, path: Option<String>) -> Result<Option<String>, Value> {
    let base = path.as_deref().and_then(|p| std::path::Path::new(p).parent()).filter(|p| p.is_absolute()).map(|p| p.to_path_buf()).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let res = tauri::async_runtime::spawn_blocking(move || bs_models::accurate::export_deck_json(&json, &base)).await;
    match res {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(diags)) => Err(serde_json::to_value(diags).unwrap_or(Value::Null)),
        Err(e) => Err(Value::String(format!("The netlist export thread crashed: {e}. Save the circuit and report it with the file attached."))),
    }
}

#[tauri::command]
pub async fn needs_accurate(json: String) -> Result<bool, Value> {
    match bs_models::accurate::needs_accurate_json(&json) {
        Ok(b) => Ok(b),
        Err(d) => Err(serde_json::to_value(d).unwrap_or(Value::Null)),
    }
}

/// `model_text({ json, partId, path? }) -> { model, text }`: the vendor definition of a part's model with what it needs, the
/// text "Edit a copy of this model" starts from (the vendor's own text, nothing converted). `path` is the circuit's file.
#[tauri::command]
pub async fn model_text(json: String, part_id: String, path: Option<String>) -> Result<Value, Value> {
    let base = path.as_deref().and_then(|p| std::path::Path::new(p).parent()).filter(|p| p.is_absolute()).map(|p| p.to_path_buf()).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let res = tauri::async_runtime::spawn_blocking(move || bs_models::accurate::model_text_json(&json, &part_id, &base)).await;
    match res {
        Ok(Ok((model, text))) => Ok(serde_json::json!({ "model": model, "text": text })),
        Ok(Err(diags)) => Err(serde_json::to_value(diags).unwrap_or(Value::Null)),
        Err(e) => Err(Value::String(format!("The model text thread crashed: {e}."))),
    }
}

/// The `bspice` that runs the model workers: the sidecar next to the app (`bspice.exe`), else the development build's name.
pub fn bspice_exe() -> Result<std::path::PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| format!("Cannot find the app's folder: {e}"))?;
    let dir = me.parent().ok_or("Cannot find the app's folder.")?;
    let names: &[&str] = if cfg!(windows) { &["bspice.exe", "bspice-x86_64-pc-windows-msvc.exe"] } else { &["bspice"] };
    names.iter().map(|n| dir.join(n)).find(|p| p.is_file()).ok_or_else(|| "The bspice program that runs the model benches is not next to the app.".to_string())
}

/// `model_measure({ id }) -> { id, mpn, kind, status, m, ms, cached }`: run the bench on one catalog model now (the Key figures
/// section asks for it when the catalog stores no result). Runs in a worker process on a worker thread, so a model that hangs
/// ngspice cannot freeze the window; the result is kept in the app's data folder, so a model is measured once.
#[tauri::command]
pub async fn model_measure<R: tauri::Runtime>(app: tauri::AppHandle<R>, id: String) -> Result<Value, String> {
    use tauri::Manager;
    let cache = app.path().app_data_dir().ok().map(|d| d.join("model-figures"));
    let res = tauri::async_runtime::spawn_blocking(move || {
        let dir = bs_models::catalog::Catalog::find_default().ok_or("The model catalog is not installed with this copy of BetterSPICE.")?;
        let cat = bs_models::catalog::Catalog::open(&dir)?;
        let exe = bspice_exe()?;
        bs_models::info::measure(&cat, &id, &exe, 90, cache.as_deref())
    })
    .await;
    match res {
        Ok(r) => r,
        Err(e) => Err(format!("The bench thread crashed: {e}.")),
    }
}
