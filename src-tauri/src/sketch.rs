//! Firmware source for Jarvis and other agents (desktop app): read, change and build the Arduino sketches that belong to the open circuit.
//!
//! All of it happens in the folder `firmware` beside the saved circuit: `firmware/<name>/<name>.ino` is a sketch, and a build
//! goes to `firmware/build/<build name>`. Only source files can be written. The build is `arduino-cli compile` with a board and plain
//! -D values: no shell and no script of the project runs, and a sketch with its own compiler options (`build_opt.h`) is refused,
//! because those can load a program into the compiler. A copy of the sketch in the settings folder is what gets built.
//! What an answer of Jarvis changed is kept in memory, so that the user can take it back.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SOURCE: &[&str] = &["ino", "h", "hpp", "c", "cpp"];
const READABLE: &[&str] = &["ino", "h", "hpp", "c", "cpp", "cc", "s", "sh", "md", "txt", "csv", "ini", "json", "yaml", "yml"];
const MAX_FILE: usize = 400_000;
const MAX_FILES: usize = 200;
/// The control API waits 600 s for the window.
const MAX_BUILD: Duration = Duration::from_secs(570);
/// Compiler text in an answer. The first errors matter most.
const MAX_LOG: usize = 6000;
/// Answers whose changes can still be taken back.
const KEEP: usize = 8;

/// A file before an answer first touched it, and what the answer left in it.
struct Change {
    before: Option<Vec<u8>>,
    after: u64,
}

#[derive(Default)]
pub struct SketchState {
    undo: Mutex<Vec<(String, BTreeMap<PathBuf, Change>)>>,
    build: Mutex<Option<Child>>,
    /// one build at a time
    busy: Mutex<()>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn digest(b: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn text_of(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The firmware folder of a circuit. It need not exist yet.
fn root(circuit: &str) -> Result<PathBuf, String> {
    let c = Path::new(circuit);
    if !c.is_absolute() || ext(c) != "bsc" || !c.is_file() {
        return Err("The circuit is not saved yet. Its firmware is kept in the folder `firmware` beside it: ask the user to save the circuit first.".into());
    }
    let dir = c.parent().unwrap_or(c).canonicalize().map_err(|e| format!("Cannot open the folder of the circuit: {e}"))?;
    let root = dir.join("firmware");
    // a link would put the project somewhere else
    match root.canonicalize() {
        Ok(r) if r != root => Err(format!("{} is a link to another folder. Jarvis works only in a real folder beside the circuit.", root.display())),
        _ => Ok(root),
    }
}

/// `file` as a path inside `root`: no way out through `..`, a link or a hidden folder.
fn inside(root: &Path, file: &str) -> Result<PathBuf, String> {
    let no = || format!("`{file}` is not a file of this project. Give the path below the firmware folder, as firmware_project lists it.");
    let rel = Path::new(file);
    let parts: Vec<String> = rel.components().map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().into_owned()) } else { None }).collect::<Option<_>>().ok_or_else(no)?;
    if parts.is_empty() || parts.len() > 4 || parts.iter().any(|n| n.starts_with('.') || n.contains([':', '\\'])) || parts[0].eq_ignore_ascii_case("build") {
        return Err(no());
    }
    let path = root.join(rel);
    // the nearest part of the path that exists must be where it seems to be
    let mut at = path.as_path();
    while at.symlink_metadata().is_err() {
        at = at.parent().ok_or_else(no)?;
    }
    if at.starts_with(root) && !at.canonicalize().is_ok_and(|c| c.starts_with(root)) {
        return Err(no());
    }
    Ok(path)
}

fn files(root: &Path, dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let mut list: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    list.sort_by_key(|e| e.file_name());
    for e in list {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if name.starts_with('.') || out.len() >= MAX_FILES {
            continue;
        }
        if kind.is_dir() && depth < 3 && !name.eq_ignore_ascii_case("build") {
            files(root, &e.path(), depth + 1, out);
        } else if kind.is_file() && READABLE.contains(&ext(&e.path()).as_str()) {
            out.extend(e.path().strip_prefix(root).map(Path::to_path_buf));
        }
    }
}

