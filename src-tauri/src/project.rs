//! New projects for Jarvis (desktop app): a folder of its own with the circuit in it, inside the folder the user chose for projects.
//! Firmware goes beside the circuit (sketch.rs). The user is asked once for the projects folder.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri_plugin_dialog::DialogExt;

fn remembered() -> PathBuf {
    crate::commands::config_dir().join("projects-folder.txt")
}

/// `BSPICE_PROJECTS` names the folder itself (the tests).
fn known() -> Option<PathBuf> {
    let p = std::env::var_os("BSPICE_PROJECTS").map(PathBuf::from).or_else(|| std::fs::read_to_string(remembered()).ok().map(|s| PathBuf::from(s.trim())))?;
    Some(p).filter(|p| p.is_absolute() && p.is_dir())
}

/// A folder name from what the project is called: small letters of any alphabet, digits and dashes.
fn slug(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-").chars().take(48).collect::<String>();
    // names Windows keeps for devices
    let device = ["con", "prn", "aux", "nul"].contains(&s.as_str()) || (s.len() == 4 && (s.starts_with("com") || s.starts_with("lpt")));
    if s.is_empty() || device { format!("project{}{s}", if s.is_empty() { "" } else { "-" }) } else { s.trim_end_matches('-').into() }
}

/// A new folder, never one that is there.
fn create(projects: &Path, name: &str) -> Result<PathBuf, String> {
    let base = slug(name);
    for n in 1..1000 {
        let id = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let dir = projects.join(&id);
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                let file = dir.join(format!("{id}.bsc"));
                let doc = json!({ "bsc": 1, "name": name.trim(), "parts": [], "wires": [], "labels": [], "probes": [] });
                std::fs::write(&file, format!("{doc:#}\n")).map_err(|e| format!("Cannot write {}: {e}", file.display()))?;
                return Ok(file);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("Cannot make the folder {}: {e}", dir.display())),
        }
    }
    Err("There are too many projects with this name.".into())
}

/// `project_new({name, near, choose}) -> {circuit, text} | null`: makes the folder and the empty circuit. The first time, and with `choose`, the user picks
/// the folder for projects (null: cancelled). `near`: the open circuit, whose project's neighbours are offered first.
#[tauri::command]
pub async fn project_new<R: tauri::Runtime>(app: tauri::AppHandle<R>, name: String, near: Option<String>, choose: Option<bool>) -> Result<Option<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let projects = match known().filter(|_| choose != Some(true)) {
            Some(p) => p,
            None => {
                let mut d = app.dialog().file().set_title("Choose the folder for your projects");
                if let Some(dir) = near.as_deref().and_then(|n| Path::new(n).parent()?.parent()).filter(|d| d.is_absolute() && d.is_dir()) {
                    d = d.set_directory(dir);
                }
                let Some(f) = d.blocking_pick_folder() else { return Ok(None) };
                let p = f.into_path().map_err(|e| format!("The chosen folder is not on this computer ({e})."))?;
                let _ = std::fs::create_dir_all(crate::commands::config_dir());
                std::fs::write(remembered(), p.to_string_lossy().as_bytes()).map_err(|e| format!("Cannot remember the folder: {e}"))?;
                p
            }
        };
        let file = create(&projects, &name)?;
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        Ok(Some(json!({ "circuit": file.to_string_lossy(), "text": text })))
    })
    .await
    .map_err(|e| format!("The project could not be made ({e})."))?
}

/// The circuits of the projects, the last changed first.
fn list(projects: &Path) -> Vec<PathBuf> {
    let dirs = std::fs::read_dir(projects).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.'));
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = dirs
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "bsc"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().map(|(_, p)| p).take(100).collect()
}

/// `project_list() -> {folder, circuits}`: `folder` is null until the user has chosen one.
#[tauri::command(async)]
pub fn project_list() -> Value {
    let Some(p) = known() else { return json!({ "folder": null, "circuits": [] }) };
    json!({ "folder": p.to_string_lossy(), "circuits": list(&p).iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_folder_of_its_own() {
        assert_eq!(slug("Allergy  Wristband / Alarm!"), "allergy-wristband-alarm");
        assert_eq!((slug("../.."), slug("CON"), slug("Θερμόμετρο 2")), ("project".into(), "project-con".into(), "θερμόμετρο-2".into()));
        let dir = std::env::temp_dir().join(format!("bs-project-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = create(&dir, "Plant \"water\"").unwrap();
        let b = create(&dir, "Plant water").unwrap();
        assert_eq!((a, b), (dir.join("plant-water/plant-water.bsc"), dir.join("plant-water-2/plant-water-2.bsc")));
        assert_eq!(list(&dir).len(), 2);
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("plant-water/plant-water.bsc")).unwrap()).unwrap();
        assert_eq!(doc["name"], "Plant \"water\"");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
