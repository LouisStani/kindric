import { test } from "node:test";
import assert from "node:assert/strict";

import { KINDS, addable, addedAsInstalled, answerLines, busy, changedText, needsSignIn, commandText, namespaceText, registryKind, registryWay, settingLines, patternLines, contentsChips, contentsLines, contentsSource, counts, filtered, kindCounts, kindsOf, findingText, choiceNote, insideFolder, insideLines, matchingChoices, placeName, projectChoices, projectsHolding, repoText, reviewAccounts, reviewOn, reviewText, reviewedBy, updatedText } from "./marketplace-board.js";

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
  assert.deepEqual(projectsHolding([{ zone: "kindric", slug: "demo" }, { zone: "Roblox", slug: "other" }, { zone: "app", slug: "demo" }], "demo"), ["kindric", "app"]);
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

test("a session is in a project's folder when its directory is that folder or below it", () => {
  assert.equal(insideFolder("/home/me/Dev/Proj/kindric", "~/Dev/Proj/kindric"), true);
  assert.equal(insideFolder("/home/me/Dev/Proj/kindric/crates", "~/Dev/Proj/kindric/"), true);
  assert.equal(insideFolder("/home/me/Dev/Proj/kindric-kinds", "~/Dev/Proj/kindric"), false, "a sibling with a longer name is not inside");
  assert.equal(insideFolder("C:\\Users\\me\\Dev\\game", "~\\Dev\\game"), true);
  assert.equal(insideFolder("/srv/app", "/srv/app"), true);
});

test("the list of projects puts those holding it first, then those with a folder, open sessions first, then those without a folder", () => {
  const projects = [
    { zone: "suivi42", folders: [], accounts: [] },
    { zone: "Roblox", folders: ["~/Dev/Roblox"], accounts: [] },
    { zone: "Pro", folders: ["~/Dev/Pro"], accounts: ["pro"] },
    { zone: "kindric", folders: ["~/Dev/Proj/kindric"], accounts: [] },
    { zone: "app", folders: ["~/Dev/app"], accounts: [] },
  ];
  const sessions = [{ directory: "/home/me/Dev/Proj/kindric" }, { directory: "/home/me/Dev/Proj/kindric/ui" }, { directory: "/home/me/Dev/Roblox/game" }];
  const choices = projectChoices(projects, { installed: [{ zone: "app", slug: "demo" }, { zone: "Roblox", slug: "other" }], slug: "demo", sessions });
  assert.deepEqual(choices.map((choice) => choice.zone), ["app", "kindric", "Roblox", "Pro", "suivi42"]);
  assert.deepEqual(choices.map((choice) => [choice.holds, choice.open]), [[true, 0], [false, 2], [false, 1], [false, 0], [false, 0]]);
  assert.equal(choiceNote(choices[1]), "2 open sessions · ~/Dev/Proj/kindric");
  assert.equal(choiceNote(choices[3]), "pro only · ~/Dev/Pro");
  assert.equal(choiceNote(choices[4]), "no folder: gives nothing");
  assert.deepEqual(matchingChoices(choices, "ROB").map((choice) => choice.zone), ["Roblox"]);
  assert.equal(matchingChoices(choices, "").length, 5);
});

test("a plugin or a server can go to all sessions, first of the list until it holds it", () => {
  const projects = [
    { zone: "kindric", folders: ["~/Dev/Proj/kindric"], accounts: [] },
    { zone: "app", folders: ["~/Dev/app"], accounts: [] },
  ];
  const sessions = [{ directory: "/home/me/Dev/Proj/kindric" }, { directory: "/home/me/elsewhere" }];
  const choices = projectChoices(projects, { installed: [{ zone: "app", slug: "demo" }], slug: "demo", sessions, global: true });
  assert.deepEqual(choices.map((choice) => choice.zone), ["app", null, "kindric"]);
  assert.equal(placeName(choices[1].zone), "all sessions");
  assert.equal(choiceNote(choices[1]), "every Claude Code session, any account, any folder · 2 open sessions");
  assert.equal(choiceNote(choices[1], { server: true }), "every session of Claude Code, Codex and OpenCode, any account, any folder · 2 open sessions");
  assert.deepEqual(matchingChoices(choices, "ALL").map((choice) => choice.zone), [null]);
  const holding = projectChoices(projects, { installed: [{ zone: null, slug: "demo" }], slug: "demo", sessions, global: true });
  assert.deepEqual(holding.map((choice) => [choice.zone, choice.holds]), [[null, true], ["kindric", false], ["app", false]]);
  assert.deepEqual(projectsHolding([{ zone: null, slug: "demo" }], "demo"), [null]);
  assert.ok(projectChoices(projects, { installed: [], slug: "demo", sessions }).every((choice) => choice.zone !== null), "without global, projects only");
});

