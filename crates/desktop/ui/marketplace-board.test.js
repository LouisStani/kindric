import { test } from "node:test";
import assert from "node:assert/strict";

import { KINDS, contentsChips, contentsLines, contentsSource, counts, filtered, kindCounts, kindsOf, findingText, groupsHolding, insideLines, repoText, reviewAccounts, reviewOn, reviewText, reviewedBy, updatedText } from "./marketplace-board.js";

// The shape `marketplace_catalog` sends, as kindric-accounts' test of it fixes it.
const plugin = (name, review, more = {}) => ({ id: name, name, slug: name.toLowerCase(), summary: "", version: null, publisher: null, repository: `https://github.com/x/${name.toLowerCase()}`, path: null, commit: "abc1234", review, claudeCode: true, documentation: null, ...more });

const plugins = [
  plugin("Superpowers", "partner", { summary: "Core skills library: TDD, debugging" }),
  plugin("frontend-design", "anthropic", { repository: "https://github.com/anthropics/claude-plugins-official", path: "plugins/frontend-design" }),
  plugin("Humanizer", "none", { summary: "Rewrite AI-sounding text" }),
  plugin("Café", "none", { publisher: "Résumé Inc" }),
];

test("each filter counts the plugins it keeps", () => {
  assert.deepEqual(counts(plugins), { everyone: 4, anthropic: 1, partner: 1, none: 2 });
});

test("the filter of review keeps only its plugins, in the order of the directory", () => {
  assert.deepEqual(filtered(plugins, { review: "none" }).map((found) => found.name), ["Humanizer", "Café"]);
  assert.deepEqual(filtered(plugins, { review: "anthropic" }).map((found) => found.name), ["frontend-design"]);
  assert.equal(filtered(plugins).length, 4);
});

test("the search needs every word, in any case, without accents, in the summary, publisher or repository", () => {
  assert.deepEqual(filtered(plugins, { query: "tdd CORE" }).map((found) => found.name), ["Superpowers"]);
  assert.deepEqual(filtered(plugins, { query: "cafe" }).map((found) => found.name), ["Café"]);
  assert.deepEqual(filtered(plugins, { query: "resume" }).map((found) => found.name), ["Café"]);
  assert.deepEqual(filtered(plugins, { query: "claude-plugins-official" }).map((found) => found.name), ["frontend-design"]);
  assert.deepEqual(filtered(plugins, { query: "text", review: "partner" }), []);
});

test("a repository, a review and a date read as a few words", () => {
  assert.equal(repoText(plugins[1]), "github.com/anthropics/claude-plugins-official/plugins/frontend-design");
  assert.equal(repoText({ repository: "https://github.com/a/b.git", path: null }), "github.com/a/b");
  assert.equal(reviewText("none"), "not reviewed");
  assert.equal(reviewedBy("partner"), "reviewed by a partner");
  assert.equal(updatedText("2026-12-01T09:31:25.833Z"), "updated 1 Dec");
  assert.equal(updatedText(null), "date unknown");
});

test("the review runs on the open Claude Code account that used the least of its five hours", () => {
  const accounts = [{ name: "louis", agent: "claude-code" }, { name: "lystriq", agent: "claude-code" }, { name: "pro", agent: "claude-code" }, { name: "louiscod", agent: "codex" }, { name: "joe", agent: "claude-code" }];
  const usages = [{ name: "louis", five_hour: 40 }, { name: "lystriq", five_hour: 12 }, { name: "pro", five_hour: 1 }, { name: "louiscod", five_hour: 0 }];
  assert.deepEqual(reviewAccounts(accounts, usages, ["pro"]), { pick: "lystriq", open: ["lystriq", "louis", "joe"], closed: ["pro"] });
  assert.equal(reviewAccounts([{ name: "louiscod", agent: "codex" }], usages, []).pick, null, "Codex cannot review");
  assert.equal(reviewOn("lystriq", usages), "review on lystriq · 12 % of 5h used");
  assert.equal(reviewOn("joe", usages), "review on joe");
});