/// Sketches: a folder with an .ino file of the same name, as the path below the firmware folder.
fn sketches(files: &[PathBuf]) -> Vec<String> {
    files.iter().filter(|f| ext(f) == "ino" && f.parent().and_then(Path::file_name).is_some_and(|d| Some(d) == f.file_stem())).map(|f| text_of(f.parent().unwrap())).collect()
}

/// PATH, the usual install folders, and the copy inside the Arduino IDE.
fn find_cli() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "arduino-cli.exe" } else { "arduino-cli" };
    let mut dirs = crate::chat::search_dirs();
    let ide = "resources/app/lib/backend/resources";
    if cfg!(target_os = "macos") {
        dirs.push("/Applications/Arduino IDE.app/Contents/Resources/app/lib/backend/resources".into());
    } else if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(Path::new(&d).join("Programs/Arduino IDE").join(ide));
    }
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

/// `sketch_project({circuit}) -> {folder, files, sketches, arduinoCli, now}`.
#[tauri::command(async)]
pub fn sketch_project(circuit: String) -> Result<Value, String> {
    let root = root(&circuit)?;
    let mut list = Vec::new();
    files(&root, &root, 0, &mut list);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let shown: Vec<Value> = list.iter().map(|f| json!({ "path": text_of(f), "bytes": root.join(f).metadata().map(|m| m.len()).unwrap_or(0) })).collect();
    Ok(json!({ "folder": text_of(&root), "files": shown, "sketches": sketches(&list), "arduinoCli": find_cli().is_some(), "now": now }))
}

/// `sketch_read({circuit, file}) -> text`.
#[tauri::command(async)]
pub fn sketch_read(circuit: String, file: String) -> Result<String, String> {
    let path = inside(&root(&circuit)?, &file)?;
    if !READABLE.contains(&ext(&path).as_str()) {
        return Err(format!("`{file}` is not a source or text file."));
    }
    if path.metadata().is_ok_and(|m| m.len() > MAX_FILE as u64) {
        return Err(format!("`{file}` is too big to read."));
    }
    std::fs::read_to_string(&path).map_err(|e| format!("Cannot read `{file}`: {e}"))
}

#[derive(Deserialize)]
pub struct Edit {
    old: String,
    new: String,
}

/// Every edit in order. The text to replace must be there exactly once.
fn edited(mut text: String, edits: &[Edit], file: &str) -> Result<String, String> {
    for (i, e) in edits.iter().enumerate() {
        let n = if e.old.is_empty() { 0 } else { text.matches(&e.old).count() };
        if n != 1 {
            let what = if n == 0 { "is not in the file".into() } else { format!("is there {n} times: take more of the lines around it") };
            return Err(format!("Nothing was written. Edit {} of `{file}`: the `old` text {what}. Read the file again if it may have changed.", i + 1));
        }
        text = text.replacen(&e.old, &e.new, 1);
    }
    Ok(text)
}

/// A file is there whole or not at all.
fn put(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_file_name(format!(".{}.tmp", path.file_name().unwrap_or_default().to_string_lossy()));
    std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot write {}: {e}", path.display())
    })
}

impl SketchState {
    /// Writes a file and remembers what was there before this answer.
    fn write(&self, answer: Option<&str>, path: &Path, bytes: &[u8]) -> Result<(), String> {
        std::fs::create_dir_all(path.parent().unwrap_or(path)).map_err(|e| format!("Cannot make the folder of {}: {e}", path.display()))?;
        let before = std::fs::read(path).ok();
        put(path, bytes)?;
        let Some(answer) = answer else { return Ok(()) };
        let mut undo = locked(&self.undo);
        if !undo.iter().any(|(a, _)| a == answer) {
            undo.push((answer.into(), BTreeMap::new()));
            if undo.len() > KEEP {
                undo.remove(0);
            }
        }
        let of = &mut undo.iter_mut().find(|(a, _)| a == answer).unwrap().1;
        of.entry(path.into()).or_insert(Change { before, after: 0 }).after = digest(bytes);
        Ok(())
    }

