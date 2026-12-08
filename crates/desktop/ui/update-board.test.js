// Tests of the update badge (decisions 691, 721): `node --test crates/desktop/ui/update-board.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { badgeText, badgeTitle, lineText, stepText } from "./update-board.js";

const PULL = { pull: 102, title: "Atlas: an index names a note by its whole path" };
const PUSHED = { pull: null, title: "Docs: a typo" };

test("no badge once the build has all of main", () => {
  assert.equal(badgeText([]), "");
});

test("the badge counts the changes, pull requests and pushed commits alike", () => {
  assert.equal(badgeText([PULL]), "↑ 1");
  assert.equal(badgeText([PULL, PUSHED, PULL]), "↑ 3");
  assert.equal(badgeTitle([PULL]), "1 change on main since this build");
  assert.equal(badgeTitle([PULL, PUSHED]), "2 changes on main since this build");
});

test("a pull request shows its number, a pushed commit its title alone", () => {
  assert.equal(lineText(PULL), "#102 Atlas: an index names a note by its whole path");
  assert.equal(lineText(PUSHED), "Docs: a typo");
});

test("each step of an update says where it is", () => {
  assert.equal(stepText({ step: "pull", index: 0, count: 3, program: "" }), "bringing main forward…");
  assert.equal(stepText({ step: "build", index: 1, count: 3, program: "kindric" }), "building 2/3: kindric…");
  assert.equal(stepText({ step: "install", index: 3, count: 3, program: "" }), "putting the new programs in place…");
});
