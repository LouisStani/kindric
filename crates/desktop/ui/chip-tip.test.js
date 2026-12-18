// Tests of the tip of the bar's chips: `node --test crates/desktop/ui/chip-tip.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";

let listeners = {};
let under = null;
globalThis.window = { innerWidth: 800, innerHeight: 600 };
globalThis.document = {
  addEventListener: (kind, heard) => (listeners[kind] = heard),
  documentElement: { addEventListener: (kind, heard) => (listeners[kind] = heard) },
  elementFromPoint: () => under,
};
const { ChipTip } = await import("./chip-tip.js");

// An element of the page; a chip holds itself, as `closest` says.
function chip({ right = 300, top = 100 } = {}) {
  const node = { getBoundingClientRect: () => ({ right, top }) };
  node.closest = () => node;
  return node;
}
const elsewhere = { closest: () => null };

// The tip, with every change of `hidden` written down.
function bench() {
  listeners = {};
  const changes = [];
  const tip = { style: {}, offsetWidth: 300, offsetHeight: 80, text: "", set hidden(value) { changes.push(value); } };
  const chipTip = new ChipTip(tip, (session, node) => (node.text = session));
  const move = (target) => listeners.mousemove({ target, clientX: 110, clientY: 20 });
  return { tip, chipTip, changes, move };
}

test("the bar drawn again under the pointer never hides the tip, and gives it the new text", () => {
  const { tip, chipTip, changes, move } = bench();
  const first = chip();
  chipTip.add(first, "step 1");
  move(first);
  under = chip();
  chipTip.add(under, "step 2");
  chipTip.redraw();
  assert.equal(tip.text, "step 2");
  assert.ok(!changes.includes(true), "never hidden");
});

test("the tip goes when the pointer leaves, or when no chip is left under it", () => {
  const { chipTip, changes, move } = bench();
  const one = chip();
  chipTip.add(one, "one");
  move(one);
  move(elsewhere);
  assert.equal(changes.at(-1), true);
  move(one);
  under = elsewhere;
  chipTip.redraw();
  assert.equal(changes.at(-1), true);
  move(one);
  listeners.mouseleave();
  assert.equal(changes.at(-1), true);
  under = one;
  chipTip.redraw();
  assert.equal(changes.at(-1), true, "the pointer is out of the window");
});

test("a chip without a session has no tip", () => {
  const { changes, move } = bench();
  move(chip());
  assert.ok(!changes.includes(false));
});

test("the tip shows at the right of its chip, inside the window", () => {
  const { tip, chipTip, move } = bench();
  const first = chip();
  chipTip.add(first, "first");
  move(first);
  assert.deepEqual(tip.style, { left: "306px", top: "100px" });
  const last = chip({ right: 700, top: 590 });
  chipTip.add(last, "last");
  move(last);
  assert.deepEqual(tip.style, { left: "492px", top: "512px" });
});
