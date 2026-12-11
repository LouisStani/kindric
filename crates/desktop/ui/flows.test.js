import { test } from "node:test";
import assert from "node:assert/strict";

import { OVER_STAYS, STEPS_SHOWN, askingBlocks, askingKeys, flowChip, flowChips, markInWorkflow, passesOf, runningPasses, shownPasses, startedOf } from "./flows.js";
import { inBar } from "./overview-board.js";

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

test("the sessions a pass started show nowhere among the sessions", () => {
  const one = pass("p-1", "Review", "working", { fix: "running", text: "done" }, { sessions: { fix: "louis/9f2a11c0", text: "lystriq/77b0e1aa" } });
  assert.deepEqual(flowChip(one).sessions, [{ block: "fix", session: "louis/9f2a11c0" }, { block: "text", session: "lystriq/77b0e1aa" }]);
  const rows = [
    { account: "louis", short_id: "9f2a11c0", state: "working" },
    { account: "louis", short_id: "11112222", state: "working" },
  ];
  markInWorkflow(rows, new Set(["louis/9f2a11c0", "pro/33334444"]));
  assert.deepEqual(rows.map((row) => row.in_workflow), [true, false]);
  assert.deepEqual(rows.filter(inBar).map((row) => row.short_id), ["11112222"], "neither the bar nor the overview shows it");
});

test("a pass shows in the tabs of its projects, and in the overview while it runs", () => {
  const both = pass("p-1", "Review", "working", { a: "running" }, { tabs: [2, 5] });
  const over = pass("p-2", "Docs", "over", { a: "done" }, { tabs: [5] });
  const none = pass("p-3", "Old", "working", { a: "running" });
  assert.deepEqual(passesOf([both, over, none], 5, false).map((one) => one.id), ["p-1", "p-2"]);
  assert.deepEqual(passesOf([both, over, none], 2, false).map((one) => one.id), ["p-1"]);
  assert.deepEqual(passesOf([both, over, none], 9, false), []);
  assert.deepEqual(passesOf([both, over, none], 2, true).map((one) => one.id), ["p-1", "p-3"]);
});

test("two passes of a workflow are told apart by the hour they started", () => {
  const at = (hours, minutes) => new Date(2026, 11, 10, hours, minutes).getTime();
  const first = pass(`review-${at(14, 2)}`, "Review", "working", { a: "running" });
  const second = pass(`review-${at(14, 5)}`, "Review", "working", { a: "running" });
  const alone = pass(`docs-${at(9, 0)}`, "Docs", "working", { a: "running" });
  assert.equal(startedOf(first), at(14, 2));
  assert.equal(startedOf({ id: "nothing" }), null);
  assert.deepEqual(flowChips([first, second, alone], "fr-FR").map((look) => look.name), ["Review 14:02", "Review 14:05", "Docs"]);
});

test("a long workflow draws its first blocks and counts the others", () => {
  const many = Object.fromEntries(Array.from({ length: STEPS_SHOWN + 3 }, (_, at) => [`b${at}`, "pending"]));
  const chip = flowChip(pass("p-1", "Long", "working", many));
  assert.equal(chip.steps.length, STEPS_SHOWN);
  assert.equal(chip.more, 3);
});

test("a block whose session asks the user makes the chip ask, before a block that could not run", () => {
  const sessions = { tests: "louis/aaaa0000", plan: "pro/9f2a11c0", post: "pro/bbbb1111" };
  const one = pass("eng-1", "kindric", "working", { tests: "failed", plan: "running", post: "pending" }, { sessions });
  const asking = askingKeys([
    { account: "pro", short_id: "9f2a11c0", asks: true },
    { account: "pro", short_id: "bbbb1111", asks: false },
    { account: "louis", short_id: null, asks: true },
  ]);
  assert.deepEqual([...asking], ["pro/9f2a11c0"]);
  const chip = flowChip(one, asking);
  assert.equal(chip.state, "asking");
  assert.equal(chip.words, "plan waits for your answer · tests could not run");
  assert.deepEqual(chip.steps.map((step) => step.look), ["failed", "asking", "idle"]);
  assert.deepEqual(chip.asks, [{ block: "plan", session: "pro/9f2a11c0" }]);
  assert.equal(flowChips([one], [], asking)[0].state, "asking");
  assert.equal(flowChip(one).state, "failed", "without sessions that ask, as before");
});

test("only a running block of a pass still going waits for the user", () => {
  const sessions = { plan: "pro/9f2a11c0", fix: "pro/cccc2222" };
  const asking = new Set(["pro/9f2a11c0", "pro/cccc2222"]);
  const going = pass("eng-1", "kindric", "working", { plan: "done", fix: "running" }, { sessions });
  assert.deepEqual(askingBlocks(going, asking), ["fix"]);
  assert.equal(flowChip(going, asking).words, "fix waits for your answer");
  const over = pass("eng-2", "kindric", "over", { plan: "running", fix: "running" }, { sessions });
  assert.deepEqual(askingBlocks(over, asking), []);
  assert.equal(flowChip(over, asking).state, "done");
  const two = pass("eng-3", "kindric", "working", { plan: "running", fix: "running" }, { sessions });
  assert.equal(flowChip(two, asking).words, "plan, fix wait for your answer");
});

test("a session of a pass that asks the user shows in the bar and the overview while it asks", () => {
  const rows = [
    { account: "pro", short_id: "9f2a11c0", state: "waiting", asks: true },
    { account: "pro", short_id: "cccc2222", state: "working", asks: false },
  ];
  markInWorkflow(rows, new Set(["pro/9f2a11c0", "pro/cccc2222"]));
  assert.deepEqual(rows.filter(inBar).map((row) => row.short_id), ["9f2a11c0"]);
  rows[0].asks = false;
  assert.deepEqual(rows.filter(inBar), [], "answered, it goes back under its pass");
});

test("the workflows page lists the passes that run, those that ask first, then the newest", () => {
  const sessions = { plan: "pro/9f2a11c0" };
  const passes = [
    pass("pro-1000", "Pro", "working", { tests: "done", plan: "pending" }),
    pass("review-3000", "Review", "over", { a: "done" }),
    pass("pro-2000", "Pro", "working", { tests: "done", plan: "running" }, { sessions }),
    pass("nightly-4000", "Nightly", "working", { a: "running" }),
  ];
  const rows = runningPasses(passes, [], new Set(["pro/9f2a11c0"]));
  assert.deepEqual(rows.map((row) => [row.id, row.state, row.workflow]), [["pro-2000", "asking", "Pro"], ["nightly-4000", "working", "Nightly"], ["pro-1000", "working", "Pro"]]);
  assert.equal(rows[0].words, "plan waits for your answer");
  assert.match(rows[0].name, /^Pro \d\d/, "two passes of one workflow are told apart by the hour");
  assert.deepEqual([rows[0].done, rows[0].total, rows[0].started], [1, 2, 2000]);
  assert.deepEqual(runningPasses([passes[1]]), [], "a pass over is not running");
});
