// Tests of the pages shown in place of the sessions: `node --test crates/desktop/ui/work-pages.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { WorkPages, forPage } from "./work-pages.js";

function twoPages() {
  const said = [];
  const pages = new WorkPages({ onShown: (root) => said.push(root?.id ?? null) });
  const add = (id) => pages.add({ id, hidden: true, contains: (node) => node === id }, () => said.push(`left ${id}`));
  return { said, pages, agents: add("agents"), workflows: add("workflows") };
}

test("one page at a time, and the one left is told before the other is announced", () => {
  const { said, agents, workflows } = twoPages();
  agents.show();
  assert.equal(agents.root.hidden, false);
  workflows.show();
  assert.deepEqual([agents.root.hidden, agents.isOpen, workflows.root.hidden, workflows.isOpen], [true, false, false, true]);
  assert.deepEqual(said, ["agents", "left agents", "workflows"]);
});

test("showing the open page again, or closing one that is not open, changes nothing", () => {
  const { said, agents, workflows } = twoPages();
  agents.show();
  agents.show();
  workflows.close();
  assert.deepEqual(said, ["agents"]);
  assert.ok(agents.isOpen);
});

test("leaving goes back to the sessions once", () => {
  const { said, pages, agents } = twoPages();
  agents.show();
  agents.close();
  pages.leave();
  assert.equal(agents.root.hidden, true);
  assert.deepEqual(said, ["agents", "left agents", null]);
});

test("a page gets the keys pressed in it or on nothing, not those of a window or of the column", () => {
  const { agents } = twoPages();
  const page = { body: "body", querySelector: () => null };
  const key = (target, defaultPrevented = false) => ({ target, defaultPrevented });
  assert.equal(forPage(agents, key("agents"), page), false, "not open");
  agents.show();
  assert.equal(forPage(agents, key("agents"), page), true);
  assert.equal(forPage(agents, key("body"), page), true);
  assert.equal(forPage(agents, key("project-menu"), page), false);
  assert.equal(forPage(agents, key("agents", true), page), false, "already used by a field");
  assert.equal(forPage(agents, key("agents"), { body: "body", querySelector: () => ({}) }), false);
});
