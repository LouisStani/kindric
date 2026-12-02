import { test } from "node:test";
import assert from "node:assert/strict";

import { counts, filtered, repoText, reviewText, reviewedBy, updatedText } from "./marketplace-board.js";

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
