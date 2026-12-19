// Tests of copy and paste in a pane: `node --test crates/desktop/ui/clipboard.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { copies, copy, imageKey, paste, plainKeys, systemClipboard } from "./clipboard.js";

function terminal(selected = "") {
  return {
    selected,
    got: [],
    hasSelection() { return this.selected !== ""; },
    getSelection() { return this.selected; },
    clearSelection() { this.selected = ""; },
    paste(text) { this.got.push(["paste", text]); },
    input(data) { this.got.push(["input", data]); },
  };
}

function clipboard(text = "") {
  return { text, async writeText(written) { this.text = written; }, async readText() { return this.text; } };
}

test("Ctrl+C copies a selection once, the next one interrupts", async () => {
  const pane = terminal("some text");
  const board = clipboard();
  assert.equal(copies(pane, { repeat: false }), true);
  assert.equal(await copy(pane, board, { clear: true }), true);
  assert.equal(board.text, "some text");
  assert.equal(copies(pane, { repeat: false }), false);
});

test("Ctrl+C held down after a copy does not interrupt", () => {
  assert.equal(copies(terminal(), { repeat: true }), true);
});

test("Ctrl+Shift+C keeps the selection, and nothing selected leaves the clipboard alone", async () => {
  const pane = terminal("kept");
  await copy(pane, clipboard());
  assert.equal(pane.selected, "kept");
  const board = clipboard("before");
  assert.equal(await copy(terminal(), board), false);
  assert.equal(board.text, "before");
});

test("text is pasted, even when an image could be", async () => {
  const pane = terminal();
  await paste(pane, clipboard("hello"), { image: imageKey("claude-code") });
  assert.deepEqual(pane.got, [["paste", "hello"]]);
});

test("without text, the agent gets the key that reads the image", async () => {
  const pane = terminal();
  await paste(pane, clipboard(), { image: imageKey("claude-code") });
  await paste(pane, clipboard(), { image: imageKey("codex") });
  await paste(pane, clipboard());
  assert.deepEqual(pane.got, [["input", "\x1bv"], ["input", "\x16"]]);
});

test("Ctrl+C and Ctrl+V are the user's in their terminal, the agent's in a session but on Windows", () => {
  assert.equal(plainKeys("terminal", false), true);
  assert.equal(plainKeys("session", false), false);
  assert.equal(plainKeys("files", false), false);
  assert.equal(plainKeys("session", true), true);
});

test("on Linux Rust reads the clipboard, the page still writes it", async () => {
  const page = clipboard("of the page");
  const board = systemClipboard(page, true, async (command) => `${command} of Rust`);
  assert.equal(await board.readText(), "clipboard_text of Rust");
  await board.writeText("copied");
  assert.equal(page.text, "copied");
  assert.equal(systemClipboard(page, false, null), page);
});
