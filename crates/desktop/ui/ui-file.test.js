// Tests of ui.json on the page: `node --test crates/desktop/ui/ui-file.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { applyUi, PIECES } from "./ui-file.js";

// Just enough of an element: its classes and its style.
function piece() {
  const classes = new Set();
  return {
    classList: { toggle: (name, on) => (on ? classes.add(name) : classes.delete(name)), has: (name) => classes.has(name) },
    style: { order: "" },
  };
}

function page() {
  const found = new Map(Object.values(PIECES.bar).map((selector) => [selector, piece()]));
  return { found, querySelector: (selector) => found.get(selector) ?? null };
}

const defaults = { bar: { overview: { shown: true, order: 1 }, tabs: { shown: true, order: 2 }, chips: { shown: true, order: 3 }, brand: { shown: true, order: 4 } } };

test("a hidden piece is hidden and moved pieces take their order", () => {
  const root = page();
  applyUi({ bar: { ...defaults.bar, overview: { shown: false, order: 1 }, brand: { shown: true, order: -1 } } }, root);
  assert.equal(root.found.get("#overview-tab").classList.has("ui-hidden"), true);
  assert.equal(root.found.get("#brand").style.order, "-1");
  assert.equal(root.found.get("#tabs").classList.has("ui-hidden"), false);
  assert.equal(root.found.get("#tabs").style.order, "2");
});

test("the defaults again show what was hidden", () => {
  const root = page();
  applyUi({ bar: { ...defaults.bar, chips: { shown: false, order: 3 } } }, root);
  applyUi(defaults, root);
  assert.equal(root.found.get("#chips").classList.has("ui-hidden"), false);
});

test("a piece missing from the page or from ui is left alone", () => {
  const root = page();
  root.found.delete("#brand");
  applyUi({ bar: { tabs: { shown: false, order: 2 } } }, root);
  assert.equal(root.found.get("#tabs").classList.has("ui-hidden"), true);
  assert.equal(root.found.get("#chips").style.order, "");
});
