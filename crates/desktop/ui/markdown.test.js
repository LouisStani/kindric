import { test } from "node:test";
import assert from "node:assert/strict";

import { blocksOf, piecesOf } from "./markdown.js";

const types = (markdown) => blocksOf(markdown).map((block) => block.type);
const textOf = (pieces) => pieces.map((piece) => piece.text).join("");

test("a description is cut into its blocks", () => {
  const markdown = "## Why\r\n\r\nEach line\r\nwas rounded.\r\n- one\r\n- two\r\n\r\n---\r\n> said\r\n```js\r\n# not a title\r\n```\r\nend";
  assert.deepEqual(types(markdown), ["heading", "text", "list", "rule", "quote", "code", "text"]);
  const blocks = blocksOf(markdown);
  assert.equal(textOf(blocks[0].pieces), "Why");
  assert.equal(textOf(blocks[1].pieces), "Each line\nwas rounded.");
  assert.equal(blocks[5].text, "# not a title");
});

test("a block of code left open goes to the end, and an empty text has no block", () => {
  assert.deepEqual(blocksOf("```\na\n\nb"), [{ type: "code", text: "a\n\nb" }]);
  assert.deepEqual(blocksOf(""), []);
  assert.deepEqual(blocksOf("<!-- say\nwhy -->\n\n"), []);
});

test("a fence longer than the one inside holds it", () => {
  assert.deepEqual(blocksOf("````\n```\nx\n```\n````"), [{ type: "code", text: "```\nx\n```" }]);
});

test("the items of a list keep their mark, their depth and their next lines", () => {
  const [list] = blocksOf("- one\n  goes on\n  - [x] done\n  - [ ] to do\n- two\n1. first");
  assert.deepEqual(
    list.items.map((item) => [item.mark, item.depth, textOf(item.pieces)]),
    [["•", 0, "one\ngoes on"], ["☑", 1, "done"], ["☐", 1, "to do"], ["•", 0, "two"], ["1.", 0, "first"]],
  );
});

test("a table stays as it was written", () => {
  assert.deepEqual(blocksOf("| a | b |\n|---|---|\n| 1 | 2 |"), [{ type: "code", text: "| a | b |\n|---|---|\n| 1 | 2 |" }]);
});

test("code, bold, soft and links are pieces", () => {
  assert.deepEqual(piecesOf("use `a **b**` and **bold** or *soft*"), [
    { text: "use " },
    { text: "a **b**", code: true },
    { text: " and " },
    { text: "bold", strong: true },
    { text: " or " },
    { text: "soft", soft: true },
  ]);
  assert.deepEqual(piecesOf("**see `x`**"), [{ text: "see ", strong: true }, { text: "x", code: true, strong: true }]);
});

test("a link is an https address, without the end of its sentence", () => {
  assert.deepEqual(piecesOf("see [the doc](https://example.com/a) and https://example.com/b."), [
    { text: "see " },
    { text: "the doc", link: "https://example.com/a" },
    { text: " and " },
    { text: "https://example.com/b", link: "https://example.com/b" },
    { text: "." },
  ]);
  assert.deepEqual(piecesOf("![shot](https://example.com/s.png)"), [{ text: "shot", link: "https://example.com/s.png" }]);
  assert.deepEqual(piecesOf("[x](javascript:alert(1))"), [{ text: "[x](javascript:alert(1))" }]);
});

test("names with underscores, stars alone and unknown tags stay text", () => {
  for (const text of ["session_pull and __init__.py", "2 * 3 * 4", "Vec<String>", "snake_case_name"]) {
    assert.equal(textOf(piecesOf(text)), text);
    assert.ok(piecesOf(text).every((piece) => !piece.soft && !piece.link), text);
  }
});

test("the tags people use are left out, but not in code", () => {
  const blocks = blocksOf("<details>\n<summary>why <b>so</b></summary>\n\nuse `<b>`<br>\n\n```html\n<b>x</b>\n```\n</details>");
  assert.deepEqual(blocks.map((block) => block.text ?? textOf(block.pieces)), ["why so", "use <b>", "<b>x</b>"]);
});
