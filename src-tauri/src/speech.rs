//! Jarvis's voice (desktop app): text to sound on this computer. The engine is sherpa-onnx (Apache-2.0) and the voice "George"
//! of Kokoro-82M (Apache-2.0). Neither comes with the app: the user downloads them once, from the sherpa-onnx project's GitHub
//! releases, checked against the sizes and SHA-256 written here. No text leaves the computer.
//!
//! - `speech_status() -> {state: "ready" | "missing" | "unsupported", mb}`
//! - `speech_install()`: download (`speech://progress` `{done, total}`), check, unpack. `speech_cancel()` ends it
//! - `speech_say({text}) -> base64 WAV`: one sentence or two
//!
//! - `speech_input_ok() -> bool`: the page may ask for speech recognition without macOS ending the app
//!
//! A voice of the user's own in `voice/own` of the settings folder is used instead of George: a Piper voice as sherpa-onnx packs
//! them (`vits-piper-*`: one `.onnx`, `tokens.txt`, `espeak-ng-data`, and the voice's `.onnx.json` for its pace).
//!
//! Engine 1.13.8 on purpose: from 2.0 on it no longer turns text into sounds (phonemes) itself.
use base64::Engine as _;
use bs_update::net::{self, Access, Package};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::Emitter;

const RELEASES: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";
/// Folder in the archive, size, SHA-256.
type Pin = (&'static str, u64, &'static str);
const VOICE: Pin = ("kokoro-en-v0_19", 319_625_534, "912804855a04745fa77a30be545b3f9a5d15c4d66db00b88cbcd4921df605ac7");
/// George among the voices of the file.
const SPEAKER: &str = "9";
/// Less is faster: at 0.8 George takes about 12 % less time than at his own pace, which is slow for short answers.
const PACE: &str = "0.8";
const EXE: &str = if cfg!(windows) { "sherpa-onnx-offline-tts.exe" } else { "sherpa-onnx-offline-tts" };

fn engine() -> Option<Pin> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("sherpa-onnx-v1.13.8-osx-arm64-shared", 20_314_448, "b10e5c7e2c30ea03de9c442655d14860d9edc475c6251d58a8f5f06e913a1d56"),
        ("macos", "x86_64") => ("sherpa-onnx-v1.13.8-osx-x64-shared", 22_846_038, "54aad64acee9d2d596535a6080d6f22602a720af5460e1d50461b1e1b06bee40"),
        ("linux", "x86_64") => ("sherpa-onnx-v1.13.8-linux-x64-shared", 28_156_791, "c0bdb7907d3a74bba1d55d22bf4d9fa75586cf1530614ebe88a27b9118e015c4"),
        ("linux", "aarch64") => ("sherpa-onnx-v1.13.8-linux-aarch64-shared-cpu", 28_091_778, "4e3734f82bc1379fd91f219f5869c7e9d03b7a4f7561907d8abca4849c51a789"),
        ("windows", "x86_64") => ("sherpa-onnx-v1.13.8-win-x64-shared-MT-Release", 24_805_859, "6dffdc715a4465b989446a6105265d2cb345e7101591a17d35534b6758f6e8df"),
        _ => return None,
    })
}

fn package(pin: Pin, tag: &str) -> Package {
    let asset = format!("{}.tar.bz2", pin.0);
    Package { url: format!("{RELEASES}/{tag}/{asset}"), asset, platform: String::new(), kind: String::new(), size: pin.1, sha256: pin.2.into(), digest: String::new() }
}

fn folder() -> PathBuf {
    crate::commands::config_dir().join("voice")
}

fn program(root: &Path) -> Option<PathBuf> {
    Some(root.join(engine()?.0).join("bin").join(EXE))
}

