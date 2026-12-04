// Tests of ui.json on the page: `node --test crates/desktop/ui/ui-file.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { applyUi, rulesOf } from "./ui-file.js";

const pieces = JSON.parse(readFileSync(new URL("./pieces.json", import.meta.url), "utf8"));

// What Rust sends without ui.json: every piece of the list, shown, at its default place.
function defaults() {
  const zones = {};
  for (const [zone, list] of Object.entries(pieces)) {
    zones[zone] = Object.fromEntries(Object.entries(list).map(([name, { selector, order }]) => [name, { selector, shown: true, order }]));
  }
  return { zones };
}

test("every piece gets its place, and only hidden ones are taken out", () => {
  const ui = defaults();
  ui.zones.bar.overview.shown = false;
  ui.zones.bar.brand.order = -1;
  const rules = rulesOf(ui);
  assert.match(rules, /^#overview-tab \{ display: none !important; \}$/m);
  assert.match(rules, /^#brand \{ order: -1 !important; \}$/m);
  assert.match(rules, /^#tabs \{ order: 2 !important; \}$/m);
  assert.equal(rules.match(/display: none/g).length, 1);
});

test("the defaults hide nothing", () => {
  assert.doesNotMatch(rulesOf(defaults()), /display/);
});

test("the sheet holds the rules of the last file only", () => {
  const sheet = { text: "", replaceSync(text) { this.text = text; } };
  const hidden = defaults();
  hidden.zones.bar.chips.shown = false;
  applyUi(hidden, sheet);
  assert.match(sheet.text, /#chips \{ display: none/);
  applyUi(defaults(), sheet);
  assert.doesNotMatch(sheet.text, /display/);
});

test("an order that is not a number does not become CSS", () => {
  const ui = { zones: { bar: { tabs: { selector: "#tabs", shown: true, order: "1; } body { display: none" } } } };
  assert.equal(rulesOf(ui), "#tabs { order: NaN !important; }");
});
