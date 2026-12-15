import assert from "node:assert/strict";
import { test } from "node:test";

import { Edits, elementFrom, lineOf, nudged, outcomeOf, pageLine, paletteFrom, rowOf } from "./page-edit-board.js";
import { readable, selectorOf, short } from "./page-edit-frame.js";

// A change as the frame tells it, numbered as the window asked.
function change(edits, act, id, more = {}) {
  edits.add({ n: edits.next(act, id, more.property), act, id, where: `#e${id}`, ...more });
}

test("typing in a field is one change, undone at once", () => {
  const edits = new Edits();
  change(edits, "text", 1, { from: "Save", to: "K" });
  change(edits, "text", 1, { from: "K", to: "Keep" });
  assert.equal(edits.done.length, 1);
  assert.deepEqual(edits.lines(), ["#e1: text « Save » → « Keep »"]);
  edits.settle();
  change(edits, "text", 1, { from: "Keep", to: "Keep it" });
  assert.equal(edits.done.length, 2, "left, then typed again");
  assert.deepEqual(edits.lines(), ["#e1: text « Save » → « Keep it »"]);
  assert.equal(edits.undo().to, "Keep it");
  assert.equal(edits.undo().to, "Keep");
  assert.equal(edits.undo(), null);
  assert.deepEqual(edits.lines(), []);
});

test("the page may answer late: nothing typed fast is lost", () => {
  const edits = new Edits();
  const numbers = ["K", "Ke", "Keep"].map((to) => [edits.next("text", 1), to]);
  edits.settle();
  const color = edits.next("style", 1, "color");
  edits.comment({ id: 1, where: "#e1" }, "ok");
  edits.add({ n: color, act: "style", id: 1, where: "#e1", property: "color", from: "red", to: "blue" });
  let from = "Save";
  for (const [n, to] of numbers) {
    edits.add({ n, act: "text", id: 1, where: "#e1", from, to });
    from = to;
  }
  assert.deepEqual(edits.lines(), ["#e1: text « Save » → « Keep »", "#e1: color red → blue", "#e1: comment « ok »"]);
  const undone = edits.undo();
  edits.add({ ...undone, to: "late" });
  assert.equal(edits.done.length, 2, "an undone change does not come back");
});

test("what is put back as it was is no change", () => {
  const edits = new Edits();
  change(edits, "style", 1, { property: "color", from: "#333333", to: "red" });
  change(edits, "style", 2, { property: "gap", from: "0px", to: "8px" });
  change(edits, "style", 1, { property: "color", from: "red", to: "#333333" });
  assert.deepEqual(edits.lines(), ["#e2: gap 0px → 8px"]);
});

test("moves are told in the order that gives the page the user sees", () => {
  const edits = new Edits();
  change(edits, "move", 1, { parent: 9, from: 0, at: 1, to: "after #e2" });
  change(edits, "move", 1, { parent: 9, from: 1, at: 2, to: "after #e3" });
  assert.deepEqual(edits.lines(), ["#e1: moved after #e3"], "two steps of one element");
  change(edits, "move", 3, { parent: 9, from: 1, at: 0, to: "before #e2" });
  change(edits, "move", 1, { parent: 9, from: 2, at: 1, to: "before #e2" });
  assert.deepEqual(edits.lines(), ["#e1: moved after #e3", "#e3: moved before #e2", "#e1: moved before #e2"]);
  const back = new Edits();
  change(back, "move", 1, { parent: 9, from: 0, at: 1, to: "after #e2" });
  change(back, "move", 1, { parent: 9, from: 1, at: 0, to: "before #e2" });
  assert.deepEqual(back.lines(), []);
});

