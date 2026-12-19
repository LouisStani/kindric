// Tests of what the agents page (F6) holds: `node --test crates/desktop/ui/agents-view.test.js`.
// The few parts of the DOM it draws with, and Rust's answers, are faked below.

import { test } from "node:test";
import assert from "node:assert/strict";

const answers = {
  agents_list: [
    { name: "explainer", file: "explainer", zone: null, description: "Explains code to a beginner.", tools: null, model: null },
    { name: "reviewer", file: "reviewer", zone: "kindric", description: "Reviews a diff for bugs.", tools: ["Read"], model: "haiku" },
  ],
  projects_overview: [{ zone: "kindric", folders: ["/home/me/kindric"] }],
  agents_found: [{ name: "tester", zone: "kindric", description: "", path: "/home/me/kindric/.claude/agents/tester.md", source: { folder: "claude" } }],
};

const fakeNode = () => ({
  className: "",
  textContent: "",
  dataset: {},
  style: {},
  classList: { add() {}, remove() {}, toggle() {} },
  children: [],
  append(...nodes) {
    this.children.push(...nodes);
  },
  setAttribute() {},
  addEventListener() {},
});

globalThis.window = { __TAURI__: { core: { invoke: async (command) => answers[command] } } };
globalThis.document = { createElement: fakeNode, createElementNS: fakeNode };

const { AgentsView } = await import("./agents-view.js");
const { AgentsManage } = await import("./agents-manage.js");

const namesIn = (node) => [...(node.className === "agents-name" ? [node.textContent] : []), ...(node.children ?? []).flatMap(namesIn)];

// The view once it read the agents; what it draws needs a real page.
async function readView() {
  const view = new AgentsView(null, { accounts: () => [], onChange: () => {}, onBack: () => {}, onRemoved: () => {} });
  view.draw = () => {};
  view.noticeLine = {};
  await view.load();
  assert.equal(view.error, "");
  return view;
}

test("a project's column shows its agents, kindric's and those of its folder", async () => {
  const view = await readView();
  const manage = new AgentsManage(null, { data: () => view, onOpen: () => {}, reload: () => {} });
  assert.deepEqual(namesIn(manage.column("kindric", view.agents)), ["kindric", "reviewer", "tester"], "the place, then its agents");
  assert.deepEqual(namesIn(manage.column(null, view.agents)), ["all sessions", "explainer"]);
  manage.search = "diff";
  assert.deepEqual(namesIn(manage.column("kindric", view.agents)), ["kindric", "reviewer"], "the search keeps the agents that have its words");
});

test("a new agent being written stays when the list is read again", async () => {
  const view = await readView();
  view.startNew("kindric");
  view.draft.name = "half written";
  await view.load();
  assert.equal(view.draft.name, "half written");
  assert.equal(view.draft.zone, "kindric");
});

test("leaving with changes is refused once, then accepted", async () => {
  const view = await readView();
  view.startNew();
  assert.equal(view.unsaved(), false, "nothing written, nothing to lose");
  view.draft.name = "half written";
  assert.equal(view.unsaved(), true);
  assert.match(view.noticeLine.textContent, /go back again/);
  assert.equal(view.unsaved(), false);
});
