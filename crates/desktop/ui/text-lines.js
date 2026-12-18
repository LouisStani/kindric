// How the lines of a text are drawn, from its name and from how each line starts: a class of
// style.css per line, "" for a plain one.

const PATCHES = ["patch", "diff"];
const NOTES = ["md", "markdown"];
// Read as sentences: their long lines wrap. The others keep their columns.
const WRAPPED = [...NOTES, "txt", "log", ""];

function extension(name) {
  return name.includes(".") ? name.split(".").pop().toLowerCase() : "";
}

export function wraps(name) {
  return WRAPPED.includes(extension(name));
}

export function lineClasses(name, lines) {
  if (PATCHES.includes(extension(name))) return diffClasses(lines);
  if (NOTES.includes(extension(name))) return noteClasses(lines);
  return lines.map(() => "");
}

// The class of each line of a diff, from how it starts. Before the first `@@`, the lines are the
// header (`--- a/…`, `+++ b/…`); after it, a line starting with `-` is removed whatever follows.
export function diffClasses(lines) {
  let inHunk = false;
  return lines.map((line) => {
    if (line.startsWith("@@")) {
      inHunk = true;
      return "diff-hunk";
    }
    if (line.startsWith("diff --git")) inHunk = false;
    if (!inHunk) return line.startsWith("+") && !line.startsWith("+++") ? "diff-add" : "diff-meta";
    if (line.startsWith("+")) return "diff-add";
    if (line.startsWith("-")) return "diff-del";
    return line.startsWith(" ") ? "" : "diff-meta";
  });
}

// Markdown as it is written: its titles, its code and its quotes stand out.
export function noteClasses(lines) {
  let fence = null;
  return lines.map((line) => {
    const mark = line.match(/^ {0,3}(`{3,}|~{3,})/)?.[1];
    if (fence) {
      if (mark && mark[0] === fence[0] && mark.length >= fence.length && line.trim() === mark) fence = null;
      return "note-code";
    }
    if (mark) {
      fence = mark;
      return "note-code";
    }
    if (/^ {0,3}#{1,6}(\s|$)/.test(line)) return "note-title";
    return /^ {0,3}>/.test(line) ? "note-quote" : "";
  });
}
