// Tests of what the artifacts window shows (decisions 706, 707): `node --test crates/desktop/ui/artifacts-board.test.js`.
// The blocks below have the shape `artifacts_view` gives: the unsorted files, then each group by
// name, empty ones included.

import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addTarget,
  artifactsSide,
  chipIndex,
  drawnFrom,
  groupChips,
  groupInPlay,
  groupsOfSession,
  keptBy,
  newestFirst,
} from "./artifacts-board.js";

function blocks() {
  return [
    { name: null, files: [{ name: "old.png", modified: 100 }, { name: "mid.html", modified: 300 }] },
    { name: "logos", files: [{ name: "new.svg", modified: 500 }, { name: "b.png", modified: 300 }] },
    { name: "empty", files: [] },
  ];
}

test("every file is listed once, the newest first, each with its group", () => {
  const files = newestFirst(blocks());
  assert.deepEqual(
    files.map((file) => [file.group, file.name]),
    // mid.html and b.png were kept the same second: unsorted before logos.
    [["logos", "new.svg"], [null, "mid.html"], ["logos", "b.png"], [null, "old.png"]],
  );
  assert.ok(files.every((file) => file.type === "file"));
});

test("the bar has every file, the unsorted ones, then each group with its count, empty ones too", () => {
  const chips = groupChips(blocks());
  assert.deepEqual(
    chips.map((chip) => [chip.label, chip.count]),
    [["all", 4], ["unsorted", 2], ["logos", 2], ["empty", 0]],
  );
});

test("a chip keeps its group in the list, still the newest first; all keeps everything", () => {
  const files = newestFirst(blocks());
  const chips = groupChips(blocks());
  assert.deepEqual(keptBy(files, chips[2]).map((file) => file.name), ["new.svg", "b.png"]);
  assert.deepEqual(keptBy(files, chips[1]).map((file) => file.name), ["mid.html", "old.png"]);
  assert.equal(keptBy(files, chips[0]).length, 4);
  assert.equal(keptBy(files, chips[3]).length, 0);
});

test("the chip chosen stays chosen after a reload, and falls back to all once its group is gone", () => {
  const chips = groupChips(blocks());
  assert.equal(chipIndex(chips, { all: false, group: "logos" }), 2);
  assert.equal(chipIndex(chips, { all: false, group: null }), 1);
  assert.equal(chipIndex(chips, { all: false, group: "removed" }), 0);
  assert.equal(chipIndex(chips, null), 0);
});

test("a adds into the chip's group, unsorted under all; r works on the chip's group, else the file's", () => {
  const chips = groupChips(blocks());
  assert.equal(addTarget(chips[0]), null);
  assert.equal(addTarget(chips[2]), "logos");
  assert.equal(addTarget(chips[1]), null);
  const file = { group: "logos", name: "b.png" };
  assert.equal(groupInPlay(chips[3], file), "empty");
  assert.equal(groupInPlay(chips[0], file), "logos");
  assert.equal(groupInPlay(chips[0], { group: null, name: "old.png" }), null);
});

test("a session shows the groups it has files in and those made there, not the others of the project", () => {
  const blocks = [
    { name: null, files: [] },
    { name: "logos", files: [{ name: "k.png", modified: 1 }] },
    { name: "reports", files: [] },
    { name: "drafts", files: [] },
  ];
  assert.deepEqual(
    groupsOfSession(blocks, new Set(["drafts"])).map((block) => block.name),
    [null, "logos", "drafts"],
  );
});

test("a list read again and the same is not drawn again, a file seen changes nothing", () => {
  const blocks = (file) => [{ name: null, files: [{ name: "k.png", modified: 1, new: true, ...file }] }];
  assert.equal(drawnFrom(blocks({})), drawnFrom(blocks({ new: false })));
  assert.notEqual(drawnFrom(blocks({})), drawnFrom(blocks({ modified: 2 })));
  assert.notEqual(drawnFrom(blocks({})), drawnFrom([{ name: "logos", files: blocks({})[0].files }]));
});

test("the line of a session says what is new first, else what it kept, else nothing", () => {
  assert.equal(artifactsSide(3, 2), "2 new");
  assert.equal(artifactsSide(3, 0), "3");
  assert.equal(artifactsSide(0, 0), "");
});
