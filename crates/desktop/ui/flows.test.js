import { test } from "node:test";
import assert from "node:assert/strict";

import { OVER_STAYS, STEPS_SHOWN, flowChip, passSessions, shownPasses } from "./flows.js";

const block = (id) => ({ id, title: "", kind: { type: "page", url: "x" }, max_runs: 5 });

const pass = (id, name, state, blocks, extra = {}) => ({
  id,
  state,
  age: 0,
  run: { workflow: { name, blocks: Object.keys(blocks).map(block) }, blocks: Object.fromEntries(Object.entries(blocks).map(([key, value]) => [key, { status: { state: value }, runs: 1 }])) },
  ...extra,
});

test("the bar shows the passes going and those over for a while, the ones going first", () => {
  const passes = [
    pass("r-1", "Recent", "over", { a: "done" }, { age: 30 }),
    pass("o-1", "Old", "over", { a: "done" }, { age: OVER_STAYS + 1 }),
    pass("c-1", "Check", "working", { a: "failed" }),
    pass("b-1", "Build", "working", { a: "done" }),
  ];
  assert.deepEqual(shownPasses(passes).map((one) => one.id), ["b-1", "c-1", "r-1"]);
});

test("a chip draws the blocks in the workflow's order with how each is doing", () => {
  const chip = flowChip(pass("p-1", "Review", "working", { tests: "done", fix: "running", post: "pending" }));
  assert.equal(chip.name, "Review");
  assert.equal(chip.state, "working");
  assert.deepEqual(chip.steps, [{ id: "tests", look: "done" }, { id: "fix", look: "running" }, { id: "post", look: "idle" }]);
  assert.deepEqual([chip.done, chip.total, chip.more], [1, 3, 0]);
});

test("a block that could not run shows on the chip, whether the pass goes on or is over", () => {
  const going = flowChip(pass("p-1", "Review", "working", { tests: "failed", docs: "running" }));
  assert.equal(going.state, "failed");
  assert.equal(going.words, "running · tests could not run");
  assert.deepEqual(going.steps, [{ id: "tests", look: "failed" }, { id: "docs", look: "running" }]);
  assert.equal(flowChip(pass("p-2", "Review", "over", { tests: "failed" })).words, "over · tests could not run");
  assert.equal(flowChip(pass("p-4", "Review", "over", { tests: "done" })).state, "done");
  assert.equal(flowChip(pass("p-3", "Review", "over", { tests: "done", post: "skipped" })).done, 2);
});

test("the sessions of a pass go under its chip, not among the sessions", () => {
  const one = pass("p-1", "Review", "working", { fix: "running", text: "done" }, { sessions: { fix: "louis/9f2a11c0", text: "lystriq/77b0e1aa" } });
  const two = pass("p-2", "Docs", "over", { write: "done" }, { sessions: { write: "louis/0000aaaa" } });
  assert.deepEqual([...passSessions([one, two])].sort(), ["louis/0000aaaa", "louis/9f2a11c0", "lystriq/77b0e1aa"]);
  assert.deepEqual(flowChip(one).sessions, [{ block: "fix", session: "louis/9f2a11c0" }, { block: "text", session: "lystriq/77b0e1aa" }]);
  assert.deepEqual(passSessions([pass("p-3", "None", "working", { a: "idle" })]).size, 0);
});

test("a long workflow draws its first blocks and counts the others", () => {
  const many = Object.fromEntries(Array.from({ length: STEPS_SHOWN + 3 }, (_, at) => [`b${at}`, "pending"]));
  const chip = flowChip(pass("p-1", "Long", "working", many));
  assert.equal(chip.steps.length, STEPS_SHOWN);
  assert.equal(chip.more, 3);
});
