import { test } from "node:test";
import assert from "node:assert/strict";

import { GRID, arranged, guidesOf, onGridAll, before, freeSpot, connect, edgeLabel, edgePath, emptyBlueprint, fit, stacked, freeId, givesOf, goesBack, newNode, nodeLine, placeholders, problemsByNode, sourcesOf, usedNotNeeded, withoutNode, NODE_HEIGHT, NODE_WIDTH } from "./workflows-graph.js";

// The blueprint of the mockups: Start → Sentry issues → Fix → Run the tests → Tests pass?, yes →
// Open the PR → PR ready, no → back to Fix.
const triage = {
  id: "triage",
  name: "Sentry triage → PR",
  nodes: [
    { id: "start", title: "Start", kind: "start", inputs: [{ name: "sentry_project" }], schedules: [], needs: [], x: 40, y: 80 },
    { id: "api", title: "Sentry issues", kind: "api", method: "GET", url: "https://sentry.io/api/{sentry_project}", headers: [], body: "", needs: [{ name: "sentry_project" }], x: 40, y: 200 },
    { id: "fix", title: "Fix the top issue", kind: "agent", agent: "claude_code", account: null, prompt: "Take {body}. If {output} is given, fix again.", gives: [{ name: "branch" }, { name: "summary" }], needs: [{ name: "body" }, { name: "output", optional: true }], x: 40, y: 320 },
    { id: "cmd", title: "Run the tests", kind: "command", command: "cargo test", needs: [], x: 40, y: 440 },
    { id: "if", title: "Tests pass?", kind: "condition", test: { field: "exit_code", op: "equals", value: "0" }, needs: [{ name: "exit_code" }], x: 40, y: 560 },
    { id: "pr", title: "Open the PR", kind: "agent", agent: "codex", account: "louis", prompt: "{branch} {summary} {pr_title}", gives: [{ name: "pr_url" }], needs: [{ name: "branch" }, { name: "summary" }, { name: "pr_title" }], x: 400, y: 560 },
    { id: "note", title: "PR ready", kind: "notify", heading: "{pr_url}", body: "", needs: [{ name: "pr_url" }], x: 400, y: 680 },
  ],
  edges: [
    { from: "start", to: "api" },
    { from: "api", to: "fix" },
    { from: "fix", to: "cmd" },
    { from: "cmd", to: "if" },
    { from: "if", to: "pr", branch: "yes" },
    { from: "pr", to: "note" },
    { from: "if", to: "fix", branch: "no" },
  ],
};
const order = ["start", "api", "fix", "cmd", "if", "pr", "note"];
const node = (id) => triage.nodes.find((one) => one.id === id);

test("each kind gives what crates/flows gives for it", () => {
  assert.deepEqual(givesOf(node("start")), ["sentry_project"]);
  assert.deepEqual(givesOf(node("fix")), ["branch", "summary"]);
  assert.deepEqual(givesOf(node("api")), ["status", "body"]);
  assert.deepEqual(givesOf(node("cmd")), ["exit_code", "output"]);
  assert.deepEqual(givesOf(newNode(triage, "git", 0, 0)), ["commit", "branch", "pr_url", "error"]);
  assert.deepEqual(givesOf(node("if")), []);
  assert.deepEqual(givesOf(node("note")), ["error"]);
});

test("placeholders are the names between braces, once each, like blueprint.rs reads them", () => {
  assert.deepEqual(placeholders("{a} {b.c} {a} {Not} {with space} {}"), ["a", "b.c"]);
  assert.deepEqual(placeholders(undefined), []);
});

test("a field used and not needed is offered, secrets and needed ones are not", () => {
  const agent = { ...node("fix"), prompt: "{body} {log} {secret.token} {output}" };
  assert.deepEqual(usedNotNeeded(agent), ["log"]);
  const condition = { ...node("if"), needs: [] };
  assert.deepEqual(usedNotNeeded(condition), ["exit_code"]);
  const git = { ...newNode(triage, "git", 0, 0), pull_request: { title: "{summary}", body: "" } };
  assert.deepEqual(usedNotNeeded(git), ["summary"]);
});

test("the nodes before one are the nearest first, through a loop too", () => {
  assert.deepEqual(before(triage, "api"), ["start"]);
  assert.deepEqual(before(triage, "pr"), ["if", "cmd", "fix", "api", "start"]);
  assert.deepEqual(before(triage, "fix"), ["api", "if", "start", "cmd"]);
});

test("a need comes from the nodes before that give it, none when nothing does", () => {
  assert.deepEqual(sourcesOf(triage, "fix"), { body: ["Sentry issues"], output: ["Run the tests"] });
  assert.deepEqual(sourcesOf(triage, "pr"), { branch: ["Fix the top issue"], summary: ["Fix the top issue"], pr_title: [] });
});

