# Chat panel (`ui/src/panels/chat/`)

The Chat tab of the bottom dock (`../scope/Dock.tsx`), in the desktop app only. The user selects parts and asks about them, and Claude answers. Each question sends the circuit as it is at that moment, the conversation so far and the question to `src-tauri/src/chat.rs`, which runs the user's own Claude Code without any tools. The answer can't change the circuit.

## Files

| File | What it does |
|---|---|
| `Chat.tsx` | The `Chat` component: messages, what the question is about, ready-made questions, the text box, Stop. |
| `chat.css` | Its styles. |
| `context.ts` | `circuitText()` and `promptText()`: the selected parts with pins, nets and readings, the rest of the netlist, the conversation. |
| `format.ts` | `blocks()`: the paragraphs, lists, bold and code of an answer. |
| `state.ts` | The conversation, `ask()`, `stop()` and `clearChat()`. |
