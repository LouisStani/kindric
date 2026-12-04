// The user's own arrangement of the page, from ui.json as Rust checked it (ui_file.rs): for each
// piece of ui/pieces.json, its selector, whether it shows and its place. It becomes CSS rules in
// a style sheet of its own, so that elements drawn again later (rows, chips, panes) follow too.
// Every piece is set each time: a line removed from the file gives the piece its default back.

// The CSS of `ui` ({ zones: { zone: { name: { selector, shown, order, width } } } }): `order`
// is null for a piece that keeps its place, `width` null for one of the page's own width.
// !important: the user's choice wins over the app's own rules.
export function rulesOf(ui) {
  const rules = [];
  for (const pieces of Object.values(ui.zones ?? {})) {
    for (const { selector, shown, order, width } of Object.values(pieces)) {
      if (order !== null && order !== undefined) rules.push(`${selector} { order: ${Number(order)} !important; }`);
      if (width !== null && width !== undefined) rules.push(`${selector} { width: ${Number(width)}px !important; }`);
      if (!shown) rules.push(`${selector} { display: none !important; }`);
    }
  }
  return rules.join("\n");
}

// Applies `ui` to `sheet`, the page's style sheet of ui.json, in place of what it held.
export function applyUi(ui, sheet) {
  sheet.replaceSync(rulesOf(ui));
}

// Whether ui.json leaves `element` shown: what it hides, the keys skip too.
export function shownByUi(element) {
  return getComputedStyle(element).display !== "none";
}

// The `names` whose element ui.json leaves shown, in their order; all of them if it hides every
// one, so that the keys still go somewhere.
export function namesShown(names, elementOf, isShown = shownByUi) {
  const shown = names.filter((name) => {
    const element = elementOf(name);
    return !element || isShown(element);
  });
  return shown.length > 0 ? shown : names;
}

// The name `step` places after `current` among those shown (`names` in their order).
export function stepAmong(names, current, step) {
  const index = names.indexOf(current);
  if (index === -1) return names[0];
  return names[(index + step + names.length) % names.length];
}
