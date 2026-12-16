// Tests of the list of the view « write » of F6: `node --test crates/desktop/ui/agents-view.test.js`.
// The few parts of the DOM it draws with, and Rust's answers, are faked below.

import { test } from "node:test";
import assert from "node:assert/strict";

const answers = {
  agents_list: [
    { name: "explainer", file: "explainer", zone: null, description: "Explains code to a beginner.", model: null },
    { name: "reviewer", file: "reviewer", zone: "kindric", description: "Reviews a diff for bugs.", model: "haiku" },
  ],
  projects_overview: [{ zone: "kindric", folders: ["/home/me/kindric"] }],
  agents_found: [{ name: "tester", zone: "kindric", description: "", source: { folder: "/home/me/kindric/.claude/agents" } }],
};

globalThis.window = { __TAURI__: { core: { invoke: async (command) => answers[command] } } };
globalThis.document = {
  createElement: () => ({
    className: "",
    textContent: "",
    dataset: {},
    children: [],
    append(...nodes) {
      this.children.push(...nodes);
    },
    addEventListener() {},
  }),
};

const { AgentsView } = await import("./agents-view.js");

const namesIn = (node) => [...(node.className === "agents-name" ? [node.textContent] : []), ...(node.children ?? []).flatMap(namesIn)];

// The view once it read the agents; what `pick` draws beside the list needs a real page.
async function readView() {
  const view = new AgentsView(null, { accounts: () => [], onChange: () => {} });
  view.pick = () => {};
  await view.load();
  assert.equal(view.error, "");
  return view;
}

test("the list shows kindric's agents while a project's folder holds another one", async () => {
  const view = await readView();
  assert.deepEqual(view.found, answers.agents_found, "read by the view « manage »");
  assert.deepEqual(namesIn(view.listColumn()), ["explainer", "reviewer"]);
});

test("the search keeps the agents that have its words", async () => {
  const view = await readView();
  view.search = "diff";
  assert.deepEqual(namesIn(view.listColumn()), ["reviewer"]);
});
