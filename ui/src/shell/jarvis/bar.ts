// The command bar's text box, for whoever wants the keys to go there.
export const focusBar = () => requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>('.jv-bar textarea')?.focus());
