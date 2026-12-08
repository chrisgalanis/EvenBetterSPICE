# Jarvis layout (`ui/src/shell/jarvis/`)

The layout the desktop app and browser mode start with (`jarvis` in `../../state/ui.ts`, View > Layout). The conversation is on the left, the schematic in the middle with the command bar under it, and every panel is a window that opens when the user or Claude asks for it. Automated runs and the web app use the Classic layout. The panels themselves are the same components in both. The conversation and the calls to Claude are in `../../panels/chat`, the tools Claude may use in `src-tauri/src/chat.rs`. The colours are the block `data-theme="jarvis"` in `../../styles/tokens.css` and `setHudColours` in `../../editor/looks.ts`. Tests: `ui/tests/jarvis.test.mjs`.

Code that asks for a pane, a dock tab or a view mode does not need to know the layout: `installWindows()` turns those into windows. The Analysis window is open exactly while the view mode is "split".

## Files

| File | What it does |
|---|---|
| `Jarvis.tsx` | The layout: header with status, conversation, stage, command bar, and the menus and toolbar behind "Tools". |
| `FloatWindows.tsx` | The windows: dragging, resizing, and which panel is in which. |
| `windows.ts` | Which windows are open, where, and which is in front. `freePlace()` finds room for a new one. |
| `say.ts` | `said()`: short commands that are done at once without Claude. |
| `voice.ts` | Voice input through the speech recognition of the web view. |
| `speak.ts` | Jarvis's voice: reads answers aloud sentence by sentence unless muted, and downloads the voice. The sound comes from `src-tauri/src/speech.rs`. |
| `spoken.ts` | `spoken()`: a text as pieces to say with the pause after each, units as words and names as people say them. For Claude's answers the text is what Claude wrote for the ear in `<say>` (`splitSay()` in `../../panels/chat/context.ts`). |
| `bar.ts` | `focusBar()`: puts the cursor in the command bar. |
| `improve.ts` | What the workshop is doing (`src-tauri/src/improve.rs`), and what Jarvis says when an improvement of the app is ready, failed or installed. |
| `Workshop.tsx` | The workshop window: steps, changes, and the buttons Stop, Install and restart, Discard and Undo. Installing is only here, no tool can do it. |
| `jarvis.css` | Its styles. |
