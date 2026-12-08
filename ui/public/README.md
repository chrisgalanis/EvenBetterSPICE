# Static files of the UI (`ui/public/`)

Files that Vite copies unchanged into every build and serves at the root of the page. The app fetches them at run time, so none of them is
bundled into the JavaScript.

| Path | What it holds |
|---|---|
| `catalog/` | The model catalog the library panel reads, written by `tools/model-index` and `bspice models`: `categories.json` (sources and categories), `models-<kind>[-n].json` (one record per model, metadata only, no model text), `model-status/` (the validation result per model), `model-params/` (live-view parameters of `.model` cards), `model-equiv/` (live-view equivalents of vendor subcircuits), `model-figures/` (key figures), `duplicates/`, `fragments.json` and `fragment-params/`, `aliases.json`, `taxonomy.json`, `pinouts.json`, `datasheet-check.json`, `retired.json` and `picker/`. The files are described in [docs/MODELS.md](../../docs/MODELS.md). |
| `examples/` | The copy of `examples/` that the Examples browser loads, written by `tools/validate-examples/build-examples.mjs`. Edit the circuits in `examples/`. |
| `guide/` | The in-app guide (`guide.json`) and its pictures (`guide/img/`), built by `tools/manual` from the manual's sources. |
| `fonts/` | The bundled fonts (Barlow, JetBrains Mono) as `woff2`, with their licence files. |
| `brand/`, `favicon.svg` | The banner and the browser icon. |
| `boot.js` | Gives the startup splash the colours of the Jarvis layout before the app has loaded. `ui/index.html` runs it. |
| `browser-host.html` | The hidden window of browser mode (`src-tauri/src/browser.rs`): it carries the app's commands for the page open in a browser and draws nothing. |

The WebAssembly engine is not here: it is built into `ui/src/engine/wasm/pkg` (see [scripts/README.md](../../scripts/README.md)).
