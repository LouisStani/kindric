// What the files view of a session shows (files-view.js), without the page: the folders the
// session works in, the tree of a folder, what "find a file" keeps, and the lines that changed.

// Past this many lines the tree says how many it leaves out: every line is a node of the page.
export const MOST_ROWS = 500;

const LETTERS = { added: "A", modified: "M", deleted: "D", renamed: "R" };

export function letterOf(file) {
  return file ? (LETTERS[file.kind.type] ?? "") : "";
}

// Whether `path` is `folder` or inside it; a Windows path takes both separators.
function inside(folder, path) {
  const same = (text) => text.replaceAll("\\", "/").replace(/\/+$/, "");
  return same(path) === same(folder) || same(path).startsWith(`${same(folder)}/`);
}

// The folders the session works in: each working copy it changed (`session_changes`), as
// `{ directory, base, files }`, and the one it started in when no copy holds it. `chosen` is the
// index of the one to show first: the last copy with a changed file, where it works now.
export function workFolders(blocks, started) {
  const folders = blocks.filter((block) => block.type !== "removed").map((block) => ({ directory: block.copy, base: block.base ?? null, files: block.files ?? [] }));
  if (started && !folders.some((folder) => inside(folder.directory, started))) folders.unshift({ directory: started, base: null, files: [] });
  const changed = folders.findLastIndex((folder) => folder.files.length > 0);
  const home = folders.findIndex((folder) => started && inside(folder.directory, started));
  return { folders, chosen: changed !== -1 ? changed : Math.max(home, 0) };
}

const byName = (one, other) => one.name.localeCompare(other.name);

// The tree of `names`, paths with `/` between their parts: each folder has its `folders` and
// its `files`, by name.
export function treeOf(names) {
  const root = { path: "", folders: new Map(), files: [] };
  for (const name of names) {
    const parts = name.split("/");
    const file = parts.pop();
    let folder = root;
    for (const part of parts) {
      let next = folder.folders.get(part);
      if (!next) {
        next = { name: part, path: folder.path ? `${folder.path}/${part}` : part, folders: new Map(), files: [] };
        folder.folders.set(part, next);
      }
      folder = next;
    }
    folder.files.push({ name: file, path: name });
  }
  const sorted = (folder) => {
    folder.folders = [...folder.folders.values()].sort(byName);
    folder.files.sort(byName);
    folder.folders.forEach(sorted);
    return folder;
  };
  return sorted(root);
}

// The folders that lead to `path`, the outermost first.
export function foldersTo(path) {
  const parts = path.split("/").slice(0, -1);
  return parts.map((_, index) => parts.slice(0, index + 1).join("/"));
}

// The lines of the tree with the folders of `open`, at most `most`, and how many are left out.
export function treeRows(tree, open, most = MOST_ROWS) {
  const rows = [];
  let more = 0;
  const add = (row) => (rows.length < most ? rows.push(row) : (more += 1));
  const walk = (folder, depth) => {
    for (const inner of folder.folders) {
      const opened = open.has(inner.path);
      add({ type: "folder", name: inner.name, path: inner.path, depth, open: opened });
      if (opened) walk(inner, depth + 1);
    }
    for (const file of folder.files) add({ type: "file", name: file.name, path: file.path, depth });
  };
  walk(tree, 0);
  return { rows, more };
}

// The files whose path has every word of `query`, those whose name has the first word first, as
// lines of one level with their whole path.
export function foundRows(names, query, most = MOST_ROWS) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const named = [];
  const others = [];
  for (const path of names) {
    const lower = path.toLowerCase();
    if (!words.every((word) => lower.includes(word))) continue;
    (lower.slice(lower.lastIndexOf("/") + 1).includes(words[0] ?? "") ? named : others).push(path);
  }
  const found = [...named, ...others];
  return { rows: found.slice(0, most).map((path) => ({ type: "file", name: path, path, depth: 0 })), more: Math.max(found.length - most, 0) };
}

// The numbers, in the file as it is now, of the lines a diff added.
export function changedLines(diff) {
  const changed = new Set();
  let line = 0;
  for (const text of diff.split("\n")) {
    const hunk = /^@@ -\d+(?:,\d+)? \+(\d+)/.exec(text);
    if (hunk) line = Number(hunk[1]);
    else if (line === 0) continue;
    else if (text.startsWith("+")) changed.add(line++);
    else if (text.startsWith(" ")) line += 1;
  }
  return changed;
}

// The whole path of the file `name` of `directory`, with the separators of that folder.
export function wholePath(directory, name) {
  const windows = /^([A-Za-z]:|\\\\)/.test(directory);
  const separator = windows ? "\\" : "/";
  return `${directory.replace(/[\\/]+$/, "")}${separator}${windows ? name.replaceAll("/", "\\") : name}`;
}
