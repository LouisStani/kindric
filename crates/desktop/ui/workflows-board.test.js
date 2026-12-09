import { test } from "node:test";
import assert from "node:assert/strict";

import { NODE, addBlock, conditionText, connect, extent, freeId, linkPath, loopLinks, passLook, placeAll, problemsOf, readable, removeBlock, renameBlock, startBlocks } from "./workflows-board.js";

const script = (id, command = "cargo test") => ({ id, title: "", kind: { type: "script", command, directory: "~" }, max_runs: 5 });
const agent = (id, prompt = "") => ({ id, title: "", kind: { type: "agent", directory: "~", prompt, output: [{ name: "done", kind: "yes_no", description: "" }] }, max_runs: 5 });

// tests → fix (if not ok) → tests (loop); tests → judge (if ok); text starts on its own.
const review = () => ({
  name: "Review",
  blocks: [script("tests"), agent("fix", "Fix {{tests.output}}"), agent("judge"), agent("text")],
  links: [
    { from: "tests", to: "fix", condition: { field: "ok", op: "is", value: "false" } },
    { from: "fix", to: "tests" },
    { from: "tests", to: "judge", condition: { field: "ok", op: "is", value: "true" } },
  ],
  max_parallel: 3,
});

test("the first block and the blocks nothing leads to start; a link back is a loop", () => {
  const workflow = review();
  assert.deepEqual(startBlocks(workflow), ["tests", "text"]);
  assert.deepEqual(loopLinks(workflow), [false, true, false]);
});

test("blocks without a place go in columns by their distance from the start; a place given stays", () => {
  const workflow = review();
  workflow.blocks[2].position = [900, 400];
  const places = placeAll(workflow);
  assert.equal(places.get("tests")[0], places.get("text")[0], "both start: first column");
  assert.ok(places.get("fix")[0] > places.get("tests")[0], "the loop does not push tests after fix");
  assert.notEqual(places.get("tests")[1], places.get("text")[1], "two blocks of a column one under the other");
  assert.deepEqual(places.get("judge"), [900, 400]);
  assert.ok(extent(places).width >= 900 + NODE.width);
});

test("a link goes left to right, straight down to a block below, and a loop beside it", () => {
  const a = { x: 0, y: 100, width: 160, height: 58 };
  const b = { x: 300, y: 100, width: 160, height: 58 };
  const under = { x: 0, y: 300, width: 160, height: 58 };
  assert.deepEqual(linkPath(a, b, false), { d: "M160,129 C230,129 230,129 300,129", label: [230, 129], side: "center" });
  assert.equal(linkPath(a, under, false).d, "M48,158 C48,229 48,229 48,300", "down at 30 %");
  assert.equal(linkPath(a, under, false).side, "left");
  assert.equal(linkPath(under, a, true).d, "M112,300 C112,229 112,229 112,158", "back up at 70 %, beside it");
  assert.equal(linkPath(under, a, true).side, "right");
  assert.ok(linkPath(b, a, true).d.startsWith("M380,100 C380,54"), "same row: over the top");
});

test("a condition reads short", () => {
  const [tests] = review().blocks;
  assert.equal(conditionText(review().links[0], tests), "if not ok");
  assert.equal(conditionText(review().links[2], tests), "if ok");
  assert.equal(conditionText({ condition: { field: "output", op: "contains", value: "panic" } }, tests), "if output has panic");
  assert.equal(conditionText({ from: "a", to: "b" }, tests), "");
});

test("a block added gets a free id, a place and its kind's defaults", () => {
  const { workflow, id } = addBlock(review(), "agent", [10, 20], "reviewer");
  assert.equal(id, "reviewer");
  const block = workflow.blocks.at(-1);
  assert.equal(block.kind.agent, "reviewer");
  assert.deepEqual(block.position, [10, 20]);
  assert.equal(freeId(workflow, "reviewer"), "reviewer-2");
  assert.equal(addBlock(workflow, "script", [0, 0]).id, "script");
});

test("linking twice is refused; removing a block takes its links", () => {
  assert.equal(connect(review(), "tests", "fix"), null);
  assert.equal(connect(review(), "text", "judge").links.length, 4);
  const removed = removeBlock(review(), "fix");
  assert.deepEqual(removed.links.map((link) => `${link.from}>${link.to}`), ["tests>judge"]);
});

test("renaming a block carries its links and the {{…}} that read it", () => {
  const renamed = renameBlock(review(), "tests", "check");
  assert.equal(renamed.blocks[1].kind.prompt, "Fix {{check.output}}");
  assert.deepEqual(renamed.links.map((link) => `${link.from}>${link.to}`), ["check>fix", "fix>check", "check>judge"]);
  assert.equal(renameBlock(review(), "tests", "fix"), null, "taken");
  assert.equal(renameBlock(review(), "tests", "a b"), null, "not an id");
  assert.equal(renameBlock(review(), "tests", "input"), null);
});

test("a block reads the blocks that lead to it, a script through its environment", () => {
  assert.deepEqual(readable(review(), "fix"), ["{{input}}", "{{tests.ok}}", "{{tests.code}}", "{{tests.output}}", "{{fix.done}}"]);
  assert.deepEqual(readable(review(), "text"), ["{{input}}", "{{text.done}}"]);
  assert.ok(readable(review(), "tests").includes("$KINDRIC_FIX_DONE"));
});

test("a block's panel shows the problems that name it", () => {
  const problems = ["Block « fix » has no task.", "A link goes to « zz », which is no block."];
  assert.deepEqual(problemsOf(problems, "fix"), ["Block « fix » has no task."]);
});

test("a pass shows done, running and what waits for the user", () => {
  const pass = {
    state: "paused",
    pause: { why: "failed", block: "judge", reason: "its session stopped without giving its output (louis/ab12)" },
    run: { blocks: { tests: { status: { state: "done" }, runs: 2 }, fix: { status: { state: "running" }, runs: 1 }, judge: { status: { state: "failed", reason: "x" }, runs: 1 } } },
  };
  const look = passLook(pass);
  assert.deepEqual(look.blocks.get("tests"), { look: "done", runs: 2 });
  assert.equal(look.blocks.get("fix").look, "running");
  assert.equal(look.blocks.get("judge").look, "need");
  assert.equal(look.asks, "judge: its session stopped without giving its output (louis/ab12)");
  assert.equal(passLook({ state: "paused", pause: { why: "max_runs", block: "fix" }, run: { blocks: {} } }).asks, "fix ran as many times as allowed");
});