test("an edge carries the needs of its end that its start or a node before gives, after its branch", () => {
  const label = (from, to) => edgeLabel(triage, triage.edges.find((edge) => edge.from === from && edge.to === to));
  assert.equal(label("start", "api"), "sentry_project");
  assert.equal(label("if", "pr"), "yes · branch, summary");
  assert.equal(label("if", "fix"), "no · body, output");
  assert.equal(label("cmd", "if"), "exit_code");
  assert.equal(label("fix", "cmd"), "");
});

test("an edge to a node met before its start goes back", () => {
  assert.equal(goesBack(order, { from: "if", to: "fix" }), true);
  assert.equal(goesBack(order, { from: "if", to: "pr" }), false);
  assert.equal(goesBack(order, { from: "new", to: "fix" }), false);
});

test("a new node gets a free id and what its kind needs", () => {
  assert.equal(freeId(triage, "agent"), "agent");
  const more = { ...triage, nodes: [...triage.nodes, { id: "agent" }, { id: "agent-2" }] };
  assert.equal(freeId(more, "agent"), "agent-3");
  const agent = newNode(more, "agent", 10.4, 20.6);
  assert.deepEqual(agent, { id: "agent-3", title: "Agent", kind: "agent", needs: [], x: 10, y: 21, agent: "claude_code", account: null, prompt: "", gives: [] });
  assert.deepEqual(newNode(triage, "condition", 0, 0).test, { field: "", op: "not_empty", value: "" });
  assert.equal(newNode(triage, "start", 0, 0).id, "start-2");
});

test("an edge is refused to Start, to itself, twice, and from a condition past yes and no", () => {
  assert.deepEqual(connect(triage, "cmd", "note"), { edge: { from: "cmd", to: "note" } });
  assert.match(connect(triage, "cmd", "start").refused, /begins at Start/);
  assert.match(connect(triage, "cmd", "cmd").refused, /itself/);
  assert.match(connect(triage, "fix", "cmd").refused, /already/);
  assert.match(connect(triage, "if", "note").refused, /« yes » and its « no »/);
  const onlyYes = { ...triage, edges: triage.edges.filter((edge) => edge.branch !== "no") };
  assert.deepEqual(connect(onlyYes, "if", "note"), { edge: { from: "if", to: "note", branch: "no" } });
  const none = { ...triage, edges: [] };
  assert.deepEqual(connect(none, "if", "note"), { edge: { from: "if", to: "note", branch: "yes" } });
});

test("a node removed takes its edges with it", () => {
  const left = withoutNode(triage, "if");
  assert.equal(left.nodes.length, 6);
  assert.deepEqual(left.edges.map((edge) => `${edge.from}>${edge.to}`), ["start>api", "api>fix", "fix>cmd", "pr>note"]);
  assert.equal(triage.nodes.length, 7);
});

test("problems are grouped by node, the blueprint's own under the empty name", () => {
  const by = problemsByNode([{ node: "pr", message: "a" }, { node: null, message: "b" }, { node: "pr", message: "c" }]);
  assert.deepEqual(by.get("pr"), ["a", "c"]);
  assert.deepEqual(by.get(""), ["b"]);
});

test("the line under a node says what it does", () => {
  assert.equal(nodeLine(node("start")), "by hand");
  assert.equal(nodeLine({ ...node("start"), schedules: [{ when: { every: "minutes", minutes: 15 } }], events: [{ on: "pr_opened" }] }), "every 15 min · on PR opened");
  assert.equal(nodeLine(node("fix")), "Claude Code · same as launch");
  assert.equal(nodeLine(node("pr")), "Codex · account louis");
  assert.equal(nodeLine(node("api")), "GET sentry.io");
  assert.equal(nodeLine(node("if")), "exit_code == 0");
  assert.equal(nodeLine({ ...node("if"), test: { field: "log", op: "empty", value: "" } }), "log is empty");
  assert.equal(nodeLine(newNode(triage, "git", 0, 0)), "commit · push");
});

test("fit shows every node and never zooms past 100 %", () => {
  const small = fit([{ x: 0, y: 0 }], 1000, 800);
  assert.equal(small.scale, 1);
  assert.equal(small.x, (1000 - NODE_WIDTH) / 2);
  const big = fit(triage.nodes, 300, 300);
  assert.ok(big.scale < 1 && big.scale >= 0.3);
  assert.deepEqual(fit([], 100, 100), { scale: 1, x: 40, y: 40 });
  const kept = fit(triage.nodes, 1000, 900, { top: 200, right: 300, left: 140 });
  assert.ok(kept.x + 40 * kept.scale >= 140, "nothing under the room on the left");
  assert.ok(kept.y + 80 * kept.scale >= 200, "nothing under the problems at the top");
  assert.ok(kept.x + 610 * kept.scale <= 700, "nothing under the list on the right");
});

