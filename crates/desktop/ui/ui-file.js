// The user's own arrangement of the page, from ui.json as Rust checked it (ui_file.rs): for each
// piece of ui/pieces.json, its selector, whether it shows and its place. It becomes CSS rules in
// a style sheet of its own, so that elements drawn again later (rows, chips, panes) follow too.
// Every piece is set each time: a line removed from the file gives the piece its default back.

// The CSS of `ui` ({ zones: { zone: { name: { selector, shown, order } } } }). !important: the
// user's choice wins over the app's own rules.
export function rulesOf(ui) {
  const rules = [];
  for (const pieces of Object.values(ui.zones ?? {})) {
    for (const { selector, shown, order } of Object.values(pieces)) {
      rules.push(`${selector} { order: ${Number(order)} !important; }`);
      if (!shown) rules.push(`${selector} { display: none !important; }`);
    }
  }
  return rules.join("\n");
}

// Applies `ui` to `sheet`, the page's style sheet of ui.json, in place of what it held.
export function applyUi(ui, sheet) {
  sheet.replaceSync(rulesOf(ui));
}