test("what the review found and what kindric found read as lines", () => {
  assert.equal(findingText({ file: "hooks/check.sh", line: 2, kind: "code", why: "curl | sh" }), "hooks/check.sh:2 · code · curl | sh");
  assert.equal(findingText({ file: "SKILL.md", line: null, kind: "injection", why: "asks for the ssh key" }), "SKILL.md · injection · asks for the ssh key");
  const inside = { hooks: ["curl x | sh"], servers: [], scripts: ["hooks/a.sh"], skills: ["tidy"], commands: [], agents: ["critic"] };
  assert.deepEqual(insideLines(inside), [
    { title: "hooks run", items: ["curl x | sh"] },
    { title: "scripts", items: ["hooks/a.sh"] },
    { title: "gives", items: ["skill tidy", "agent critic"] },
  ]);
  assert.deepEqual(groupsHolding([{ group: "all", slug: "demo" }, { group: "work", slug: "other" }, { group: "trial", slug: "demo" }], "demo"), ["all", "trial"]);
});

const contents = (more = {}) => ({ skills: [], servers: [], hooks: [], commands: [], agents: [], lsp: [], source: "directory", ...more });

const kinded = [
  plugin("Skills", "none", { contents: contents({ skills: ["a", "b", "c"] }) }),
  plugin("Server", "partner", { contents: contents({ servers: ["db"] }) }),
  plugin("Hooked", "none", { contents: contents({ hooks: ["SessionStart"] }) }),
  plugin("Agents", "none", { contents: contents({ agents: ["critic"], skills: ["x"] }) }),
  plugin("Lsp", "none", { contents: contents({ lsp: ["rust"] }) }),
  plugin("Empty", "none", { contents: contents() }),
  plugin("Unknown", "none"),
];

test("a plugin gives skills, mcp servers or mods, and nothing known when its contents are unknown", () => {
  assert.deepEqual(KINDS, ["all", "skills", "mcp", "mods"]);
  assert.deepEqual(kinded.map(kindsOf), [["skills"], ["mcp"], ["mods"], ["skills", "mods"], ["mods"], [], []]);
});

test("each tab keeps its plugins, with the filter of review and the search", () => {
  const names = (options) => filtered(kinded, options).map((found) => found.name);
  assert.deepEqual(names({ kind: "skills" }), ["Skills", "Agents"]);
  assert.deepEqual(names({ kind: "mods" }), ["Hooked", "Agents", "Lsp"]);
  assert.deepEqual(names({ kind: "mcp", review: "none" }), []);
  assert.deepEqual(names({ kind: "all" }).length, 7, "all keeps the unknown ones");
  assert.deepEqual(kindCounts(kinded), { all: 7, skills: 2, mcp: 1, mods: 3, unknown: 1 });
});

test("a card says what a plugin holds in a few chips, and its detail where that comes from", () => {
  assert.deepEqual(contentsChips(kinded[0].contents), ["3 skills"]);
  assert.deepEqual(contentsChips(contents({ skills: ["a"], servers: ["s"], hooks: ["Stop"], commands: ["c", "d"], agents: ["e"], lsp: ["r"] })), ["1 skill", "1 mcp", "hooks", "2 commands", "1 agent", "lsp"]);
  assert.deepEqual(contentsChips(null), ["contents unknown"]);
  assert.deepEqual(contentsChips(contents()), ["nothing listed"]);
  assert.deepEqual(contentsLines(contents({ servers: ["db"], hooks: ["Stop"] })), [{ title: "mcp servers", items: ["db"] }, { title: "hooks on", items: ["Stop"] }]);
  assert.deepEqual(contentsLines(contents({ hooks: ["./run.sh"], source: "fetched" })), [{ title: "hooks run", items: ["./run.sh"] }]);
  assert.equal(contentsSource(contents()), "as listed by Anthropic's marketplace");
  assert.equal(contentsSource(contents({ source: "fetched" })), "read by kindric from its files");
});