    /// Puts every file back as it was before the answer, or none when one has been changed since.
    fn take_back(&self, answer: &str) -> Result<usize, String> {
        let mut undo = locked(&self.undo);
        let i = undo.iter().position(|(a, _)| a == answer).ok_or("The earlier firmware files are not kept any more.")?;
        for (path, c) in &undo[i].1 {
            if std::fs::read(path).map(|b| digest(&b)).ok() != Some(c.after) {
                return Err(format!("Nothing was undone: {} has been changed since.", path.display()));
            }
        }
        for (path, c) in &undo[i].1 {
            match &c.before {
                Some(b) => put(path, b)?,
                None => std::fs::remove_file(path).map_err(|e| format!("Cannot remove {}: {e}", path.display()))?,
            }
        }
        Ok(undo.remove(i).1.len())
    }
}

/// `sketch_write({circuit, file, text | edits, answer}) -> {path, bytes, created}`.
#[tauri::command(async)]
pub fn sketch_write(state: tauri::State<SketchState>, circuit: String, file: String, text: Option<String>, edits: Option<Vec<Edit>>, answer: Option<String>) -> Result<Value, String> {
    write(&state, &circuit, &file, text, edits, answer.as_deref())
}

fn write(state: &SketchState, circuit: &str, file: &str, text: Option<String>, edits: Option<Vec<Edit>>, answer: Option<&str>) -> Result<Value, String> {
    let path = inside(&root(circuit)?, file)?;
    let own_options = path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("build_opt.h"));
    if !SOURCE.contains(&ext(&path).as_str()) || own_options {
        return Err(format!("`{file}` cannot be written. Only source files can: .{}, and not build_opt.h.", SOURCE.join(", .")));
    }
    let there = path.exists();
    let text = match (text, edits) {
        (Some(t), None) => t,
        (None, Some(e)) if !e.is_empty() => edited(std::fs::read_to_string(&path).map_err(|e| format!("Cannot read `{file}`: {e}"))?, &e, file)?,
        _ => return Err("Give either `text` (the whole file) or `edits` (a list of {old, new}).".into()),
    };
    if text.len() > MAX_FILE {
        return Err(format!("`{file}` would be too big."));
    }
    state.write(answer, &path, text.as_bytes())?;
    Ok(json!({ "path": file, "bytes": text.len(), "created": !there }))
}

/// `sketch_undo({answer}) -> files put back`.
#[tauri::command(async)]
pub fn sketch_undo(state: tauri::State<SketchState>, answer: String) -> Result<usize, String> {
    state.take_back(&answer)
}

/// Makes `to` the same as the sketch folder `from`, without links, hidden files and `build`. Files that are the same stay, so that they are not compiled again.
fn mirror(from: &Path, to: &Path, depth: usize) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let mut keep = Vec::new();
    for e in std::fs::read_dir(from)? {
        let (e, name) = e.map(|e| { let n = e.file_name(); (e, n) })?;
        let (kind, shown) = (e.file_type()?, name.to_string_lossy().into_owned());
        let dst = to.join(&name);
        if shown.starts_with('.') || shown.eq_ignore_ascii_case("build") {
            continue;
        } else if kind.is_dir() && depth < 8 {
            mirror(&e.path(), &dst, depth + 1)?;
        } else if kind.is_file() {
            let new = std::fs::read(e.path())?;
            if std::fs::read(&dst).ok().as_deref() != Some(&new) {
                std::fs::write(&dst, new)?;
            }
        } else {
            continue;
        }
        keep.push(name);
    }
    for e in std::fs::read_dir(to)?.flatten().filter(|e| !keep.contains(&e.file_name())) {
        if e.file_type()?.is_dir() { std::fs::remove_dir_all(e.path())? } else { std::fs::remove_file(e.path())? }
    }
    Ok(())
}

