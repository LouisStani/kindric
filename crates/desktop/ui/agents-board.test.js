import { test } from "node:test";
import assert from "node:assert/strict";

import { ROLES, changed, checks, codexReadOnly, folderAgentsIn, folderLine, givesOwnInstead, modAgentsIn, modsLine, inheritedIn, matchesSearch, modelChoices, moveRefusal, placeName, reachLines, reachOf, roleAdds, roleOf, savable, searchText, toolsOf, tryAccount, tryLines, tryNote } from "./agents-board.js";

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

test("an agent of all sessions goes to all three, one of a project needs trust in Codex", () => {
  assert.deepEqual(reachOf(agents[0]), { claude: "given", codex: "given", opencode: "given" });
  assert.deepEqual(reachOf(agents[1]), { claude: "given", codex: "trust", opencode: "given" });
  assert.equal(placeName(null), "all sessions");
});

test("a good draft passes, with the notes on Codex", () => {
  const found = checks(draft({ tools: ["Read"] }), agents, null);
  assert.ok(savable(found));
  assert.deepEqual(found.map((check) => check.tone), ["good", "good", "note", "note"]);
  assert.equal(found[3].text, "Codex: read-only, its sandbox (not tool by tool)");
  assert.equal(checks(draft({ tools: ["Read", "Edit"] }), agents, null)[3].text, "Codex: its tools are not limited (Codex has no such field)");
  assert.equal(codexReadOnly(["Read", "Grep"]), true);
  assert.equal(codexReadOnly(["Read", "Bash(git:*)"]), false, "a command can write");
  assert.equal(codexReadOnly(null), false, "no list: every tool");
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
  const global = checks(draft({ zone: null, tools: ["Read"], others: ["model", "color"] }), agents, null);
  assert.equal(global[2].text, "Codex: read-only, its sandbox (not tool by tool)", "Codex gets them too");
  assert.ok(!global.some((check) => check.text === "Codex reads it only in a project you trust"), "no trust needed in the account's own folder");
  assert.equal(global.at(-1).text, "model, color: kept, for Claude Code only");
});

test("a draft is changed once it differs from the agent it was read from", () => {
  assert.ok(!changed({ ...agents[1] }, agents[1]));
  assert.ok(changed({ ...agents[1], instructions: "new" }, agents[1]));
  assert.ok(!changed({ name: "", zone: null, description: "", tools: ["Read"], instructions: "" }, null), "a new one left empty");
  assert.ok(changed({ name: "x", zone: null, description: "", tools: ["Read"], instructions: "" }, null));
});

test("the model: the session's by default, the aliases, and a model written by hand kept", () => {
  assert.deepEqual(modelChoices(null).map((choice) => choice.value), [null, "sonnet", "opus", "haiku", "fable"]);
  assert.equal(modelChoices(null)[0].label, "same as the session");
  assert.deepEqual(modelChoices("claude-opus-5-5").at(-1), { value: "claude-opus-5-5", label: "claude-opus-5-5 (as written)" });
  assert.equal(modelChoices("opus").length, 5, "an alias is not listed twice");
  const agent = { name: "rev", zone: "api", description: "Reviews a diff for bugs.", tools: null, model: null, instructions: "" };
  assert.equal(changed({ ...agent }, agent), false);
  assert.equal(changed({ ...agent, model: "haiku" }, agent), true);
  assert.equal(changed({ ...agent, model: undefined }, agent), false, "no model either way");
  const notes = (draft) => checks(draft, [], null).map((check) => check.text).filter((text) => text.startsWith("model"));
  assert.deepEqual(notes({ ...agent, model: "haiku" }), ["model haiku: Claude Code only, Codex and OpenCode keep their own"]);
  assert.deepEqual(notes({ ...agent, zone: null, model: "haiku" }), ["model haiku: Claude Code only, Codex and OpenCode keep their own"], "all sessions go to them too");
  assert.deepEqual(notes(agent), []);
});

test("a try says, request by request, whether the agent written gets it", () => {
  const result = { expected: "project:reviewer", account: "louis", costUsd: 0.00983, choices: [
    { request: "review my commit", agent: "project:reviewer" },
    { request: "is it right?", agent: null },
    { request: "find the file", agent: "Explore" },
  ] };
  assert.deepEqual(tryLines(result).map((line) => line.tone), ["good", "bad", "bad"]);
  assert.equal(tryLines(result)[1].text, "« is it right? » → none: the session does it itself · say it in the description");
  assert.equal(tryNote(result), "3 requests · haiku on louis · 0.0098 $ · a signal, not a proof");
  assert.equal(tryNote({ ...result, choices: [result.choices[0]], costUsd: null }), "1 request · haiku on louis · a signal, not a proof");
});

