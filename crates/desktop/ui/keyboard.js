// The keys go to Claude Code (decision 850): while sessions are on screen, a click in the column, on
// an empty place or on a button does not keep the keyboard, it goes back to the terminal. Only what
// is made to be typed in or chosen with the keys holds it.

const FIELDS = "input, textarea, select, [contenteditable]";

// Whether `active`, the element that has the keyboard, keeps it: a field (a terminal is one), or an
// element of one of `holders`, such as an open menu.
export function keepsKeyboard(active, holders) {
  if (!active) return false;
  return active.matches(FIELDS) || holders.some((holder) => holder.contains(active));
}

// `shown()`: whether sessions are what the window shows, with nothing over them. `holders()`: the
// elements that may keep the keyboard now. `give()`: gives it to the session.
export function keepKeyboard(window, { shown, holders, give }) {
  const { document } = window;
  const check = () => {
    if (shown() && !keepsKeyboard(document.activeElement, holders())) give();
  };
  // After the click itself, which may open a window, a menu or a page.
  document.addEventListener("pointerup", () => window.setTimeout(check, 0), true);
  window.addEventListener("focus", check);
  // Whatever took the keyboard meanwhile, such as an element drawn again: before the key is read.
  document.addEventListener("keydown", check, true);
}