fn word(s: &str, more: &str) -> bool {
    !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// The compiler options for the -D values. Only plain words and numbers: the text becomes part of a command line.
fn defines(of: &HashMap<String, Value>) -> Result<String, String> {
    let mut v = Vec::new();
    for (k, x) in of {
        let x = match x {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => u8::from(*b).to_string(),
            _ => return Err(format!("The define {k} needs a number or a word.")),
        };
        if !word(k, "_") || k.starts_with(|c: char| c.is_ascii_digit()) || !x.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
            return Err(format!("The define {k} needs a C name and a plain number or word. Put other values into the source."));
        }
        v.push(if x.is_empty() { format!("-D{k}") } else { format!("-D{k}={x}") });
    }
    v.sort();
    Ok(v.join(" "))
}

#[derive(Deserialize)]
pub struct Build {
    sketch: String,
    board: String,
    /// the folder below `firmware/build`
    name: String,
    #[serde(default)]
    defines: HashMap<String, Value>,
}

/// `sketch_build({circuit, build, answer}) -> {ok, firmware, log}`: `firmware` is the file for the Firmware tab, from the folder of the circuit. `ok: false` with the compiler's text when it does not compile.
#[tauri::command]
pub async fn sketch_build<R: tauri::Runtime>(app: tauri::AppHandle<R>, circuit: String, build: Build, answer: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let cli = find_cli().ok_or("arduino-cli is not installed. It comes with the Arduino IDE, or from https://arduino.github.io/arduino-cli. Ask the user to install it.")?;
        make(&app.state::<SketchState>(), &cli, &circuit, &build, answer.as_deref())
    })
    .await
    .map_err(|e| format!("The build failed ({e})."))?
}

