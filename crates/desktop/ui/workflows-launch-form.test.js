import { test } from "node:test";
import assert from "node:assert/strict";

import { agentNodes, blueprintChoice, changedCount, firstProject, inputsOf, request, summary } from "./workflows-launch-form.js";

// The blueprint of screen 3: two inputs, two agents (one with its own account), one API request.
const triage = {
  id: "sentry-triage",
  name: "Sentry triage → PR",
  nodes: [
    { id: "start", title: "Start", kind: "start", inputs: [{ name: "sentry_project", description: "Sentry project slug" }, { name: "max_issues" }], schedules: [] },
    { id: "issues", title: "Sentry issues", kind: "api", method: "GET", url: "https://sentry.io" },
    { id: "fix", title: "Fix the top issue", kind: "agent", agent: "claude_code", prompt: "fix" },
    { id: "tests", title: "Run the tests", kind: "command", command: "cargo test" },
    { id: "pr", title: "Open the PR", kind: "agent", agent: "codex", account: "louis", prompt: "pr" },
    { id: "git", title: "Push", kind: "git" },
    { id: "done", title: "Tell me", kind: "notify" },
  ],
  edges: [],
};

test("the summary counts the nodes and says what they do", () => {
  assert.equal(summary(triage), "7 nodes · 2 agents · 1 API request · 1 command · git");
  assert.equal(summary({ nodes: [{ kind: "start" }] }), "1 node");
});

test("the inputs are the Start's, with their description", () => {
  assert.deepEqual(inputsOf(triage), [
    { name: "sentry_project", description: "Sentry project slug" },
    { name: "max_issues", description: "" },
  ]);
  assert.deepEqual(inputsOf({ nodes: [] }), []);
});

test("the agent nodes say their agent and the account the blueprint gives them", () => {
  assert.deepEqual(agentNodes(triage), [
    { id: "fix", title: "Fix the top issue", agent: "Claude Code", account: "" },
    { id: "pr", title: "Open the PR", agent: "Codex", account: "louis" },
  ]);
  assert.equal(blueprintChoice(agentNodes(triage)[0]), "same as launch");
  assert.equal(blueprintChoice(agentNodes(triage)[1]), "louis (the blueprint's)");
});

test("only an account other than the blueprint's counts as changed", () => {
  assert.equal(changedCount(triage, {}), 0);
  assert.equal(changedCount(triage, { fix: "", pr: "louis" }), 0);
  assert.equal(changedCount(triage, { fix: "socials", pr: "louis" }), 1);
});

test("the window starts on the project of the tab in view when it has it", () => {
  assert.equal(firstProject(["/a", "/b"], "/b"), "/b");
  assert.equal(firstProject(["/a", "/b"], "/c"), "/a");
  assert.equal(firstProject([], null), "");
});

test("the request names the blueprint, keeps only the accounts changed and the declared inputs", () => {
  assert.deepEqual(request(triage, "/home/louis/kindric", "", { fix: "socials", pr: "louis" }, { sentry_project: "kindric-desktop", other: "x" }), {
    blueprint: "sentry-triage",
    project: "/home/louis/kindric",
    account: null,
    node_accounts: { fix: "socials" },
    values: { sentry_project: "kindric-desktop", max_issues: "" },
  });
  assert.equal(request(triage, "/p", "louis", {}, {}).account, "louis");
});
