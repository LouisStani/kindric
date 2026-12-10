import { test } from "node:test";
import assert from "node:assert/strict";

import { EVENTS, scheduleChoice, scheduleFrom } from "./workflows-board.js";
import { INPUT, MIN_SCALE, NODE, addBlock, conditionText, connect, contentBox, frame, freeId, inputPlace, linkPath, loopLinks, passLook, placeAll, problemsOf, readable, removeBlock, renameBlock, startBlocks } from "./workflows-board.js";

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
  assert.ok(contentBox(places, inputPlace(places, workflow)).right >= 900 + NODE.width);
});

test("a column shorter than the tallest is centred on it, and the input sits level with the starts", () => {
  const workflow = review();
  const places = placeAll(workflow);
  const middle = (ids) => ids.reduce((sum, id) => sum + places.get(id)[1], 0) / ids.length;
  assert.equal(places.get("fix")[1], places.get("judge")[1] - (NODE.height + 40), "two blocks in the second column, one over the other");
  assert.equal(middle(["fix", "judge"]), middle(["tests", "text"]), "both columns share their middle");
  const [inputX, inputY] = inputPlace(places, workflow);
  assert.equal(inputY, middle(["tests", "text"]));
  assert.ok(inputX + INPUT.width < places.get("tests")[0], "left of the blocks");
});

test("the drawing is centred in the view, keeps its place while it fits, and starts at the edge when larger", () => {
  const box = { left: 100, top: 50, right: 500, bottom: 250 };
  const centred = frame(box, { width: 1000, height: 600 });
  assert.deepEqual(centred, { dx: 200, dy: 150, scale: 1, width: 1000, height: 600 });
  assert.equal((box.left + centred.dx + box.right + centred.dx) / 2, 500, "middle of the view");
  const moved = { ...box, right: 600 };
  assert.deepEqual(frame(moved, { width: 1000, height: 600 }, centred), centred, "a block moved within the view: nothing jumps");
  const out = { ...box, right: 900 };
  assert.equal(frame(out, { width: 1000, height: 600 }, centred).dx, 0, "out of the view: centred again");
  const shrunk = frame({ left: 0, top: 0, right: 1250, bottom: 100 }, { width: 1000, height: 600 });
  assert.equal(shrunk.scale, 0.8, "a bit larger than the view: shrunk to fit");
  assert.equal(shrunk.dx, 0);
  assert.equal(shrunk.dy, Math.round((600 / 0.8 - 100) / 2), "centred in the height the scale gives");
  const large = frame({ left: -40, top: 0, right: 1960, bottom: 100 }, { width: 1000, height: 600 });
  assert.equal(large.scale, MIN_SCALE, "much larger: shrunk no more than MIN_SCALE");
  assert.equal(large.dx, 40, "and from its left edge");
  assert.equal(large.width, 2000, "the canvas scrolls to its right edge");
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
  assert.equal(addBlock(workflow, "script", [0, 0]).workflow.blocks.at(-1).kind.directory, "~", "no folder: home");
  const made = addBlock({ ...workflow, folder: "/home/u/web" }, "agent", [0, 0]).workflow;
  assert.equal(made.blocks.at(-1).kind.directory, "/home/u/web", "a new block works in the workflow's project");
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

test("a pass shows done, running, and why a block failed; nothing waits for the user", () => {
  const pass = {
    state: "working",
    run: { blocks: { tests: { status: { state: "done" }, runs: 2 }, fix: { status: { state: "running" }, runs: 1 }, judge: { status: { state: "failed", reason: "no account (tried 5 times)" }, runs: 5 } } },
  };
  const look = passLook(pass);
  assert.deepEqual(look.blocks.get("tests"), { look: "done", runs: 2, reason: "" });
  assert.equal(look.blocks.get("fix").look, "running");
  assert.deepEqual(look.blocks.get("judge"), { look: "failed", runs: 5, reason: "no account (tried 5 times)" });
  assert.equal(look.state, "working");
});

test("the block panel scrolls instead of squeezing its fields", async () => {
  const { readFile } = await import("node:fs/promises");
  const css = await readFile(new URL("./style.css", import.meta.url), "utf8");
  assert.match(css, /^\.wf-panel > \* \{[^}]*flex-shrink: 0;[^}]*\}/m);
});

test("the « starts on its own » menu reads and writes intervals and events", () => {
  assert.equal(scheduleChoice(undefined), "");
  assert.equal(scheduleChoice({ every_minutes: 60, input: "main" }), "60");
  assert.equal(scheduleChoice({ on: "pr_opened" }), "on:pr_opened");
  assert.equal(scheduleFrom("", { every_minutes: 60 }), undefined);
  assert.deepEqual(scheduleFrom("15", { every_minutes: 60, input: "main" }), { every_minutes: 15, input: "main" }, "an interval keeps its input");
  assert.deepEqual(scheduleFrom("on:session_done", { every_minutes: 60, input: "main" }), { on: "session_done" });
  assert.deepEqual(EVENTS.map(([, event]) => scheduleChoice(scheduleFrom(`on:${event}`))), ["on:session_done", "on:pr_opened"]);
});