/// `sketch_stop()`: ends the build.
#[tauri::command]
pub fn sketch_stop(state: tauri::State<SketchState>) {
    if let Some(mut c) = locked(&state.build).take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn make(state: &SketchState, cli: &Path, circuit: &str, b: &Build, answer: Option<&str>) -> Result<Value, String> {
    let root = root(circuit)?;
    let mut list = Vec::new();
    files(&root, &root, 0, &mut list);
    let known = sketches(&list);
    if !known.contains(&b.sketch) {
        return Err(format!("There is no sketch `{}`. A sketch is firmware/<name>/<name>.ino. Sketches here: {}.", b.sketch, if known.is_empty() { "none".into() } else { known.join(", ") }));
    }
    let title = b.sketch.rsplit('/').next().unwrap_or_default();
    if !word(title, "_-") {
        return Err(format!("The sketch `{title}` needs a name of letters, digits, - and _ only."));
    }
    if !word(&b.name, "_-") || !word(&b.board, "_:.,=-") {
        return Err("`name` is one word, and `board` is a board name of arduino-cli such as arduino:avr:uno.".into());
    }
    let flags = defines(&b.defines)?;
    let sketch = root.join(&b.sketch);
    if std::fs::read_dir(&sketch).into_iter().flatten().flatten().any(|e| e.file_name().eq_ignore_ascii_case("build_opt.h")) {
        return Err("This sketch sets its own compiler options in build_opt.h, which can run programs on this computer. Jarvis does not build such a sketch: ask the user to build it.".into());
    }
    let _one = state.busy.try_lock().map_err(|_| "Another build is running.")?;
    // `build` or the folder in it as a link would write somewhere else
    let out = root.join("build").join(&b.name);
    if [root.join("build"), out.clone()].iter().any(|d| d.symlink_metadata().is_ok_and(|m| !m.is_dir())) {
        return Err(format!("{} is not a folder.", out.display()));
    }
    // kept between builds: the second one takes a fraction of the time
    let work = crate::commands::config_dir().join("firmware-build").join(format!("b{:016x}", digest(format!("{}\n{}\n{}", sketch.display(), b.name, b.board).as_bytes())));
    let made = work.join("out");
    let _ = std::fs::remove_dir_all(&made);
    std::fs::create_dir_all(&made).map_err(|e| format!("Cannot make the folder {}: {e}", made.display()))?;

    // A copy is built: cores put the path of the sketch into shell commands without quotes (ESP32: `bash -c`), where a folder such as
    // "grandma's lamp" breaks the build and a worse name runs a program. They also write files into the folder.
    let copy = work.join(title);
    mirror(&sketch, &copy, 0).map_err(|e| format!("Cannot copy the sketch: {e}"))?;
    let mut c = Command::new(cli);
    c.args(["compile", "--no-color", "--warnings", "default", "-b", &b.board]).arg("--build-path").arg(work.join("tmp")).arg("--output-dir").arg(&made);
    if !flags.is_empty() {
        c.arg("--build-property").arg(format!("compiler.cpp.extra_flags={flags}")).arg("--build-property").arg(format!("compiler.c.extra_flags={flags}"));
    }
    c.arg(&copy).current_dir(&work).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Ok(path) = std::env::join_paths(crate::chat::search_dirs()) {
        c.env("PATH", path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let t0 = Instant::now();
    let mut child = c.spawn().map_err(|e| format!("Cannot start {}: {e}", cli.display()))?;
    let read = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = r.read_to_end(&mut v);
            String::from_utf8_lossy(&v).into_owned()
        })
    };
    let (said, errors) = (read(Box::new(child.stdout.take().unwrap())), read(Box::new(child.stderr.take().unwrap())));
    *locked(&state.build) = Some(child);
    let done = loop {
        let mut b = locked(&state.build);
        let Some(c) = b.as_mut() else { return Err("The build was stopped.".into()) };
        match c.try_wait() {
            Ok(None) if t0.elapsed() > MAX_BUILD => {
                let _ = c.kill();
                let _ = c.wait();
                *b = None;
                return Err("The build took too long and was stopped. Try it again: it goes on with what is compiled already.".into());
            }
            Ok(None) => {}
            Ok(Some(status)) => {
                *b = None;
                break status;
            }
            Err(e) => {
                *b = None;
                return Err(format!("The build failed: {e}"));
            }
        }
        drop(b);
        std::thread::sleep(Duration::from_millis(50));
    };
    let (said, errors) = (said.join().unwrap_or_default(), errors.join().unwrap_or_default());
    let mut log = errors.trim().replace(&format!("{}{}", copy.display(), std::path::MAIN_SEPARATOR), "");
    if log.len() > MAX_LOG {
        let cut = (0..=MAX_LOG).rev().find(|i| log.is_char_boundary(*i)).unwrap_or(0);
        log.truncate(cut);
        log.push_str("\n(more of it is left out)");
    }
    if !done.success() {
        return Ok(json!({ "ok": false, "log": if log.is_empty() { said } else { log } }));
    }
    // the app itself: <sketch>.ino.bin for an ESP32, .hex for the others
    let name = format!("{title}.ino");
    let main = [format!("{name}.hex"), format!("{name}.bin")].into_iter().find(|f| made.join(f).is_file()).ok_or("The build left no .bin or .hex file.")?;
    for e in std::fs::read_dir(&made).map_err(|e| e.to_string())?.flatten().filter(|e| e.path().is_file()) {
        let bytes = std::fs::read(e.path()).map_err(|e| e.to_string())?;
        state.write(answer, &out.join(e.file_name()), &bytes)?;
    }
    let _ = std::fs::remove_dir_all(&made);
    let size: Vec<&str> = said.lines().filter(|l| l.contains("bytes")).collect();
    Ok(json!({ "ok": true, "firmware": format!("firmware/build/{}/{main}", b.name), "size": size, "log": log, "seconds": t0.elapsed().as_secs() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved circuit with a sketch beside it.
    fn project(name: &str) -> (PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("bs-sketch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("firmware/lamp")).unwrap();
        std::fs::write(dir.join("firmware/lamp/lamp.ino"), "int a = 1;\nint b = 1;\n").unwrap();
        std::fs::write(dir.join("firmware/build.sh"), "echo hi\n").unwrap();
        std::fs::write(dir.join("x.bsc"), "{}").unwrap();
        std::fs::write(dir.join("secret.h"), "no").unwrap();
        let dir = dir.canonicalize().unwrap();
        let c = dir.join("x.bsc").to_string_lossy().into_owned();
        (dir, c)
    }
    fn edit(old: &str, new: &str) -> Option<Vec<Edit>> {
        Some(vec![Edit { old: old.into(), new: new.into() }])
    }

    #[test]
    fn reads_writes_and_takes_back() {
        let (dir, c) = project("rw");
        let s = SketchState::default();
        let p = sketch_project(c.clone()).unwrap();
        assert_eq!(p["sketches"], json!(["lamp"]));
        assert_eq!(p["files"].as_array().unwrap().len(), 2);
        let w = |file: &str, text: Option<&str>, edits, answer| write(&s, &c, file, text.map(String::from), edits, answer);
        assert!(w("lamp/lamp.ino", None, edit("= 1", "= 2"), None).unwrap_err().contains("2 times"));
        assert!(w("lamp/lamp.ino", None, edit("zzz", ""), None).unwrap_err().contains("not in the file"));
        w("lamp/lamp.ino", None, edit("a = 1", "a = 2"), Some("one")).unwrap();
        w("lamp/lamp.ino", None, edit("a = 2", "a = 3"), Some("one")).unwrap();
        w("lamp/net.h", Some("// net"), None, Some("one")).unwrap();
        assert!(sketch_read(c.clone(), "lamp/lamp.ino".into()).unwrap().starts_with("int a = 3;"));
        // a later change is never lost
        std::fs::write(dir.join("firmware/lamp/net.h"), "// mine").unwrap();
        assert!(s.take_back("one").unwrap_err().contains("changed since"));
        assert!(sketch_read(c.clone(), "lamp/lamp.ino".into()).unwrap().starts_with("int a = 3;"));
        std::fs::write(dir.join("firmware/lamp/net.h"), "// net").unwrap();
        assert_eq!(s.take_back("one"), Ok(2));
        assert_eq!(sketch_read(c.clone(), "lamp/lamp.ino".into()).unwrap(), "int a = 1;\nint b = 1;\n");
        assert!(!dir.join("firmware/lamp/net.h").exists() && s.take_back("one").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stays_in_the_firmware_folder_and_with_source_files() {
        let (dir, c) = project("jail");
        let s = SketchState::default();
        let w = |file: &str| write(&s, &c, file, Some("x".into()), None, None);
        for f in ["../secret.h", "/etc/hosts", "", ".", "lamp/../../secret.h", ".git/x.h", "build/sim/x.h", "a/b/c/d/e.h"] {
            assert!(w(f).is_err() && sketch_read(c.clone(), f.into()).is_err(), "{f}");
        }
        for f in ["build.sh", "lamp/build_opt.h", "lamp/Build_Opt.H", "lamp/partitions.csv", "lamp/sketch.yaml", "lamp/x"] {
            assert!(w(f).unwrap_err().contains("cannot be written"), "{f}");
        }
        assert_eq!(sketch_read(c.clone(), "build.sh".into()).unwrap(), "echo hi\n");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("secret.h"), dir.join("firmware/lamp/link.h")).unwrap();
            std::os::unix::fs::symlink(dir.join("gone.h"), dir.join("firmware/lamp/dangling.h")).unwrap();
            std::os::unix::fs::symlink(&dir, dir.join("firmware/up")).unwrap();
            for f in ["lamp/link.h", "lamp/dangling.h", "up/secret.h", "up/new.h"] {
                assert!(w(f).is_err() && sketch_read(c.clone(), f.into()).is_err(), "{f}");
            }
        }
        assert!(sketch_project("".into()).unwrap_err().contains("save"));
        assert!(sketch_project(dir.join("secret.h").to_string_lossy().into()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn defines_are_plain() {
        let d = |k: &str, v: Value| defines(&HashMap::from([(k.to_string(), v)]));
        assert_eq!(d("SIM", json!(1)).unwrap(), "-DSIM=1");
        assert_eq!(d("SIM", json!("")).unwrap(), "-DSIM");
        for (k, v) in [("A B", json!(1)), ("-x", json!(1)), ("A", json!("1 -fplugin=x")), ("A", json!("{x}")), ("A", json!("\"s\"")), ("A", json!([1]))] {
            assert!(d(k, v).is_err(), "{k}");
        }
    }

    /// A stand-in for arduino-cli that shows how it was called.
    #[cfg(unix)]
    #[test]
    fn builds_and_says_what_does_not_compile() {
        use std::os::unix::fs::PermissionsExt;
        crate::tests::setup();
        let (dir, c) = project("build");
        let cli = dir.join("cli");
        std::fs::write(&cli, "#!/bin/sh\nfor a in \"$@\"; do [ \"$p\" = --output-dir ] && o=$a; p=$a; done\ngrep -q bad \"$p/lamp.ino\" && { echo 'lamp.ino:1: error: bad' >&2; exit 1; }\necho \"$@\" > \"$o/lamp.ino.bin\"\necho 'Sketch uses 10 bytes'\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let s = SketchState::default();
        let b = |sketch: &str, name: &str, board: &str| Build { sketch: sketch.into(), name: name.into(), board: board.into(), defines: HashMap::from([("SIM".into(), json!(1))]) };
        let r = make(&s, &cli, &c, &b("lamp", "sim", "arduino:avr:uno"), Some("one")).unwrap();
        assert_eq!((&r["ok"], &r["size"]), (&json!(true), &json!(["Sketch uses 10 bytes"])));
        let bin = dir.join("firmware/build/sim/lamp.ino.bin");
        assert_eq!(r["firmware"], "firmware/build/sim/lamp.ino.bin");
        assert!(std::fs::read_to_string(&bin).unwrap().contains("compiler.cpp.extra_flags=-DSIM=1"));
        assert_eq!(s.take_back("one"), Ok(1));
        assert!(!bin.exists());
        for (sketch, name, board) in [("nope", "sim", "a:b:c"), ("lamp", "../x", "a:b:c"), ("lamp", "sim", "--x"), ("lamp", "sim", "a b")] {
            assert!(make(&s, &cli, &c, &b(sketch, name, board), None).is_err(), "{sketch} {name} {board}");
        }
        assert!(!std::fs::read_dir(dir.join("firmware/lamp")).unwrap().flatten().any(|e| e.file_name() == "build"));
        std::fs::create_dir_all(dir.join("firmware/a$(b)")).unwrap();
        std::fs::write(dir.join("firmware/a$(b)/a$(b).ino"), "").unwrap();
        assert!(make(&s, &cli, &c, &b("a$(b)", "sim", "a:b:c"), None).unwrap_err().contains("letters"));
        std::fs::write(dir.join("firmware/lamp/lamp.ino"), "bad").unwrap();
        let r = make(&s, &cli, &c, &b("lamp", "sim", "a:b:c"), None).unwrap();
        assert_eq!((&r["ok"], &r["log"]), (&json!(false), &json!("lamp.ino:1: error: bad")));
        std::fs::write(dir.join("firmware/lamp/BUILD_OPT.h"), "-fplugin=x").unwrap();
        assert!(make(&s, &cli, &c, &b("lamp", "sim", "a:b:c"), None).unwrap_err().contains("build_opt.h"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
