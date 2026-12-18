import test from "node:test";
import assert from "node:assert/strict";
import { diffClasses, lineClasses, noteClasses, wraps } from "./text-lines.js";

test("a diff: its header, its places, what it adds and removes", () => {
  const lines = ["diff --git a/x b/x", "--- a/x", "+++ b/x", "@@ -1,2 +1,2 @@", " same", "-old", "+new", "--- a removed line of dashes", "\\ No newline at end of file"];
  assert.deepEqual(diffClasses(lines), ["diff-meta", "diff-meta", "diff-meta", "diff-hunk", "", "diff-del", "diff-add", "diff-del", "diff-meta"]);
});

test("the second file of a diff has its own header", () => {
  assert.deepEqual(diffClasses(["@@ -1 +1 @@", "+a", "diff --git a/y b/y", "--- a/y"]), ["diff-hunk", "diff-add", "diff-meta", "diff-meta"]);
});

test("notes: titles, quotes, and code until its fence closes", () => {
  const lines = ["# Title", "text", "> quote", "```sh", "# a comment", "```", "#hashtag", "~~~", "```", "~~~", "end"];
  assert.deepEqual(noteClasses(lines), ["note-title", "", "note-quote", "note-code", "note-code", "note-code", "", "note-code", "note-code", "note-code", ""]);
});

test("the name says how a text is drawn", () => {
  assert.deepEqual(lineClasses("fix.PATCH", ["@@ -1 +1 @@"]), ["diff-hunk"]);
  assert.deepEqual(lineClasses("notes.md", ["# a"]), ["note-title"]);
  assert.deepEqual(lineClasses("run.sh", ["# a"]), [""]);
  assert.deepEqual(["a.md", "a.txt", "README", "a.rs", "a.patch"].map(wraps), [true, true, true, false, false]);
});