test("a try runs on the open Claude Code account that used the least of its five hours", () => {
  const accounts = [
    { name: "pro", agent: "claude-code", isolated: true },
    { name: "louis", agent: "claude-code", isolated: false },
    { name: "lystriq", agent: "claude-code", isolated: false },
    { name: "cx", agent: "codex", isolated: false },
  ];
  assert.equal(tryAccount(accounts, [{ name: "louis", five_hour: 40 }, { name: "lystriq", five_hour: 12 }, { name: "pro", five_hour: 0 }]), "lystriq");
  assert.equal(tryAccount(accounts, []), "louis", "without figures, the first open one");
  assert.equal(tryAccount([accounts[0], accounts[3]], []), null);
});

test("a project gets the agents of all sessions it does not give its own of", () => {
  const agents = [
    { name: "reviewer", zone: null },
    { name: "explainer", zone: null },
    { name: "reviewer", zone: "api" },
    { name: "tester", zone: "web" },
  ];
  assert.deepEqual(inheritedIn(agents, "api").map((agent) => agent.name), ["explainer"]);
  assert.deepEqual(inheritedIn(agents, "web").map((agent) => agent.name), ["reviewer", "explainer"]);
  assert.deepEqual(givesOwnInstead(agents[0], agents), ["api"]);
  assert.deepEqual(givesOwnInstead(agents[1], agents), []);
  assert.deepEqual(givesOwnInstead(agents[2], agents), [], "only an agent of all sessions is replaced");
});

test("an agent moves to a place where its name is free", () => {
  const agents = [
    { name: "reviewer", zone: null },
    { name: "reviewer", zone: "api" },
    { name: "tester", zone: "web" },
  ];
  assert.equal(moveRefusal(agents[2], "api", agents), null);
  assert.equal(moveRefusal(agents[2], null, agents), null);
  assert.equal(moveRefusal(agents[0], "api", agents), "api already has an agent named reviewer");
  assert.equal(moveRefusal(agents[1], null, agents), "all sessions already has an agent named reviewer");
  assert.equal(moveRefusal(agents[2], "web", agents), "tester is already in web");
});

test("who gets an agent, in words, with the tone of each letter", () => {
  assert.deepEqual(reachLines(null).map((line) => line.tone), ["given", "given", "given"]);
  assert.deepEqual(reachLines(null).map((line) => line.tone), Object.values(reachOf({ zone: null })), "the same as the letters");
  assert.deepEqual(reachLines("api").map((line) => line.tone), ["given", "trust", "given"]);
  assert.deepEqual(reachLines("api")[1], { tone: "trust", agent: "Codex", text: "sessions started in a folder of api, once Codex trusts the folder" });
  assert.deepEqual(reachLines("api").map((line) => line.tone), Object.values(reachOf({ zone: "api" })), "the same as the letters");
});

test("the search finds an agent by its name, place and description", () => {
  assert.ok(searchText(agents[0]).includes("all sessions"));
  assert.ok(searchText(agents[1]).includes("reviews a diff"));
});

test("an agent matches a search when it has every word of it, in any order and case", () => {
  assert.ok(matchesSearch(agents[1], ""));
  assert.ok(matchesSearch(agents[1], "  Diff REVIEWER "));
  assert.ok(!matchesSearch(agents[1], "reviewer beginner"));
});

test("an agent in a folder goes to its tool only, and the mods' agents are named with their mod", () => {
  const found = [
    { name: "worker", description: "Codes", zone: "Pro", source: { folder: { tool: "claude" } }, path: "/home/me/Pro/.claude/agents/worker.md" },
    { name: "scout", description: "Looks", zone: "Pro", source: { folder: { tool: "codex" } }, path: "/home/me/Pro/.codex/agents/scout.toml" },
    { name: "linter", description: "Lints", zone: "Pro", source: { mod: { name: "lint" } }, path: "/x/lint/agents/linter.md" },
    { name: "helper", description: "Helps", zone: null, source: { mod: { name: "kit" } }, path: "/x/kit/agents/helper.md" },
  ];
  assert.deepEqual(folderAgentsIn(found, "Pro").map((agent) => agent.name), ["worker", "scout"]);
  assert.deepEqual(folderAgentsIn(found, null), []);
  assert.deepEqual(modAgentsIn(found, null).map((agent) => agent.name), ["helper"]);
  assert.equal(folderLine(found[0], (path) => path.replace("/home/me", "~")), "~/Pro/.claude/agents · only Claude Code gets it");
  assert.equal(folderLine(found[1]), "/home/me/Pro/.codex/agents · only Codex gets it");
  assert.equal(modsLine(modAgentsIn(found, "Pro")), "also from mods: linter (lint)");
  assert.equal(modsLine([]), "");
});

test("a role says what it adds to the one before it", () => {
  assert.deepEqual(ROLES.map((role) => roleAdds(role.id, null)), ["Read, Grep, Glob", "+ Edit, Write", "+ Bash"]);
  assert.equal(roleAdds("all", null), "and MCP servers");
  assert.equal(roleAdds("custom", ["Read", "WebFetch"]), "Read, WebFetch");
});
