import assert from "node:assert/strict";
import { test } from "node:test";

import { keepKeyboard, keepsKeyboard } from "./keyboard.js";

const node = (field = false) => ({ matches: () => field });
const holder = (...inside) => ({ contains: (one) => inside.includes(one) });

test("a field and an open menu keep the keyboard, a button and the page do not", () => {
  const choice = node();
  assert.equal(keepsKeyboard(node(true), []), true);
  assert.equal(keepsKeyboard(choice, [holder(choice)]), true);
  assert.equal(keepsKeyboard(choice, [holder()]), false);
  assert.equal(keepsKeyboard(null, []), false);
});

test("a click, a key and the window back give the keyboard to the session, when it is on screen", () => {
  const heard = new Map();
  const later = [];
  const window = {
    document: { activeElement: node(), addEventListener: (name, run) => heard.set(name, run) },
    addEventListener: (name, run) => heard.set(name, run),
    setTimeout: (run) => later.push(run),
  };
  let shown = true;
  let given = 0;
  keepKeyboard(window, { shown: () => shown, holders: () => [], give: () => (given += 1) });
  heard.get("pointerup")();
  assert.equal(given, 0, "not before the click did its work");
  later.pop()();
  assert.equal(given, 1);
  heard.get("keydown")();
  heard.get("focus")();
  assert.equal(given, 3);
  shown = false;
  heard.get("keydown")();
  assert.equal(given, 3, "a window or a page is over the sessions");
  shown = true;
  window.document.activeElement = node(true);
  heard.get("keydown")();
  assert.equal(given, 3, "the user types in a field");
});
