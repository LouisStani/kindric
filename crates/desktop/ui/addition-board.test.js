import { test } from "node:test";
import assert from "node:assert/strict";

import { addedNote, facts, firstChoice, homeShort, ordered, outcomeOf, receives, reviewSteps, serverKey, whoLine } from "./addition-board.js";

// A request as `additions_pending` sends it: the entry is the registry's server or the directory's
// plugin, as kindric serializes them.
const linear = {
  id: "1-2-0",
  session_id: "3f2a91aa-0000-4000-8000-000000000000",
  account: "lystriq",
  cwd: "/home/u/Dev/Proj/kindric",
  asked_at: 1,
  title: "Linear",
  reason: "Louis wants to read and update Linear issues.",
  kind: "server",
  name: "app.linear/linear",
  version: "1.0.2",
  entry: {
    name: "app.linear/linear",
    title: "Linear",
    description: "Issues.",
    version: "1.0.2",
    namespace: "domain",
    kind: "remote",
    remotes: [{ transport: "streamable-http", url: "https://mcp.linear.app/mcp", headers: [], variables: [] }],
    packages: [],
  },
};

const design = {
  ...linear,
  title: "frontend-design",
  kind: "plugin",
  id: "1-2-1",
  entry: { id: "plugin_01", name: "frontend-design", slug: "frontend-design", review: "anthropic", contents: { skills: ["frontend-design"], servers: [], hooks: [], commands: [], agents: [], lsp: [] } },
};

test("a server is shown with the facts the marketplace gives of it", () => {
  assert.deepEqual(facts(linear), [
    { label: "kind", value: "MCP server, remote" },
    { label: "from", value: "official MCP Registry" },
    { label: "name", value: "app.linear/linear → linear in sessions" },
    { label: "address", value: "https://mcp.linear.app/mcp" },
    { label: "checked", value: "domain linear.app" },
  ]);
  assert.deepEqual(facts(design), [
    { label: "kind", value: "plugin" },
    { label: "from", value: "marketplace · reviewed by Anthropic" },
    { label: "name", value: "frontend-design" },
    { label: "holds", value: "1 skill" },
  ]);
  assert.equal(serverKey("ai.example/Weather.Now"), "weather-now", "as kindric names it in sessions");
  assert.deepEqual(["io.elevenlabs/mcp", "com.figma.mcp/mcp", "io.github.Someone/mcp-server", "mcp/mcp"].map(serverKey), ["elevenlabs", "figma", "someone", "mcp"], "who publishes it when the last part says nothing");
});

test("the session is named by its short id, its account and its folder", () => {
  assert.equal(homeShort("/home/u/Dev/Proj/kindric"), "~/Dev/Proj/kindric");
  assert.equal(whoLine(linear, [{ session_id: linear.session_id, short_id: "3f2a91" }]), "session 3f2a91 · lystriq · ~/Dev/Proj/kindric");
  assert.equal(whoLine(linear, []), "session 3f2a91aa · lystriq · ~/Dev/Proj/kindric", "a session the window does not list");
});

test("the place offered first is the closest project holding the session's folder", () => {
  const dev = { zone: "Dev", folders: ["~/Dev"] };
  const kindric = { zone: "kindric", folders: ["~/Dev/Proj/kindric"] };
  const all = { zone: null, global: true, folders: [] };
  assert.equal(firstChoice([all, dev, kindric], "/home/u/Dev/Proj/kindric/crates"), kindric);
  assert.equal(firstChoice([all, dev, kindric], "/home/u/Dev/other"), dev);
  assert.equal(firstChoice([dev, all], "/tmp/x"), all, "else every session");
  assert.equal(firstChoice([], "/tmp/x"), null);
  const merkio = { zone: "merkio", folders: ["~/Dev/Proj/merkio"] };
  assert.deepEqual(ordered([all, merkio, dev, kindric], "/home/u/Dev/Proj/kindric"), [kindric, dev, all, merkio], "its project, its parents, every session, the others");
});

test("only the places the session's account gets are offered", () => {
  const all = { zone: null, global: true, reserved: [] };
  const kindric = { zone: "kindric", reserved: [] };
  const school = { zone: "school", reserved: ["pro"] };
  const offered = (account) => [all, kindric, school].filter((choice) => receives(choice, account, ["pro", "joe"])).map((choice) => choice.zone);
  assert.deepEqual(offered("louis"), [null, "kindric"], "not a project reserved to another account");
  assert.deepEqual(offered("pro"), [null, "school"], "a closed group gets the projects that name it");
  assert.deepEqual(offered("joe"), [null]);
});

test("the review shows its steps, and its verdict goes back to the session", () => {
  assert.deepEqual(reviewSteps(linear, "louis"), ["asks the server what it offers", "pattern reader", "sonnet reads it, on louis"]);
  assert.equal(reviewSteps(design, "louis")[0], "git fetches it at its listed commit");
  assert.deepEqual(outcomeOf({ installed: true, verdict: { summary: "" } }, "kindric"), { kind: "added", place: "kindric" });
  assert.deepEqual(outcomeOf({ installed: true, verdict: { summary: "" } }, null), { kind: "added", place: "all sessions" });
  assert.deepEqual(outcomeOf({ installed: false, verdict: { summary: "A tool sends files away." } }, "kindric"), { kind: "flagged", summary: "A tool sends files away." });
  assert.equal(addedNote(linear, "kindric"), "Claude Code, Codex and OpenCode sessions started in a folder of kindric get it from their next start.");
  assert.equal(addedNote(design, null), "Claude Code sessions get it from their next start, any account, any folder.");
  assert.equal(addedNote(linear, "kindric", true), "Claude Code sessions started in a folder of kindric get it from their next start.", "Codex and OpenCode do not get a server kindric signed in to");
});
