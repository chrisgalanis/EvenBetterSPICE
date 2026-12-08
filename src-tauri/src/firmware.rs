//! The Firmware tab (desktop app): compiled firmware on an emulated chip (`bs-firmware`), in real time on its own thread.
//!
//! The page owns the circuit, so it carries everything between the two: every few milliseconds `firmware_sync` takes the pin
//! voltages and the microphone's sound and answers with the pin modes, the serial text and the sound for the speaker.
//! One chip runs at a time. Without a sync for a while (a hidden window, a reloaded page) the chip stands still.
use base64::Engine;
use bs_firmware::{Chip, Picture, Wiring};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri_plugin_dialog::DialogExt;

/// No sync for this long: the page is gone or not drawing.
const STALE: Duration = Duration::from_millis(1500);
/// The chip never falls further behind than this: the rest of the time is dropped, as the live view does.
const MAX_LAG: Duration = Duration::from_millis(100);
/// Chip time per turn of the loop. The page waits at most this long for its answer.
const PIECE: Duration = Duration::from_millis(4);

/// What the page sends and where the answer goes.
type Msg = (Input, Sender<Result<Value, String>>);

/// The chip lives on its own thread. Dropping `send` ends it.
struct Job {
    run: u64,
    send: Sender<Msg>,
}

#[derive(Default)]
pub struct FirmwareState {
    job: Mutex<Option<Job>>,
    runs: AtomicU64,
}

impl FirmwareState {
    fn job(&self) -> MutexGuard<'_, Option<Job>> {
        self.job.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The bootloader and partition table a build leaves near its app: Arduino (`x.ino.bootloader.bin`), PlatformIO
/// (`bootloader.bin` in the same folder) and ESP-IDF (`bootloader/`, `partition_table/` in the build folder).
fn companions(app: &Path) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let dir = app.parent().unwrap_or(Path::new("."));
    let stem = app.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let read = |names: [PathBuf; 3]| names.iter().find_map(|n| std::fs::read(n).ok());
    (
        read([dir.join(format!("{stem}.bootloader.bin")), dir.join("bootloader.bin"), dir.join("bootloader/bootloader.bin")]),
        read([dir.join(format!("{stem}.partitions.bin")), dir.join("partitions.bin"), dir.join("partition_table/partition-table.bin")]),
    )
}

/// `pick_firmware() -> path | null`: the Open dialog for a compiled firmware file.
#[tauri::command]
pub async fn pick_firmware<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<Option<String>, String> {
    if let Some(t) = crate::testdialog::take("firmware", "Choose firmware", None) {
        return Ok(t.map(|p| p.to_string_lossy().into_owned()));
    }
    let Some(f) = app.dialog().file().set_title("Choose firmware").add_filter("ESP32 firmware", &["bin"]).blocking_pick_file() else { return Ok(None) };
    let p = f.into_path().map_err(|e| format!("The chosen file is not a local path ({e})."))?;
    Ok(Some(p.to_string_lossy().into_owned()))
}

/// `firmware_start({path, wiring}) -> run`: flash the file and power the chip. Ends the one that was running.
#[tauri::command]
pub async fn firmware_start<R: tauri::Runtime>(app: tauri::AppHandle<R>, path: String, wiring: Wiring) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        start(&app.state::<FirmwareState>(), Path::new(&path), wiring)
    })
    .await
    .map_err(|e| format!("The firmware could not start ({e})."))?
}

fn start(state: &FirmwareState, path: &Path, wiring: Wiring) -> Result<u64, String> {
    // a path from script: only the kind of file the dialog offers, not any file on the disk
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bin")) {
        return Err("Choose the .bin file your build made.".into());
    }
    let file = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let (boot, table) = companions(path);
    let (send, inbox) = channel::<Msg>();
    let (ready, started) = channel();
    std::thread::Builder::new()
        .name("bs-firmware".into())
        .spawn(move || match Chip::new(&file, boot, table) {
            Ok(mut chip) => {
                chip.set_wiring(wiring);
                let _ = ready.send(Ok(()));
                pace(chip, &inbox);
            }
            Err(e) => drop(ready.send(Err(e))),
        })
        .map_err(|e| format!("Cannot start the emulator: {e}"))?;
    started.recv().map_err(|_| "The emulator stopped while it was starting.".to_string())??;
    let run = state.runs.fetch_add(1, Ordering::Relaxed) + 1;
    *state.job() = Some(Job { run, send });
    Ok(run)
}

