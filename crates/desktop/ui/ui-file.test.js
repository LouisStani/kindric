// Tests of ui.json on the page: `node --test crates/desktop/ui/ui-file.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { applyUi, namesShown, rulesOf, stepAmong } from "./ui-file.js";

const pieces = JSON.parse(readFileSync(new URL("./pieces.json", import.meta.url), "utf8"));

// What Rust sends without ui.json: every piece of the list, shown, at its default place.
function defaults() {
  const zones = {};
  for (const [zone, list] of Object.entries(pieces)) {
    zones[zone] = Object.fromEntries(Object.entries(list).map(([name, { selector, order }]) => [name, { selector, shown: true, order: order ?? null, width: null }]));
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

test("a piece that keeps its place gets no order, and a width only when set", () => {
  const ui = defaults();
  ui.zones["overview-row"].account.shown = false;
  ui.zones.overview.side.width = 200;
  const rules = rulesOf(ui);
  assert.doesNotMatch(rules, /\.row-account \{ order/);
  assert.match(rules, /^\.row-account \{ display: none !important; \}$/m);
  assert.match(rules, /^\.control-side \{ width: 200px !important; \}$/m);
  assert.equal(rules.match(/width:/g).length, 1);
});

test("the keys skip what ui.json hides, and go everywhere when it hides all", () => {
  const hidden = new Set(["memory"]);
  const isShown = (element) => !hidden.has(element);
  const names = ["accounts", "memory", "sessions"];
  assert.deepEqual(namesShown(names, (name) => name, isShown), ["accounts", "sessions"]);
  hidden.add("accounts").add("sessions");
  assert.deepEqual(namesShown(names, (name) => name, isShown), names);
  assert.deepEqual(namesShown(names, () => null, isShown), names, "a name without an element stays");
});

test("a step goes round among the names shown", () => {
  const shown = ["accounts", "sessions", "shortcuts"];
  assert.equal(stepAmong(shown, "sessions", 1), "shortcuts");
  assert.equal(stepAmong(shown, "shortcuts", 1), "accounts");
  assert.equal(stepAmong(shown, "accounts", -1), "shortcuts");
  assert.equal(stepAmong(shown, "memory", 1), "accounts", "from a hidden one, the first shown");
});