test("what the pattern reader found reads blocking first", () => {
  const patterns = [
    { file: "lib/a.js", rule: "raw-ip-call", severity: "medium", snippet: "" },
    { file: "hooks (commands run by Claude Code)", rule: "download-and-run", severity: "high", snippet: "" },
  ];
  assert.deepEqual(patternLines(patterns), [
    { blocking: true, text: "download-and-run · hooks (commands run by Claude Code)" },
    { blocking: false, text: "raw-ip-call · lib/a.js" },
  ]);
  assert.deepEqual(patternLines(undefined), []);
});

// The shape `registry_search` sends, as kindric-core's tests of `registry` fix it.
const setting = (name, more = {}) => ({ name, description: null, required: false, secret: false, value: null, ...more });
const server = (name, kind, more = {}) => ({ name, title: null, description: "", version: "1.0.0", website: null, repository: null, namespace: name.startsWith("io.github.") ? "github" : "domain", kind, remotes: [], packages: [], publishedAt: null, ...more });
const remote = (url, more = {}) => ({ transport: "streamable-http", url, headers: [], variables: [], ...more });
const pkg = (registry, identifier, more = {}) => ({ registry, identifier, version: "0.2.0", transport: "stdio", arguments: [], env: [], ...more });

test("a server of the registry reads as its kind, the owner the registry checked and what kindric would run", () => {
  const weather = server("ai.example/weather", "remote", { remotes: [remote("https://example.ai/mcp")] });
  const notes = server("io.github.someone/notes", "npm", {
    packages: [pkg("oci", "docker.io/someone/notes"), pkg("npm", "@someone/notes", { arguments: [{ text: "serve", complete: true }, { text: "--port 8080", complete: true }] })],
  });
  const tool = server("io.github.someone/tool", "pypi", { packages: [pkg("pypi", "some-tool")] });
  const image = server("com.example/image", "other", { packages: [pkg("oci", "ghcr.io/example/image")] });
  assert.deepEqual([weather, notes, tool, image].map(registryKind), ["remote", "npm", "pypi", "oci"]);
  assert.equal(registryKind(server("com.example/empty", "other")), "nothing to run");
  assert.equal(namespaceText(weather), "domain example.ai");
  assert.equal(namespaceText(notes), "GitHub account someone");
  assert.equal(commandText(weather), "https://example.ai/mcp");
  assert.equal(commandText(notes), "@someone/notes@0.2.0 serve --port 8080", "the npm package, not the image listed first");
  assert.equal(commandText(tool), "some-tool==0.2.0");
  assert.equal(registryWay(server("com.example/empty", "other")), null);
});