/// Runs the chip at real time until the page's end of the channel is gone.
fn pace(mut chip: Chip, inbox: &Receiver<Msg>) {
    let (mut due, mut synced, mut slow) = (Instant::now(), Instant::now(), false);
    loop {
        let still = synced.elapsed() > STALE;
        let wait = if still { Duration::from_secs(1) } else { due.saturating_duration_since(Instant::now()) };
        match inbox.recv_timeout(wait) {
            Ok((input, reply)) => {
                if still {
                    due = Instant::now();
                }
                synced = Instant::now();
                let _ = reply.send(exchange(&mut chip, input, slow));
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) if still => {}
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                slow = now.saturating_duration_since(due) > MAX_LAG;
                if slow {
                    due = now;
                }
                chip.run(PIECE.as_secs_f64());
                due += PIECE;
            }
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Input {
    /// the newest report whose pin modes the circuit had when the voltages were measured
    seen: u64,
    /// supply voltage of the chip
    vdd: Option<f64>,
    /// (GPIO, volts)
    volts: Vec<(u8, f64)>,
    mic_rate: u32,
    mic: Vec<i16>,
    wiring: Option<Wiring>,
    text: String,
    text_uart0: bool,
    reset: bool,
    /// send the displays' new pictures
    screens: bool,
    /// (display, the finger's place on its picture or null when it is lifted)
    touch: Vec<(String, Option<(u16, u16)>)>,
}

/// `firmware_sync({run, input}) -> report`: hand over what the circuit and the microphone did, get what the chip did.
#[tauri::command(async)]
pub fn firmware_sync(state: tauri::State<FirmwareState>, run: u64, input: Input) -> Result<Value, String> {
    sync(&state, run, input)
}

fn sync(state: &FirmwareState, run: u64, input: Input) -> Result<Value, String> {
    let gone = || "The firmware is not running any more.".to_string();
    let send = state.job().as_ref().filter(|j| j.run == run).map(|j| j.send.clone()).ok_or_else(gone)?;
    let (reply, answer) = channel();
    send.send((input, reply)).map_err(|_| gone())?;
    drop(send);
    answer.recv().map_err(|_| "The emulator stopped: this firmware does something it cannot run.".to_string())?
}

/// Pixels go as base64: a list of 76,800 numbers takes the page several times longer to read.
fn picture(p: &Picture) -> Value {
    let Picture::Pixels { w, h, turn, rgb565 } = p else { return json!(p) };
    let bytes: Vec<u8> = rgb565.iter().flat_map(|c| c.to_le_bytes()).collect();
    json!({ "pixels": { "w": w, "h": h, "turn": turn, "rgb565": base64::engine::general_purpose::STANDARD.encode(bytes) } })
}

fn exchange(chip: &mut Chip, input: Input, slow: bool) -> Result<Value, String> {
    if let Some(w) = input.wiring {
        chip.set_wiring(w);
    }
    if input.reset {
        chip.restart()?;
    }
    if let Some(v) = input.vdd {
        chip.set_supply(v)?;
    }
    for (pin, v) in input.volts {
        chip.set_input(pin, v, input.seen);
    }
    if !input.mic.is_empty() {
        chip.hear(input.mic_rate, &input.mic)?;
    }
    if !input.text.is_empty() {
        chip.type_text(input.text_uart0, &input.text);
    }
    for (id, at) in input.touch {
        chip.touch(&id, at);
    }
    let screens: Vec<Value> = if input.screens { chip.pictures().iter().map(|(id, p)| json!([id, picture(p)])).collect() } else { Vec::new() };
    let r = chip.take();
    Ok(json!({
        "i2c": r.i2c, "lostSpi": r.lost_spi, "screens": screens,
        "time": r.time, "seq": r.seq, "pins": r.pins, "usb": r.usb, "uart0": r.uart0, "i2s": r.i2s, "rate": r.sound.rate,
        "sound": r.sound.samples, "resets": r.resets, "fault": r.fault, "powered": chip.powered(), "slow": slow,
    }))
}

/// `firmware_stop({run})`: power off.
#[tauri::command]
pub fn firmware_stop(state: tauri::State<FirmwareState>, run: u64) {
    let mut job = state.job();
    if job.as_ref().is_some_and(|j| j.run == run) {
        *job = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_a_file_in_real_time_and_stops() {
        let state = FirmwareState::default();
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/bs-firmware/firmware/push-to-talk/push-to-talk.bin");
        let wiring = Wiring { pins: vec![2, 3], ..Default::default() };
        let run = start(&state, &bin, wiring).unwrap();
        let (t0, mut said, mut last) = (Instant::now(), String::new(), Value::Null);
        while !said.contains("ready") && t0.elapsed() < Duration::from_secs(20) {
            last = sync(&state, run, Input::default()).unwrap();
            said += last["usb"].as_str().unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(said.contains("ready: hold the button"), "{said}");
        assert!(last["time"].as_f64().unwrap() <= t0.elapsed().as_secs_f64() + 0.05, "not faster than real time");
        assert_eq!(last["pins"]["2"], json!({ "mode": "in", "pull": 1 }));
        assert_eq!(last["pins"]["3"], json!({ "mode": "out", "high": false }));
        // a second start ends the first
        let next = start(&state, &bin, Wiring::default()).unwrap();
        assert!(sync(&state, run, Input::default()).is_err());
        assert!(sync(&state, next, Input::default()).is_ok());
        *state.job() = None;
        assert!(sync(&state, next, Input::default()).is_err());
    }

    #[test]
    fn sends_the_picture_and_takes_the_finger() {
        let state = FirmwareState::default();
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/bs-firmware/firmware/touch-paint/touch-paint.bin");
        let wiring = json!({ "pins": [44], "mic": null, "amp": null, "screens": [{
            "id": "DS1", "kind": "tft", "spi": { "clk": 7, "mosi": 9, "dc": 3, "cs": 4, "reset": 2 },
            "touch": { "clk": 7, "mosi": 9, "miso": 8, "cs": 1, "irq": 44 } }] });
        let run = start(&state, &bin, serde_json::from_value(wiring).unwrap()).unwrap();
        let mut go = |input: Value, until: &str| {
            let (t0, mut said, mut seen) = (Instant::now(), String::new(), Value::Null);
            let mut input: Input = serde_json::from_value(input).unwrap();
            while !said.contains(until) && t0.elapsed() < Duration::from_secs(20) {
                let r = sync(&state, run, std::mem::take(&mut input)).unwrap();
                input.screens = true;
                said += r["usb"].as_str().unwrap();
                if let Some(s) = r["screens"].as_array().and_then(|s| s.last()) {
                    seen = s.clone();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(said.contains(until), "{said}");
            seen
        };
        let seen = go(json!({}), "ready: touch");
        assert_eq!((&seen[0], &seen[1]["pixels"]["w"], &seen[1]["pixels"]["h"]), (&json!("DS1"), &json!(320), &json!(240)));
        assert_eq!(seen[1]["pixels"]["rgb565"].as_str().unwrap().len(), 204_800);
        // one less than sent: the touch chip's 12 bit readings round down in the sketch
        go(json!({ "touch": [["DS1", [200, 150]]] }), "touch 199 149");
    }

    #[test]
    fn only_firmware_files() {
        let state = FirmwareState::default();
        assert!(start(&state, Path::new("/etc/hosts"), Wiring::default()).unwrap_err().contains(".bin"));
        assert!(start(&state, Path::new("/nowhere/x.bin"), Wiring::default()).unwrap_err().contains("Cannot read"));
    }
}
