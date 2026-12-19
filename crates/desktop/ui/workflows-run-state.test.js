import { test } from "node:test";
import assert from "node:assert/strict";
import { edgePassed, nodeState, nodeStates, panelOf, passesOf, purposeText, runLine, stateText, stepOf, threadGoing, threadLines } from "./workflows-run-state.js";

const NOW = 1_800_000_000_000;
const S = NOW / 1000;

function node(id, kind, title = id) {
  return { id, title, kind, x: 0, y: 0, needs: [] };
}

function step(id, pass, state, more = {}) {
  return { node: id, pass, started: S - 600, seq: pass, state, gives: {}, session: null, account: null, purpose: { for: "flow" }, branch: null, missing: null, ...more };
}

const DONE = { state: "done", at: S - 300, seq: 9 };

function view(steps, skipped = [], ended = null) {
  const blueprint = { id: "triage", name: "Triage", nodes: [node("start", "start", "Start"), node("check", "condition", "Is it new?"), node("fix", "agent", "Fix it"), node("no", "notify", "Say no"), node("ping", "notify", "Ping")], edges: [] };
  return { run: { id: "triage-1", blueprint, steps, project: "/work/kindric", account: "louis", started: S - 3600, started_by: { by: "hand" }, ended }, order: ["start", "check", "fix", "no", "ping"], skipped };
}

test("each node of a run says where it is, a branch not taken stays unlit", () => {
  const seen = { ...view([step("start", 1, DONE), step("check", 1, DONE), step("fix", 1, DONE), step("fix", 2, { state: "running" })], ["no"]), again: ["check"] };
  const states = nodeStates(seen);
  assert.deepEqual(states.start, { className: "is-done", mark: "✓", pass: 1, done: true, idle: false, branch: null });
  assert.deepEqual(states.check, { className: "is-again", mark: "↻", pass: 1, done: false, idle: true, branch: null });
  assert.equal(panelOf(seen, "check", undefined, NOW).again, true);
  assert.equal(panelOf(seen, "start", undefined, NOW).again, false);
  assert.deepEqual(states.fix, { className: "is-running", mark: "●", pass: 2, done: false, idle: false, branch: null });
  assert.deepEqual(states.no, { className: "is-skipped", mark: "–", pass: 0, done: false, idle: true, branch: null });
  assert.deepEqual(states.ping, { className: "is-none", mark: "", pass: 0, done: false, idle: true, branch: null });
  assert.equal(nodeStates(view([step("check", 1, DONE, { branch: "yes" })])).check.branch, "yes");
  assert.equal(nodeState(seen, "ping"), "none");
});

test("the passes of a node, and the step of one of them", () => {
  const run = view([step("fix", 2, { state: "running" }), step("fix", 1, DONE)]).run;
  assert.deepEqual(passesOf(run, "fix"), [1, 2]);
  assert.equal(stepOf(run, "fix").pass, 2);
  assert.equal(stepOf(run, "fix", 1).state.state, "done");
  assert.equal(stepOf(run, "fix", 3), null);
  assert.deepEqual(passesOf(run, "ping"), []);
});

test("the panel of a node shows the pass chosen, its fields and whether it has a thread", () => {
  const first = step("fix", 1, DONE, { session: "s-1", gives: { branch: "fix/one", summary: "done" } });
  const second = step("fix", 2, { state: "waiting", why: "louis at its limit", until: S + 3600 }, { session: "s-2", purpose: { for: "answer", asker: "ping", ask: "the log" } });
  const seen = view([first, second]);
  const last = panelOf(seen, "fix", undefined, NOW);
  assert.equal(last.pass, 2);
  assert.deepEqual(last.passes, [1, 2]);
  assert.match(last.state, /^waiting: louis at its limit · resumes /);
  assert.equal(last.purpose, "asked again by « Ping », which lacked the log");
  assert.equal(last.thread, true);
  const back = panelOf(seen, "fix", 1, NOW);
  assert.deepEqual(back.gives, [["branch", "fix/one"], ["summary", "done"]]);
  assert.match(back.state, /^done .* · 5 min$/);
  assert.equal(panelOf(seen, "ping", undefined, NOW).state, "not reached yet");
  assert.equal(panelOf(seen, "ping").thread, false);
  assert.equal(panelOf(seen, "start", 1).pass, null);
  assert.equal(panelOf(seen, "nothing"), null);
});