test("an edge goes down, sideways on the same row, round the left when it goes back", () => {
  const down = edgePath({ x: 0, y: 0 }, { x: 0, y: 200 }, false);
  assert.match(down.d, new RegExp(`^M${NODE_WIDTH / 2} ${NODE_HEIGHT} `));
  assert.deepEqual(down.end, { x: NODE_WIDTH / 2, y: 200 });
  const side = edgePath({ x: 0, y: 0 }, { x: 400, y: 0 }, false);
  assert.match(side.d, new RegExp(`^M${NODE_WIDTH} ${NODE_HEIGHT / 2} `));
  const leftwards = edgePath({ x: 400, y: 0 }, { x: 0, y: 0 }, false);
  assert.ok(leftwards.d.startsWith("M400 "), "it leaves by the left side");
  assert.deepEqual(leftwards.end, { x: NODE_WIDTH, y: NODE_HEIGHT / 2 }, "it comes in by the right side");
  const back = edgePath({ x: 0, y: 400 }, { x: 0, y: 0 }, true);
  assert.equal(back.label.x, -72);
});

test("a new blueprint has its Start and nothing else", () => {
  const fresh = emptyBlueprint("New workflow");
  assert.equal(fresh.id, "");
  assert.deepEqual(fresh.nodes.map((one) => one.kind), ["start"]);
  assert.deepEqual(fresh.edges, []);
});

test("nodes written without a place are put in rows by run order, a condition's two ways side by side", () => {
  const bare = { ...triage, nodes: triage.nodes.map((node) => ({ ...node, x: 0, y: 0 })) };
  assert.equal(stacked(bare.nodes), true);
  assert.equal(stacked(triage.nodes), false);
  assert.equal(stacked([{ x: 0, y: 0 }]), false);
  const placed = Object.fromEntries(arranged(bare, order).map((node) => [node.id, [node.x, node.y]]));
  const step = 6 * GRID;
  assert.deepEqual(placed.start, [44, 44]);
  assert.deepEqual(placed.api, [44, 44 + step]);
  assert.deepEqual(placed.fix, [44, 44 + 2 * step], "the « no » edge back from the test does not push Fix down");
  assert.deepEqual(placed.pr, [44, 44 + 5 * step]);
  assert.deepEqual(placed.note, [44, 44 + 6 * step]);
  const branching = { nodes: [{ id: "a" }, { id: "b" }, { id: "c" }], edges: [{ from: "a", to: "b" }, { from: "a", to: "c" }] };
  const side = arranged(branching, ["a", "b", "c"]);
  assert.deepEqual(side.map((node) => [node.x, node.y]), [[44, 44], [44, 44 + step], [44 + 12 * GRID, 44 + step]]);
  assert.equal(stacked(arranged(bare, order)), false);
});

test("a new node goes to the free place nearest to the middle of the view", () => {
  assert.deepEqual(freeSpot([], { x: 100, y: 100 }), { x: 110, y: 110 }, "on the grid");
  const spot = freeSpot(triage.nodes, { x: 50, y: 330 });
  const covers = triage.nodes.some((node) => Math.abs(node.x - spot.x) < NODE_WIDTH + 20 && Math.abs(node.y - spot.y) < NODE_HEIGHT + 20);
  assert.equal(covers, false, "it covers no node");
  assert.ok(Math.hypot(spot.x - 50, spot.y - 330) <= 11 * GRID + GRID, "it stays next to where it was asked");
});

test("a blueprint placed before the grid goes on it, its nodes nearly in line put in line", () => {
  const nodes = [{ id: "a", x: 98, y: 41 }, { id: "b", x: 104, y: 171 }, { id: "c", x: 400, y: 168 }];
  const placed = onGridAll(nodes);
  assert.deepEqual(placed.map((node) => [node.id, node.x, node.y]), [["a", 88, 44], ["b", 88, 176], ["c", 396, 176]]);
  assert.deepEqual(onGridAll(placed), placed, "already on the grid, nothing moves");
  assert.deepEqual(onGridAll([]), []);
});

test("the guides of a node go through the nodes of its column and of its row", () => {
  const nodes = [{ x: 44, y: 44 }, { x: 44, y: 176 }, { x: 308, y: 176 }];
  const [column, row] = guidesOf(nodes, nodes[1]);
  assert.deepEqual(column, { x1: 149, y1: 22, x2: 149, y2: 264 });
  assert.deepEqual(row, { x1: 22, y1: 209, x2: 540, y2: 209 });
  assert.deepEqual(guidesOf(nodes, { x: 1000, y: 1000 }), []);
});
