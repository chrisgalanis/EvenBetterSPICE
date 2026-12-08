# Desktop shell source (`src-tauri/src/`)

`main.rs` calls `betterspice_lib::run()`. `lib.rs` builds the Tauri app, sets up the plugins, state and the agent API, and lists every command in `generate_handler!`. The commands live in the other files by topic. Large simulation results go to the page as one binary buffer (`packed.rs`) instead of JSON. Agents reach the window through `agent_api.rs`, which wraps `bs_cli::hub::Hub`. Test with `cargo test -p betterspice` (`tests.rs` calls every command on Tauri's mock runtime).

## Files

| File | What it does |
|---|---|
| `accurate.rs` | Simulate with vendor models: runs the accurate ngspice deck and returns the result in the native engine's shape. |
| `agent_api.rs` | The agent control API on 127.0.0.1:47800: forwards requests to the window as events and takes the answers back (`agent_reply`, `agent_emit`, `agent_info`). |
| `browser.rs` | Browser mode (`--browser`): a loopback HTTP server that hands the page's calls to a hidden host webview. |
| `bugreport.rs` | `send_report`: posts the Report a problem dialog's text through `bs_update::bugreport`. |
| `improve.rs` | Improvements of the program itself for Jarvis: a sandboxed Claude Code in a git worktree of the source, then commit, merge, build, restart and the way back. |
| `project.rs` | New projects for Jarvis: a folder with a saved circuit in the user's projects folder. |
| `sketch.rs` | The firmware source beside the circuit: read, change, build with arduino-cli and undo. |
| `speech.rs` | Jarvis's voice: downloads sherpa-onnx and a voice once, checked against pinned SHA-256, and turns text into sound on this computer. |
| `chat.rs` | The Chat tab and the Jarvis layout: ask Claude through the user's own Claude Code (`claude -p`) and pass the answer on as it is written. The Chat tab gives it no tools, Jarvis the circuit tools of `bspice mcp` on the allowlist `DESIGN_TOOLS`. |
| `commands.rs` | Core commands: open, save and read files, `simulate` with progress and cancel, `set_threads`, `validate`, examples, manual, user parts folder, `verify_circuit`. |
| `desktop.rs` | Recent files, files opened from Explorer or the command line, window state, unsaved-changes prompt, autosave recovery, log folder, About info. |
| `firmware.rs` | The Firmware tab: runs compiled firmware on an emulated chip (`crates/bs-firmware`) in real time and trades pins, serial text and sound with the page. |
| `hotkeys.rs` | Finds keys that another program holds as a global hotkey (Windows), so the UI can warn. |
| `import.rs` | The `import_file` and `pick_import_file` commands over `bs-import`. |
| `lib.rs` | App setup and the command list. |
| `live_native.rs` | Runs the live view of a heavy circuit on a thread in this process with `bs_live::Session`. |
| `main.rs` | The program entry point. |
| `models.rs` | Vendor model commands: `simulate_accurate`, `needs_accurate`, `export_accurate_deck`, `model_text` and `model_measure`. |
| `packed.rs` | Compact binary results for long transients: `simulate_packed`, `simulate_chunk`, `memory_available`, `simulate_live`, CSV export. |
| `report.rs` | The `report` command (File > Generate report) with progress and cancel, and `verification_status`. |
| `testdialog.rs` | Test hook that answers native file dialogs from an environment variable. Compiled only with the `test-dialogs` feature. |
| `tests.rs` | Calls every command with normal, edge and malformed input on the mock runtime, with the settings folder redirected to a temporary one. |
| `testscale.rs` | Display scaling hook for test builds, on the WebView2 controller. |
| `update.rs` | The update commands over `bs-update`: status, check, install, cancel, restart, and installing a patch file by hand. |
| `watcher.rs` | Watches the open circuit file and emits `file://changed` for outside writes, ignoring the app's own. |