test("a server kindric cannot add says why", () => {
  const why = (entry) => addable(entry).why;
  assert.deepEqual(addable(server("ai.example/open", "remote", { remotes: [remote("https://example.ai/mcp", { headers: [setting("X-Trace")] })] })), { ok: true, why: "" });
  assert.equal(why(server("ai.example/key", "remote", { remotes: [remote("https://example.ai/mcp", { headers: [setting("Authorization", { required: true, secret: true })] })] })), "needs sign-in: it asks for the header Authorization");
  assert.equal(addable(server("ai.example/fixed", "remote", { remotes: [remote("https://example.ai/mcp", { headers: [setting("X-Client", { required: true, value: "kindric" })] })] })).ok, true, "a header with its value is sent as it is");
  assert.equal(why(server("ai.example/bearer", "remote", { remotes: [remote("https://example.ai/mcp", { headers: [setting("Authorization", { required: true, value: "Bearer {api_key}" })] })] })), "needs sign-in: it asks for the header Authorization", "a value with a part to fill is no value");
  assert.equal(why(server("ai.example/region", "remote", { remotes: [remote("https://{region}.example.ai/mcp")] })), "its address has parts to fill");
  assert.equal(why(server("ai.example/plain", "remote", { remotes: [remote("http://example.ai/mcp")] })), "its address is not https");
  assert.equal(why(server("ai.example/old", "remote", { remotes: [remote("https://example.ai/sse", { transport: "sse" })] })), "it only speaks the old SSE transport, which kindric does not read");
  const both = server("com.notion/mcp", "remote", { remotes: [remote("https://n.example/sse", { transport: "sse" }), remote("https://n.example/mcp")] });
  assert.deepEqual([addable(both).ok, commandText(both)], [true, "https://n.example/mcp"], "the streamable address is the one read, whatever its place");
  assert.equal(why(server("com.example/image", "other", { packages: [pkg("oci", "ghcr.io/example/image")] })), "oci packages are not supported");
  assert.equal(why(server("com.example/empty", "other")), "it lists no way to run it");
  assert.equal(why(server("com.example/web", "npm", { packages: [pkg("npm", "web", { transport: "streamable-http" })] })), "the package runs its own web server");
  assert.equal(why(server("com.example/loose", "npm", { packages: [pkg("npm", "loose", { version: null })] })), "no version given: nothing to pin");
  assert.equal(why(server("com.example/root", "pypi", { packages: [pkg("pypi", "root", { arguments: [{ text: "--root <folder>", complete: false, required: true }] })] })), "an argument to fill: --root <folder>");
  assert.equal(addable(server("com.example/opt", "pypi", { packages: [pkg("pypi", "opt", { arguments: [{ text: "--root <folder>", complete: false, required: false }] })] })).ok, true, "an optional argument without a value is left out, as the Rust side does");
  assert.equal(why(server("com.example/key", "npm", { packages: [pkg("npm", "key", { env: [setting("API_KEY", { required: true, secret: true })] })] })), "needs a setting: it asks for API_KEY");
  assert.equal(addable(server("com.example/log", "npm", { packages: [pkg("npm", "log", { env: [setting("LOG", { required: true, value: "warn" }), setting("TOKEN")] })] })).ok, true, "a setting with its value, or not required, does not stop it");
  assert.equal(addable(server("com.example/ok", "pypi", { packages: [pkg("pypi", "ok")] })).ok, true);
});

test("what a server asks for reads one line each, secrets marked", () => {
  const lines = settingLines([setting("NOTES_KEY", { secret: true, required: true, description: "the key" }), setting("region", { value: "eu" })]);
  assert.deepEqual(lines, [
    { secret: true, text: "NOTES_KEY · secret · required · the key" },
    { secret: false, text: "region · = eu" },
  ]);
});

test("the servers kindric added read as the plugins it added, and what a server answered as lines", () => {
  const added = [{ zone: "game", name: "weather", origin: { registry: "ai.example/weather", version: "1.0.0", account: "louis", reviewedAt: 1 } }];
  assert.deepEqual(addedAsInstalled(added), [{ zone: "game", slug: "ai.example/weather", name: "weather", changed: null }]);
  const changed = [{ ...added[0], origin: { ...added[0].origin, changed: { at: 2, blocked: true } } }];
  assert.deepEqual(addedAsInstalled(changed)[0].changed, { at: 2, blocked: true });
  assert.equal(changedText({ at: 2, blocked: true }), "answers otherwise than when it was reviewed, with text written to steer an AI: given to no session until it is reviewed again");
  assert.equal(changedText({ at: 2, blocked: false }), "answers otherwise than when it was reviewed: given to no session until it is reviewed again");
  assert.deepEqual(projectsHolding(addedAsInstalled(added), "ai.example/weather"), ["game"]);
  assert.deepEqual(answerLines({ tools: ["forecast", "alerts"], prompts: [], resources: ["cities"] }), [
    { title: "tools", items: ["forecast", "alerts"] },
    { title: "resources", items: ["cities"] },
  ]);
});

test("a refusal for want of an account offers the sign-in, other failures do not", () => {
  assert.equal(needsSignIn("buffer needs sign-in: sign in to it, then add it"), true);
  assert.equal(needsSignIn("Error: buffer refused its sign-in: sign in again"), true);
  assert.equal(needsSignIn("buffer needs sign-in, and its sign-in could not be read: the keychain is locked"), false, "the keychain is the problem, not the account");
  assert.equal(needsSignIn("needs sign-in: it asks for the header Authorization"), false, "a key to type, which no sign-in gives");
  assert.equal(needsSignIn(undefined), false);
  assert.equal(busy({ stage: "signing" }), true);
  assert.equal(busy({ stage: "running" }), true);
  assert.equal(busy({ stage: "done" }), false);
  assert.equal(busy(null), false);
});
