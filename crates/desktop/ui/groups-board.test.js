import { test } from "node:test";
import assert from "node:assert/strict";

import { agentLetter, differences, linkWarning, originText, otherAgents, projectBadges, reachLetters, rows, stateText, summary } from "./groups-board.js";

// The shape `effective` sends, as kindric-accounts' test of it fixes it.
const item = (kind, name, origin, state = "given") => ({ kind, name, origin, state });

const claude = {
  agent: "claude-code",
  zone: "obby",
  items: [
    item("mod", "theme", { group: "all" }),
    item("skill", "graphify", { group: "all" }),
    item("mcp", "db", { neighbor: "lystriq" }),
    item("skill", "rust", { memory: "obby" }),
    item("skill", "luau-style", { project: "obby" }),
    item("skill", "luau-style", { project: "Roblox" }, { shadowed: { project: "obby" } }),
    item("mcp", "studio", { project: "Roblox" }),
    item("mod", "tools", { project: "obby" }),
  ],
  warnings: [],
};

test("each origin and state reads as a few words", () => {
  assert.equal(originText({ group: "all" }), "group all");
  assert.equal(originText({ neighbor: "lystriq" }), "shared by lystriq");
  assert.equal(originText({ memory: "obby" }), "memory obby");
  assert.deepEqual(stateText("given"), { text: "yes", tone: "given" });
  assert.deepEqual(stateText({ shadowed: { project: "obby" } }), { text: "covered by project obby", tone: "covered" });
  assert.deepEqual(stateText("needs-trust"), { text: "only if the folder is trusted in Codex", tone: "trust" });
  assert.deepEqual(stateText({ blocked: "sse" }), { text: "no: sse", tone: "blocked" });
  assert.equal(agentLetter("codex"), "X");
  assert.equal(agentLetter("opencode"), "O");
});

test("rows come skills first, then servers, then mods, in the order kindric gives them", () => {
  assert.deepEqual(
    rows(claude).map((row) => `${row.kind} ${row.name}`),
    ["skill graphify", "skill rust", "skill luau-style", "skill luau-style", "mcp db", "mcp studio", "mod theme", "mod tools"],
  );
  assert.deepEqual(rows({ agent: "codex", zone: null, items: [], warnings: [] }), []);
});

test("the summary names the zone, the projects the deepest first and the groups", () => {
  assert.deepEqual(summary(claude), { zone: "obby", projects: ["obby", "Roblox"], groups: ["all"] });
});

test("another agent shows what it does not get, and what it has not at all", () => {
  const codex = {
    agent: "codex",
    zone: "obby",
    items: [
      item("skill", "luau-style", { project: "obby" }),
      item("mcp", "studio", { project: "Roblox" }, "needs-trust"),
      item("mcp", "old", { project: "Roblox" }, { blocked: "type sse is not one Codex runs" }),
    ],
    warnings: [],
  };
  const found = differences(claude, codex);
  assert.deepEqual(found.notGiven.map((row) => row.name), ["studio", "old"]);
  assert.deepEqual(found.missing.map((row) => `${row.kind} ${row.name}`), ["mod theme", "skill graphify", "mcp db", "skill rust", "mod tools"]);
  assert.deepEqual(differences(claude, claude), { notGiven: [], missing: [] });
});

test("the other agents are the first account of each one", () => {
  const accounts = [
    { name: "default", agent: "claude-code" },
    { name: "louis", agent: "claude-code" },
    { name: "louiscod", agent: "codex" },
    { name: "cx", agent: "codex" },
    { name: "oc", agent: "opencode" },
  ];
  assert.deepEqual(otherAgents(accounts, "claude-code").map((account) => account.name), ["louiscod", "oc"]);
  assert.deepEqual(otherAgents(accounts, "codex").map((account) => account.name), ["default", "oc"]);
});

test("a project's item shows a letter per agent with an account, and its tone", () => {
  const letters = reachLetters({ claude: "given", codex: "needs-trust", opencode: null });
  assert.deepEqual(letters.map((entry) => `${entry.letter} ${entry.tone}`), ["C given", "X trust"]);
  const blocked = reachLetters({ claude: "given", codex: { blocked: "a project gives no mod to this agent" }, opencode: { blocked: "x" } });
  assert.deepEqual(blocked.map((entry) => entry.tone), ["given", "no", "no"]);
  assert.equal(blocked[1].text, "no: a project gives no mod to this agent");
});

test("a project tells the project it is in, whom it is for, and why it is not linked", () => {
  const project = {
    zone: "Pro",
    folders: ["~/Pro"],
    parent: null,
    accounts: ["pro"],
    items: [{ kind: "mcp", name: "jira", covers: null, reach: { claude: "given", codex: { blocked: "the zone is not for louiscod, which would read it" }, opencode: null } }],
    warnings: [],
  };
  assert.deepEqual(projectBadges(project), [{ kind: "reserved", text: "pro only" }]);
  assert.deepEqual(projectBadges({ ...project, parent: "Roblox", accounts: [] }), [{ kind: "parent", text: "+ Roblox" }]);
  assert.equal(linkWarning(project), "Not linked for Codex and OpenCode: the zone is not for louiscod, which would read it.");
  assert.equal(linkWarning({ ...project, items: [] }), null);
});