/// The user's own voice as the engine's options, when its files are there.
fn own(root: &Path) -> Option<Vec<String>> {
    let dir = root.join("own");
    let model = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "onnx"))?;
    let (tokens, data) = (dir.join("tokens.txt"), dir.join("espeak-ng-data"));
    if !tokens.is_file() || !data.is_dir() {
        return None;
    }
    let about = std::fs::read(model.with_extension("onnx.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
    let pace = about["inference"]["length_scale"].as_f64().filter(|p| (0.5..=2.0).contains(p)).unwrap_or(1.0);
    Some(vec![option("vits-model", model), option("vits-tokens", tokens), option("vits-data-dir", data), format!("--vits-length-scale={pace}")])
}

fn george(root: &Path) -> Option<Vec<String>> {
    let dir = root.join(VOICE.0);
    let file = |k, f| option(k, dir.join(f));
    dir.join("model.onnx").is_file().then(|| vec![file("kokoro-model", "model.onnx"), file("kokoro-voices", "voices.bin"), file("kokoro-tokens", "tokens.txt"), file("kokoro-data-dir", "espeak-ng-data"), format!("--sid={SPEAKER}"), format!("--kokoro-length-scale={PACE}")])
}

fn option(key: &str, path: PathBuf) -> String {
    format!("--{key}={}", path.display())
}

/// The program and the options of the voice, when both are installed.
fn ready(root: &Path) -> Option<(PathBuf, Vec<String>)> {
    Some((program(root).filter(|p| p.is_file())?, own(root).or_else(|| george(root))?))
}

/// What is to be downloaded: the engine, and George unless the user has a voice of their own.
fn wanted(root: &Path) -> Option<Vec<(Pin, &'static str)>> {
    let mut v = vec![(engine()?, "v1.13.8")];
    if own(root).is_none() {
        v.push((VOICE, "tts-models"));
    }
    Some(v)
}

#[tauri::command]
pub fn speech_status() -> Value {
    let root = folder();
    let parts = wanted(&root);
    let state = if parts.is_none() { "unsupported" } else if ready(&root).is_some() { "ready" } else { "missing" };
    json!({ "state": state, "mb": parts.map(|l| l.iter().map(|(p, _)| p.1).sum::<u64>() / 1_000_000) })
}

/// macOS looks for the permission texts (Info.plist) of the program it holds responsible for this one. Started from a terminal or an
/// agent that is the starter, and when that has no text for speech recognition, the first question ends this app, unsaved work and all.
#[tauri::command]
pub fn speech_input_ok() -> bool {
    crate::browser::active() || responsible_for_itself()
}

#[cfg(target_os = "macos")]
fn responsible_for_itself() -> bool {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    // looked up by name: the function is in no header, and a system without it counts as fine
    // SAFETY: RTLD_DEFAULT (-2) and a NUL-terminated name; the function takes a pid and returns one
    unsafe {
        let f = dlsym(-2isize as *mut c_void, c"responsibility_get_pid_responsible_for_pid".as_ptr());
        if f.is_null() {
            return true;
        }
        let f: extern "C" fn(c_int) -> c_int = std::mem::transmute(f);
        let me = std::process::id() as c_int;
        f(me) == me
    }
}

#[cfg(not(target_os = "macos"))]
fn responsible_for_itself() -> bool {
    true
}

static CANCEL: AtomicBool = AtomicBool::new(false);
static INSTALLING: Mutex<()> = Mutex::new(());

#[tauri::command]
pub fn speech_cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn speech_install<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _one = INSTALLING.try_lock().map_err(|_| "The voice is already being downloaded.")?;
        CANCEL.store(false, Ordering::Relaxed);
        install(&folder(), |done, total| drop(app.emit("speech://progress", json!({ "done": done, "total": total }))))
    })
    .await
    .map_err(|e| format!("The voice could not be installed ({e})."))?
}

fn install(root: &Path, on: impl Fn(u64, u64)) -> Result<(), String> {
    let parts = wanted(root).ok_or("There is no voice for this kind of computer.")?;
    let total = parts.iter().map(|(p, _)| p.1).sum();
    let mut before = 0;
    for (pin, tag) in parts {
        if !root.join(pin.0).is_dir() {
            // a folder of its own: `download` keeps one file per folder
            let dir = root.join(format!("{}-download", pin.0));
            let mut told = u64::MAX;
            let progress = |d: u64, _| {
                if d / 1_000_000 != told {
                    told = d / 1_000_000;
                    on(before + d, total);
                }
            };
            // no token: it is another project's public release
            let file = net::download(&Access::default(), &package(pin, tag), &dir, progress, || CANCEL.load(Ordering::Relaxed))?;
            unpack(&file, pin.0, root)?;
            let _ = std::fs::remove_dir_all(&dir);
        }
        before += pin.1;
        on(before, total);
    }
    if ready(root).is_some() { Ok(()) } else { Err(format!("The voice in {} is not complete. Delete that folder and download it again.", root.display())) }
}