test("a node a condition left out says so, after it ran in an earlier pass too", () => {
  const seen = view([step("no", 1, DONE)], ["no", "ping"]);
  assert.equal(panelOf(seen, "ping", undefined, NOW).state, "branch not taken: the condition's answer left it out");
  const no = panelOf(seen, "no", undefined, NOW);
  assert.equal(no.left, true);
  assert.match(no.state, /^done/);
});

test("why a pass ran again, and whether its thread may still change", () => {
  const titleOf = (id) => ({ ask: "Ask" })[id] ?? id;
  assert.equal(purposeText({ purpose: { for: "again", ask: "the log", answered_by: "ask" } }, titleOf), "run again with the log, given by « Ask »");
  assert.equal(purposeText({ purpose: { for: "again", ask: "the log", answered_by: null } }), "run again: no node before it could give the log");
  assert.equal(purposeText({ purpose: { for: "flow" } }), "");
  assert.equal(threadGoing({ state: { state: "running" } }), true);
  assert.equal(threadGoing({ state: DONE }), false);
  assert.equal(stateText({ started: S - 90, state: { state: "running" } }, false, NOW), "running for 1 min");
  assert.equal(stateText({ started: S, state: { state: "stopped" } }, false, NOW), "stopped with the run");
});

test("the line under a run's name", () => {
  const going = view([]).run;
  assert.match(runLine(going, { a: { done: true }, b: { done: false } }, NOW), /^running for .+ in kindric · louis · 1 of 2 · by hand$/);
  const ended = { ...going, ended: { at: S - 600, end: "stopped" } };
  assert.match(runLine(ended, {}, NOW), /^stopped by you · .* · 50 min · kindric · louis/);
});

test("an agent's thread: the prompt, each tool with what it gave back, the last reply", () => {
  const lines = threadLines([
    { kind: "prompt", text: "Take the first issue" },
    { kind: "tool", text: "Read usage.rs" },
    { kind: "result", text: "120 lines" },
    { kind: "text", text: "Found it." },
    { kind: "tool", text: "Bash ls ~/.ssh" },
    { kind: "error", text: "refused by kindric" },
    { kind: "text", text: "Fixed, test added." },
  ]);
  assert.deepEqual(lines, [
    { kind: "prompt", text: "Take the first issue" },
    { kind: "tool", text: "Read usage.rs", result: "120 lines", failed: false },
    { kind: "reply", text: "Found it." },
    { kind: "tool", text: "Bash ls ~/.ssh", result: "refused by kindric", failed: true },
    { kind: "reply", text: "Fixed, test added.", last: true },
  ]);
  assert.equal(threadLines([{ kind: "text", text: "a" }, { kind: "tool", text: "Bash" }]).some((line) => line.last), false, "a tool after the reply: the agent is still at it");
  assert.deepEqual(threadLines([{ kind: "result", text: "cut" }]), [{ kind: "tool", text: "", result: "cut", failed: false }]);
});

test("an edge is lit when the run went along it, out of a condition only the branch it took", () => {
  const states = { check: { done: true, idle: false, branch: "no" }, fix: { done: false, idle: false }, pr: { done: false, idle: true }, back: { done: false, idle: false } };
  assert.equal(edgePassed(states, { from: "check", to: "fix", branch: "no" }), true);
  assert.equal(edgePassed(states, { from: "check", to: "back", branch: "yes" }), false, "the other branch");
  assert.equal(edgePassed(states, { from: "check", to: "pr", branch: "no" }), false, "not reached");
  assert.equal(edgePassed(states, { from: "fix", to: "back" }), false, "its start is not done");
  assert.equal(edgePassed(states, { from: "gone", to: "fix" }), false);
});
