import { test } from "node:test";
import assert from "node:assert/strict";

import { absence, checkName, checksState, checksText, due, headText, pullSide, reviewHead, reviewsText, threadPlace, tookText } from "./pull-board.js";

const NOW = Date.parse("2026-12-19T12:00:00Z");
const check = (state, more = {}) => ({ name: "test", workflow: "CI", state, started: null, ended: null, url: null, ...more });
const pull = (more = {}) => ({ number: 42, state: "open", branch: "cart", base: "main", checks: [], reviews: [], threads: [], ...more });
const found = (more) => ({ type: "found", pull: pull(more), others: [] });
const entry = (answer, seconds, more = {}) => ({ answer, at: NOW - seconds * 1000, stamp: "a", reading: false, ...more });
const state = (more = {}) => ({ stamp: "a", looked: false, working: false, ...more });

test("a session never read is due, one being read or just read is not", () => {
  assert.ok(due(undefined, state(), NOW));
  assert.ok(!due(entry(null, 60, { reading: true }), state(), NOW));
  assert.ok(!due(entry(found(), 5), state({ stamp: "b" }), NOW));
  assert.ok(due(entry(found(), 11), state({ stamp: "b" }), NOW));
});

test("an open one is read every two minutes, sooner while it moves or is looked at", () => {
  assert.ok(!due(entry(found(), 60), state(), NOW));
  assert.ok(due(entry(found(), 120), state(), NOW));
  assert.ok(due(entry(found(), 30), state({ looked: true }), NOW));
  assert.ok(due(entry(found({ checks: [check("passed"), check("waiting")] }), 30), state(), NOW));
});

test("what time alone does not change is not read again", () => {
  for (const ended of ["merged", "closed"]) {
    assert.ok(!due(entry(found({ state: ended, checks: [check("running")] }), 9999), state({ looked: true }), NOW));
    assert.ok(due(entry(found({ state: ended }), 11), state({ stamp: "b" }), NOW), "the session may have opened another");
  }
  assert.ok(!due(entry({ type: "missing", install: "x" }, 9999), state({ looked: true }), NOW));
  assert.ok(!due(entry({ type: "no_pull", branch: "main" }, 9999), state(), NOW));
  assert.ok(due(entry({ type: "no_pull", branch: "main" }, 120), state({ working: true }), NOW), "it may open one in the middle of its turn");
});

test("a failure is tried again", () => {
  assert.ok(!due(entry({ type: "failed", message: "x" }, 60), state(), NOW));
  assert.ok(due(entry({ type: "failed", message: "x" }, 120), state(), NOW));
});

test("the line in the column says the number, and how its checks go or how it ended", () => {
  assert.equal(pullSide(undefined), null);
  assert.equal(pullSide({ type: "no_pull", branch: null }), null);
  assert.deepEqual(pullSide(found()), { text: "#42", checks: null });
  assert.deepEqual(pullSide(found({ checks: [check("passed"), check("running")] })), { text: "#42", checks: "running" });
  assert.deepEqual(pullSide(found({ state: "merged", checks: [check("passed")] })), { text: "#42 merged", checks: null });
});

test("one failure is what its checks say, skipped ones say nothing", () => {
  assert.equal(checksState(pull({ checks: [check("passed"), check("running"), check("failed")] })), "failed");
  assert.equal(checksState(pull({ checks: [check("skipped")] })), null);
  assert.equal(checksText([check("passed"), check("failed"), check("passed")]), "1 failed · 2 passed");
});

test("a check is named with its workflow only when another has its name", () => {
  const one = check("passed");
  const other = check("passed", { workflow: "release" });
  assert.equal(checkName(one, [one]), "test");
  assert.equal(checkName(other, [one, other]), "release / test");
});

test("how long a check took, or runs since", () => {
  const started = "2026-12-19T11:58:56Z";
  assert.equal(tookText(check("running", { started }), NOW), "1m 04s");
  assert.equal(tookText(check("passed", { started, ended: "2026-12-19T11:59:17Z" }), NOW), "21s");
  assert.equal(tookText(check("passed", { started, ended: "2026-12-19T13:03:56Z" }), NOW), "1h 05m");
  assert.equal(tookText(check("waiting", { started }), NOW), "");
  assert.equal(tookText(check("running"), NOW), "");
});

test("the words of a pull request", () => {
  assert.equal(headText(pull()), "open · #42 · cart into main");
  const review = (state) => ({ author: "ada", state });
  assert.equal(reviewsText(pull({ threads: [{}], reviews: [review("approved"), review("changes_requested"), review("commented")] })), "1 to answer · 1 asks for changes · 1 approved");
  assert.equal(reviewHead(review("changes_requested")), "ada asked for changes");
  assert.equal(threadPlace({ path: "a.rs", line: 8 }), "a.rs:8");
  assert.equal(threadPlace({ path: "a.rs", line: null }), "a.rs");
});

test("what keeps it from showing says what to run", () => {
  assert.deepEqual(absence({ type: "missing", install: "brew install gh" }).steps.map((step) => step.command), ["brew install gh", "gh auth login"]);
  assert.equal(absence({ type: "missing", install: "https://example.com" }).steps[0].link, "https://example.com");
  assert.deepEqual(absence({ type: "signed_out" }).steps.map((step) => step.command), ["gh auth login"]);
  assert.match(absence({ type: "no_pull", branch: "cart" }).text, /^No pull request for the branch cart yet\./);
  assert.match(absence({ type: "no_pull", branch: null }).text, /^No pull request yet\./);
  assert.match(absence({ type: "failed", message: "offline" }).text, /offline/);
});