/// The checked archive's folder `name`, put in place whole: a half unpacked one never counts as installed.
fn unpack(file: &Path, name: &str, root: &Path) -> Result<(), String> {
    let tmp = file.with_file_name("unpacked");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    // every system we run on has a tar that reads bzip2
    let out = quiet(&mut Command::new("tar")).arg("-xjf").arg(file).arg("-C").arg(&tmp).output().map_err(|e| format!("Cannot start tar: {e}"))?;
    if !out.status.success() {
        return Err(format!("The voice could not be unpacked: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    std::fs::rename(tmp.join(name), root.join(name)).map_err(|e| format!("{}: {e}", root.join(name).display()))
}

fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c.stdin(Stdio::null())
}

/// Text for the command line: one line, not too long, and never something the engine takes for an option.
fn clean(text: &str) -> String {
    let t: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(800).collect();
    t.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end().to_string()
}

#[tauri::command]
pub async fn speech_say(text: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || say(&folder(), &text)).await.map_err(|e| format!("The voice failed ({e})."))?
}

fn say(root: &Path, text: &str) -> Result<String, String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let text = clean(text);
    if text.is_empty() {
        return Ok(String::new());
    }
    let (exe, voice) = ready(root).ok_or("The voice is not installed.")?;
    let wav = root.join(format!("say-{}-{}.wav", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 6));
    let out = quiet(&mut Command::new(&exe))
        .args(voice)
        .args([option("output-filename", wav.clone()), format!("--num-threads={threads}")])
        .arg(&text)
        .output()
        .map_err(|e| format!("Cannot start the voice: {e}"))?;
    let sound = std::fs::read(&wav);
    let _ = std::fs::remove_file(&wav);
    match sound {
        Ok(b) if out.status.success() => Ok(base64::engine::general_purpose::STANDARD.encode(b)),
        _ => Err(format!("The voice failed: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("no sound").trim())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_never_an_option() {
        assert_eq!(clean("--output-filename=/tmp/x hello\nthere"), "output-filename=/tmp/x hello there");
        assert_eq!(clean(" - "), "");
        assert!(clean(&"a".repeat(5000)).len() <= 800);
    }

    #[test]
    fn missing_until_both_parts_are_there_and_an_own_voice_comes_first() {
        let dir = std::env::temp_dir().join(format!("bs-voice-{}", std::process::id()));
        let file = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        if let Some(exe) = program(&dir) {
            assert!(say(&dir, "hello").unwrap_err().contains("not installed"));
            file(exe, "");
            assert!(ready(&dir).is_none());
            file(dir.join(VOICE.0).join("model.onnx"), "");
            assert!(ready(&dir).unwrap().1.iter().any(|a| a == "--sid=9"));
            assert_eq!(wanted(&dir).unwrap().len(), 2);
            file(dir.join("own/butler.onnx"), "");
            file(dir.join("own/butler.onnx.json"), r#"{"inference":{"length_scale":1.15}}"#);
            assert!(own(&dir).is_none(), "not whole yet");
            file(dir.join("own/tokens.txt"), "");
            std::fs::create_dir_all(dir.join("own/espeak-ng-data")).unwrap();
            assert!(ready(&dir).unwrap().1.iter().any(|a| a == "--vits-length-scale=1.15"));
            assert_eq!(wanted(&dir).unwrap().len(), 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Run by hand from a terminal (no) and through launchd (yes): BS_OWN_PROGRAM says which.
    #[test]
    fn knows_who_started_it() {
        let own = responsible_for_itself();
        println!("responsible for itself: {own}");
        if let Ok(want) = std::env::var("BS_OWN_PROGRAM") {
            assert_eq!(own, want == "yes");
        }
    }

    /// The real engine and voice, from a folder that holds their downloads: BS_VOICE_TEST=<folder>.
    #[test]
    #[ignore]
    fn the_real_voice_speaks() {
        let dir = PathBuf::from(std::env::var("BS_VOICE_TEST").unwrap());
        install(&dir, |_, _| {}).unwrap();
        let wav = base64::engine::general_purpose::STANDARD.decode(say(&dir, "Oscilloscope open.").unwrap()).unwrap();
        assert!(wav.starts_with(b"RIFF") && wav.len() > 24_000, "{}", wav.len());
    }
}
