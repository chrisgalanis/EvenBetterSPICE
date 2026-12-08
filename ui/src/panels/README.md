# Panels and dialogs (`ui/src/panels/`)

The docked tools and dialogs of the app, one subfolder each. `shell/App.tsx` mounts them: `library/`, `inspector/`, `measurements/`, `scope/` (the bottom dock), `examples/` and `analysis/` are imported directly and the rest are loaded lazily when first shown. Panels read and change the circuit through `state/circuit.ts` and `state/sim.ts` and import the editor, state and engine through `shell/adapters.ts` and direct imports. `dock-state.ts` is the one file at this level.

## Files

| File | What it does |
|---|---|
| `dock-state.ts` | `dockExtra`: which extra tab of the bottom dock is shown instead of the scope. |

## Folders

| Folder | What it holds |
|---|---|
| `activity/` | The Activity panel. |
| `analysis/` | The Analysis view: Simulate, plots, analyses, setup, tolerance, noise. |
| `chat/` | The Chat panel: ask Claude about the selected parts (desktop app). |
| `console/` | The Console panel. |
| `diagnostics/` | The Diagnostics panel. |
| `examples/` | The Examples menu and dialog. |
| `firmware/` | The Firmware panel: run compiled firmware on the microcontroller, with this computer's microphone and speaker (desktop app). |
| `export/` | File > Export image. |
| `import/` | File > Import and the import report. |
| `inspector/` | The Inspector: part, wire and probe fields, curve and code editors. |
| `library/` | The parts library: catalog, search, symbols, datasheet checks, My parts. |
| `measure/` | Named measurements of the Analysis view. |
| `measurements/` | Live V, I, P table of the parts. |
| `model/` | The Assign model dialog and model comparison. |
| `modules/` | Module (sheet box) dialog and pin window. |
| `report/` | File > Generate report. |
| `scope/` | The bottom dock: live scope, FFT, probe suggestions, pop-out windows. |
| `share/` | File > Share link. |
| `wizard/` | The Part Wizard. |
