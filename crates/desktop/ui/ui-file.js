// The user's own arrangement of the page, from ui.json as Rust checked it (ui_file.rs): each
// piece of the bar shown or not, and its place. Every piece is set each time, so a line removed
// from the file gives the piece its default back.

// The element of each piece of the bar, by the name ui.json gives it.
export const PIECES = {
  bar: {
    overview: "#overview-tab",
    tabs: "#tabs",
    chips: "#chips",
    brand: "#brand",
  },
};

// Applies `ui` ({ bar: { name: { shown, order } } }) to the pieces found in `root`.
export function applyUi(ui, root = document) {
  for (const [zone, pieces] of Object.entries(PIECES)) {
    for (const [name, selector] of Object.entries(pieces)) {
      const element = root.querySelector(selector);
      const piece = ui[zone]?.[name];
      if (!element || !piece) continue;
      element.classList.toggle("ui-hidden", !piece.shown);
      element.style.order = `${piece.order}`;
    }
  }
}
