// Copy and paste between the terminal of a pane and the clipboard.

// The key that makes an agent read the image of the clipboard by itself. Claude Code takes Alt+V
// on Windows (code.claude.com/docs/en/keybindings); the others keep the Ctrl+V they had.
export function imageKey(agent) {
  return agent === "claude-code" ? "\x1bv" : "\x16";
}

// Where Ctrl+C and Ctrl+V copy and paste, as in Windows Terminal: every pane on Windows; elsewhere
// the user's own terminal only, an agent in a session reads them itself.
export function plainKeys(view, windows) {
  return windows || view === "terminal";
}

// The clipboard of the system. On Linux the page is refused what another program copied, and Rust
// reads it (clipboard.rs).
export function systemClipboard(page, linux, invoke) {
  return linux ? { writeText: (text) => page.writeText(text), readText: () => invoke("clipboard_text") } : page;
}

// Whether Ctrl+C copies instead of interrupting: something is selected. Held down, it does not
// interrupt once the copy has cleared the selection.
export function copies(terminal, event) {
  return event.repeat || terminal.hasSelection();
}

// The selection, to the clipboard; with `clear`, the next Ctrl+C interrupts. False when nothing
// is selected.
export async function copy(terminal, clipboard, { clear = false } = {}) {
  const text = terminal.getSelection();
  if (!text) return false;
  await clipboard.writeText(text);
  if (clear) terminal.clearSelection();
  return true;
}

// The text of the clipboard, as a paste. Without text, `image` is typed if given: the agent then
// reads the image itself.
export async function paste(terminal, clipboard, { image = null } = {}) {
  const text = await clipboard.readText();
  if (text) terminal.paste(text);
  else if (image) terminal.input(image, true);
}
