import { test } from "node:test";
import assert from "node:assert/strict";

import { UndoStack, agentLetter, changedAccounts, consequence, describe, differences, homeShort, linkWarning, originText, otherAgents, projectBadges, reachLetters, rows, sandboxNote, sessionChoice, stateText, summary, waitingSessions } from "./groups-board.js";

// The shape `effective` sends, as kindric-accounts' test of it fixes it.
const item = (kind, name, origin, state = "given") => ({ kind, name, origin, state });

const claude = {
  agent: "claude-code",
  zone: "obby",
  items: [
    item("skill", "graphify", { project: "obby" }),
    item("skill", "rust", { memory: "obby" }),
    item("skill", "luau-style", { project: "obby" }),
    item("skill", "luau-style", { project: "Roblox" }, { shadowed: { project: "obby" } }),
    item("mcp", "studio", { project: "Roblox" }),
    item("mod", "tools", { project: "obby" }),
    item("agent", "tester", "global"),
  ],
  warnings: [],
};

test("each origin and state reads as a few words", () => {
  assert.equal(originText({ project: "obby" }), "project obby");
  assert.equal(originText({ memory: "obby" }), "memory obby");
  assert.equal(originText("global"), "all sessions");
  assert.equal(stateText({ shadowed: { project: "obby" } }).text, "covered by project obby");
  assert.deepEqual(stateText("given"), { text: "yes", tone: "given" });
  assert.deepEqual(stateText({ shadowed: { project: "obby" } }), { text: "covered by project obby", tone: "covered" });
  assert.deepEqual(stateText("needs-trust"), { text: "only if the folder is trusted in Codex", tone: "trust" });
  assert.deepEqual(stateText({ blocked: "sse" }), { text: "no: sse", tone: "blocked" });
  assert.equal(agentLetter("codex"), "X");
  assert.equal(agentLetter("opencode"), "O");
});

test("rows come skills first, then servers, agents and mods, in the order kindric gives them", () => {
  assert.deepEqual(
    rows(claude).map((row) => `${row.kind} ${row.name}`),
    ["skill graphify", "skill rust", "skill luau-style", "skill luau-style", "mcp studio", "agent tester", "mod tools"],
  );
  assert.deepEqual(rows({ agent: "codex", zone: null, items: [], warnings: [] }), []);
});

test("the summary names the zone and the projects the deepest first", () => {
  assert.deepEqual(summary(claude), { zone: "obby", projects: ["obby", "Roblox"] });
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
  assert.deepEqual(found.missing.map((row) => `${row.kind} ${row.name}`), ["skill graphify", "skill rust", "mod tools", "agent tester"]);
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

test("the sandbox says when it acts, and on Windows what it does not hold", () => {
  assert.match(sandboxNote(false, false), /does not limit/);
  assert.match(sandboxNote(true, false), /next new session for Claude Code and Codex, at once for OpenCode/);
  assert.match(sandboxNote(true, true), /shell commands are not held, nor are Codex and OpenCode/);
});

const groupsOf = (...groups) => ({ groups: groups.map(([name, closed, members]) => ({ name, closed, members })) });

test("a new group says what it does to the accounts picked, open or closed", () => {
  assert.equal(consequence(false, ["lystriq", "louiscod"]), "open: lystriq and louiscod would keep the groups they are in.");
  assert.equal(consequence(true, ["a", "b", "c"]), "closed: a, b and c would leave every other group, all included, and be kept apart from the other accounts.");
  assert.equal(consequence(true, ["pro"]), "closed: pro would leave every other group, all included, and be kept apart from the other accounts.");
});

test("the accounts changed are those whose groups differ, closing a group counting for its members", () => {
  const before = groupsOf(["all", false, ["me", "pro", "joe"]], ["work", false, ["pro"]]);
  assert.deepEqual(changedAccounts(before, groupsOf(["all", false, ["me", "joe"]], ["work", false, ["pro"]])), ["pro"]);
  assert.deepEqual(changedAccounts(before, groupsOf(["all", false, ["me", "pro", "joe"]], ["work", true, ["pro"]])), ["pro"]);
  assert.deepEqual(changedAccounts(before, groupsOf(["all", false, ["me", "pro", "joe"]], ["work", false, ["pro"]], ["new", false, []])), []);
  assert.deepEqual(changedAccounts(before, groupsOf(["all", false, ["me", "pro", "joe"]], ["work", false, ["pro"]], ["duo", true, ["joe", "me"]])), ["joe", "me"]);
});

test("only the accounts changed that have open sessions are named, with how many", () => {
  const sessions = [{ account: "louis" }, { account: "louis" }, { account: "pro" }];
  assert.deepEqual(waitingSessions(["joe", "louis", "pro"], sessions), [{ account: "louis", count: 2 }, { account: "pro", count: 1 }]);
  assert.deepEqual(waitingSessions(["joe"], sessions), []);
});

test("each change reads as a sentence", () => {
  assert.equal(describe({ action: "move", account: "pro", from: "pro", to: "all" }), "pro moved from pro to all");
  assert.equal(describe({ action: "also-add", account: "joe", to: "all" }), "joe also added to all");
  assert.equal(describe({ action: "create", name: "perso", closed: false, members: ["lystriq", "louiscod"] }), "group perso created, open, with lystriq and louiscod");
  assert.equal(describe({ action: "set-closed", name: "work", closed: true }), "group work closed");
});

test("undo takes the last change first, gives a refused one back, and forgets beyond its limit", () => {
  const stack = new UndoStack(2);
  stack.push("a");
  stack.push("b");
  stack.push("c");
  assert.equal(stack.size, 2);
  assert.equal(stack.pop(), "c");
  stack.restore("c");
  assert.equal(stack.pop(), "c");
  assert.equal(stack.pop(), "b");
  assert.equal(stack.pop(), null);
});

test("an open session reads as its title, then its account and its folder from ~", () => {
  assert.deepEqual(sessionChoice({ title: "todo features list", account: "lystriq", directory: "/home/lystriq/Dev/Proj/kindric" }), { title: "todo features list", detail: "lystriq · ~/Dev/Proj/kindric" });
  assert.equal(homeShort("/home/lystriq"), "~");
  assert.equal(homeShort("/Users/ana/work"), "~/work");
  assert.equal(homeShort("C:\\Users\\ana\\work"), "~\\work");
  assert.equal(homeShort("/tmp/kindric-trust-app"), "/tmp/kindric-trust-app");
  assert.equal(homeShort("/homes/x"), "/homes/x");
});