test("a removed element takes the changes inside it, not its comment", () => {
  const edits = new Edits();
  change(edits, "text", 2, { from: "a", to: "b" });
  change(edits, "style", 1, { property: "color", from: "#000000", to: "red" });
  edits.comment({ id: 1, where: "#e1" }, "put it in the menu");
  change(edits, "text", 5, { from: "c", to: "d" });
  change(edits, "remove", 1, { inside: [2] });
  assert.deepEqual(edits.lines(), ["#e1: comment « put it in the menu »", "#e5: text « c » → « d »", "#e1: removed"]);
  edits.undo();
  assert.equal(edits.lines().length, 4, "undone, they are back");
});

test("a comment emptied is gone", () => {
  const edits = new Edits();
  edits.comment({ id: 1, where: "#e1" }, "a list");
  assert.equal(edits.commentOf(1), "a list");
  edits.comment({ id: 1, where: "#e1" }, "");
  assert.deepEqual(edits.lines(), []);
});

test("an answer of the page that nobody asked for is left out", () => {
  const edits = new Edits();
  edits.add({ n: 7, act: "text", id: 1, where: "#e1", from: "a", to: "forged" });
  assert.deepEqual(edits.lines(), []);
});

test("a line stays one line, and the list splits it in two", () => {
  const told = { act: "comment", where: "#e1 « Save »", to: "first\nsecond", from: "" };
  assert.equal(lineOf(told), "#e1 « Save »: comment « first second »");
  assert.deepEqual(rowOf(told), { title: "« Save »", detail: "comment « first second »" });
});

test("what the page says of an element is bounded", () => {
  assert.equal(elementFrom(null), null);
  assert.equal(elementFrom({ id: "1" }), null);
  const taken = elementFrom({ id: 1, name: "x".repeat(500), styles: { color: 4 }, path: "no", earlier: "yes" });
  assert.equal(taken.name.length, 80);
  assert.deepEqual([taken.styles, taken.path, taken.earlier, taken.text], [{ color: "" }, [], false, null]);
  assert.deepEqual(paletteFrom([{ value: "#111111", color: "#111111" }, { value: "#111111", color: "#111111" }, {}]), [{ value: "#111111", color: "#111111" }]);
});

test("the arrows change a size by one step", () => {
  assert.equal(nudged("12px", 1), "13px");
  assert.equal(nudged("1.2rem", -1), "1.1rem");
  assert.equal(nudged("-4px", 10), "6px");
  assert.equal(nudged("4px 8px", 1), null);
  assert.equal(nudged("auto", 1), null);
});

test("the session gets the changes with an approval too, nothing when closed", () => {
  const edits = new Edits();
  change(edits, "remove", 1, { inside: [] });
  assert.deepEqual(outcomeOf("approved", edits, " ok "), { kind: "approved", changes: ["#e1: removed"], note: "ok" });
  assert.deepEqual(outcomeOf("closed", edits, "x"), { kind: "closed" });
  assert.equal(pageLine({ session_id: "aaaaaaaa-1111", account: "louis", path: "C:\\p\\page.html" }, []), "session aaaaaaaa · louis · page.html");
});

test("an element is named by its place in the file as it was written", () => {
  const body = { tag: "body", parent: null, id: "", index: 2 };
  const nav = { tag: "nav", parent: body, id: "menu", index: 1 };
  const link = { tag: "a", parent: nav, id: "", index: 3 };
  const p = { tag: "p", parent: body, id: "", index: 2 };
  const placeOf = (element) => (element.tag ? element : null);
  assert.equal(selectorOf(link, placeOf), "#menu > a:nth-child(3)");
  assert.equal(selectorOf(p, placeOf), "body > p:nth-child(2)");
  assert.equal(selectorOf({}, placeOf), null, "added by a script since");
});

test("colors and texts read as a person writes them", () => {
  assert.equal(readable("rgb(34, 0, 255)"), "#2200ff");
  assert.equal(readable("rgba(0, 0, 0, 0)"), "transparent");
  assert.equal(readable("rgba(0, 0, 0, 0.5)"), "rgba(0, 0, 0, 0.5)");
  assert.equal(readable("12px"), "12px");
  assert.equal(short("  a \n b ", 10), "a b");
  assert.equal(short("abcdefgh", 5), "abcd…");
});
