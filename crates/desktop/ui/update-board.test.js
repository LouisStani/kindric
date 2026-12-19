// Tests of the update badge (decisions 691, 721, 853): `node --test crates/desktop/ui/update-board.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { badgeText, badgeTitle, lineText, stepText } from "./update-board.js";

const PULL = { pull: 102, title: "Atlas: an index names a note by its whole path" };
const PUSHED = { pull: null, title: "Docs: a typo" };
const RELEASE = { pull: null, title: "kindric 1.2.0: Workflows everywhere", version: "1.2.0" };

test("no badge once the build has all of main", () => {
  assert.equal(badgeText([]), "");
});

test("the badge counts the changes, pull requests and pushed commits alike", () => {
  assert.equal(badgeText([PULL]), "↑ 1");
  assert.equal(badgeText([PULL, PUSHED, PULL]), "↑ 3");
  assert.equal(badgeTitle([PULL]), "1 change on main since this build");
  assert.equal(badgeTitle([PULL, PUSHED]), "2 changes on main since this build");
});

test("installed from a release, the badge counts the newer releases", () => {
  assert.equal(badgeText([RELEASE]), "↑ 1");
  assert.equal(badgeTitle([RELEASE]), "1 newer release of kindric");
  assert.equal(badgeTitle([RELEASE, RELEASE]), "2 newer releases of kindric");
  assert.equal(lineText(RELEASE), "kindric 1.2.0: Workflows everywhere");
});

test("a pull request shows its number, a pushed commit its title alone", () => {
  assert.equal(lineText(PULL), "#102 Atlas: an index names a note by its whole path");
  assert.equal(lineText(PUSHED), "Docs: a typo");
});

test("each step of an update says where it is", () => {
  assert.equal(stepText({ step: "pull" }), "bringing main forward…");
  assert.equal(stepText({ step: "build" }), "building kindric-accounts, kindric and kindric-desktop…");
  assert.equal(stepText({ step: "install" }), "putting the new programs in place…");
  assert.equal(stepText({ step: "download" }), "downloading the installer…");
  assert.equal(stepText({ step: "installer" }), "installing the new release…");
});
