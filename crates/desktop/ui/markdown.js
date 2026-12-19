// The markdown of a pull request, as blocks and pieces of text for the page to draw: what people
// write there (titles, lists, code, quotes, links), not all of GitHub's. The HTML tags they use are
// left out, any other stays text, and nothing is fetched: an image is a link. Pure, so that node
// tests it.

const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const HEADING = /^ {0,3}#{1,6}\s+(.+?)\s*#*$/;
const RULE = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const QUOTE = /^ {0,3}>\s?(.*)$/;
const TABLE = /^\s*\|.*\|\s*$/;
// Code first: a tag named in it stays.
const TAG = /(`+[^`]*`+)|<\/?(?:details|summary|p|div|span|br|sub|sup|kbd|b|i|em|strong|h[1-6]|img|picture|source|a|ul|ol|li|hr|blockquote)(?:\s[^<>]*)?\/?>/gi;

// `{ type: "heading" | "text" | "quote", pieces }`, `{ type: "code", text }`, `{ type: "rule" }` and
// `{ type: "list", items: [{ mark, depth, pieces }] }`; `mark` is "•", a number, or a box.
export function blocksOf(markdown) {
  // The comments of a template are for who fills it in.
  const lines = withoutTags(markdown.replace(/<!--[\s\S]*?-->/g, "").replace(/\r\n?/g, "\n").split("\n"));
  const blocks = [];
  let at = 0;
  // The lines from here that `kept` takes, the block they make.
  const run = (kept) => {
    const start = at;
    while (at < lines.length && kept(lines[at])) at += 1;
    return lines.slice(start, at);
  };
  while (at < lines.length) {
    const line = lines[at];
    const fence = FENCE.exec(line)?.[1];
    if (line.trim() === "") at += 1;
    else if (fence) {
      at += 1;
      const code = run((next) => !closes(next, fence));
      at += 1;
      blocks.push({ type: "code", text: code.join("\n") });
    } else if (HEADING.test(line)) {
      at += 1;
      blocks.push({ type: "heading", pieces: piecesOf(HEADING.exec(line)[1]) });
    } else if (RULE.test(line)) {
      at += 1;
      blocks.push({ type: "rule" });
    } else if (TABLE.test(line)) {
      // Drawn as written: its columns are often lined up there.
      blocks.push({ type: "code", text: run((next) => TABLE.test(next)).join("\n") });
    } else if (QUOTE.test(line)) {
      blocks.push({ type: "quote", pieces: piecesOf(run((next) => QUOTE.test(next)).map((next) => QUOTE.exec(next)[1]).join("\n")) });
    } else if (ITEM.test(line)) blocks.push({ type: "list", items: itemsOf(run((next) => next.trim() !== "" && (ITEM.test(next) || !startsBlock(next)))) });
    else blocks.push({ type: "text", pieces: piecesOf(run((next) => next.trim() !== "" && !startsBlock(next)).map((next) => next.trim()).join("\n")) });
  }
  return blocks;
}

function withoutTags(lines) {
  let fence = null;
  return lines.map((line) => {
    const found = FENCE.exec(line)?.[1];
    if (fence === null && found) fence = found;
    else if (fence !== null) {
      if (closes(line, fence)) fence = null;
      return line;
    }
    return line.replace(TAG, (_, code) => code ?? "");
  });
}

function closes(line, fence) {
  return line.trim().startsWith(fence) && line.trim().replaceAll(fence[0], "") === "";
}

function startsBlock(line) {
  return [FENCE, HEADING, RULE, ITEM, QUOTE, TABLE].some((start) => start.test(line));
}

// A line with no mark goes on with the item above it.
function itemsOf(lines) {
  const items = [];
  const indents = [];
  for (const line of lines) {
    const found = ITEM.exec(line);
    if (!found) {
      items.at(-1).text += `\n${line.trim()}`;
      continue;
    }
    const indent = found[1].replaceAll("\t", "    ").length;
    while (indents.length > 0 && indents.at(-1) >= indent) indents.pop();
    const box = /^\[([ xX])\]\s+(.*)$/.exec(found[3]);
    const mark = box ? (box[1] === " " ? "☐" : "☑") : /\d/.test(found[2]) ? found[2] : "•";
    items.push({ mark, depth: indents.length, text: box ? box[2] : found[3] });
    indents.push(indent);
  }
  return items.map(({ mark, depth, text }) => ({ mark, depth, pieces: piecesOf(text) }));
}

// Code first: nothing is read inside it. `__init__` is a name, not bold: only stars are.
const PIECE = /(`+)(.+?)\1(?!`)|!?\[([^\]\n]*)\]\((https:\/\/[^\s)]+)[^)\n]*\)|<?(https:\/\/[^\s<>]+)>?|\*\*(.+?)\*\*|\*(?![\s*])([^*\n]+?)\*|(?<![\w_])_(?![\s_])([^_\n]+?)_(?![\w_])/;

// The pieces of one text: `{ text }`, with `code`, `strong`, `soft` or `link` (an address) when it is.
export function piecesOf(text) {
  const pieces = [];
  let rest = text;
  for (let found = PIECE.exec(rest); found; found = PIECE.exec(rest)) {
    if (found.index > 0) pieces.push({ text: rest.slice(0, found.index) });
    const [whole, , code, name, named, bare, strong, soft, softToo] = found;
    let taken = whole.length;
    if (code !== undefined) pieces.push({ text: code.trim(), code: true });
    else if (named !== undefined) pieces.push({ text: name || named, link: named });
    else if (bare !== undefined) {
      // The end of the sentence is not of the address.
      const link = whole.startsWith("<") ? bare : bare.replace(/[.,;:!?)\]'"*]+$/, "");
      if (!whole.startsWith("<")) taken = link.length;
      pieces.push({ text: link, link });
    } else if (strong !== undefined) {
      // A link or code inside is still one.
      pieces.push(...piecesOf(strong).map((piece) => ({ ...piece, strong: true })));
    } else pieces.push(...piecesOf(soft ?? softToo).map((piece) => ({ ...piece, soft: true })));
    rest = rest.slice(found.index + taken);
  }
  if (rest) pieces.push({ text: rest });
  return pieces;
}
