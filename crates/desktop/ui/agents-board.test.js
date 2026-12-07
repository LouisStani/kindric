import { test } from "node:test";
import assert from "node:assert/strict";

import { ROLES, changed, checks, placeName, reachOf, roleOf, savable, searchText, toolsOf } from "./agents-board.js";

const agents = [
  { name: "explainer", file: "explainer", zone: null, description: "Explains code to a beginner, one idea at a time.", tools: null, others: [], instructions: "" },
  { name: "reviewer", file: "reviewer", zone: "kindric", description: "Reviews a diff for bugs. Use when asked to review code.", tools: ["Read", "Grep", "Glob"], others: ["model"], instructions: "" },
];

const draft = (more) => ({ name: "tester", zone: "kindric", description: "Runs the tests after a change and reports the failures.", tools: null, others: [], ...more });

test("a role is read back from its tools, and gives them back", () => {
  assert.equal(roleOf(null), "all");
  assert.equal(roleOf(["Glob", "Read", "Grep"]), "read");
  assert.equal(roleOf(["Read", "Bash"]), "custom");
  assert.deepEqual(toolsOf("run", null), ROLES[2].tools);
  assert.equal(toolsOf("all", ["x"]), null);
  assert.deepEqual(toolsOf("custom", ["Read", "Bash"]), ["Read", "Bash"]);
});

test("an agent of all sessions goes to Claude Code only, one of a project needs trust in Codex", () => {
  assert.deepEqual(reachOf(agents[0]), { claude: "given", codex: "none", opencode: "none" });
  assert.deepEqual(reachOf(agents[1]), { claude: "given", codex: "trust", opencode: "given" });
  assert.equal(placeName(null), "all sessions");
});

test("a good draft passes, with the notes on Codex", () => {
  const found = checks(draft({ tools: ["Read"] }), agents, null);
  assert.ok(savable(found));
  assert.deepEqual(found.map((check) => check.tone), ["good", "good", "note", "note"]);
  assert.equal(found[3].text, "Codex: its tools are not limited (Codex has no such field)");
});

test("a bad or taken name and a missing description stop the saving, a short one is a note", () => {
  assert.equal(checks(draft({ name: "../x" }), agents, null)[0].tone, "bad");
  assert.equal(checks(draft({ name: "reviewer" }), agents, null)[0].text, "kindric already has an agent named reviewer");
  assert.equal(checks(draft({ name: "reviewer" }), agents, { file: "reviewer", zone: "kindric" })[0].tone, "good", "itself, being changed");
  assert.equal(checks(draft({ description: "" }), agents, null)[1].text, "no description: a session cannot tell when to call it");
  assert.equal(checks(draft({ description: "tests" }), agents, null)[1].tone, "note");
  assert.ok(savable(checks(draft({ description: "tests" }), agents, null)), "Rust takes any description that is not empty");
  assert.ok(!savable(checks(draft({ description: "" }), agents, null)));
});

test("a name shared between all sessions and a project says which one a session gets", () => {
  assert.equal(checks(draft({ name: "explainer" }), agents, null)[0].text, "all sessions have an agent named explainer: in kindric, this one is given instead");
  assert.equal(checks(draft({ name: "reviewer", zone: null }), agents, null)[0].text, "kindric has its own reviewer, given there instead");
  const global = checks(draft({ zone: null, others: ["model", "color"] }), agents, null);
  assert.equal(global[2].text, "Codex and OpenCode do not get the agents of all sessions");
  assert.equal(global.at(-1).text, "model, color: kept, for Claude Code only");
});

test("a draft is changed once it differs from the agent it was read from", () => {
  assert.ok(!changed({ ...agents[1] }, agents[1]));
  assert.ok(changed({ ...agents[1], instructions: "new" }, agents[1]));
  assert.ok(!changed({ name: "", zone: null, description: "", tools: ["Read"], instructions: "" }, null), "a new one left empty");
  assert.ok(changed({ name: "x", zone: null, description: "", tools: ["Read"], instructions: "" }, null));
});

test("the search finds an agent by its name, place and description", () => {
  assert.ok(searchText(agents[0]).includes("all sessions"));
  assert.ok(searchText(agents[1]).includes("reviews a diff"));
});
