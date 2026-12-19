// The files of a session, in its pane in place of the session (decision 845): the folder it works
// in as a tree, the changed ones with their letter, and the file chosen, its changed lines marked,
// or its diff. Read only: "open in editor" is for the rest.

import { homeShort } from "./addition-board.js";
import { element } from "./artifact-dom.js";
import { icon } from "./panes.js";
import { changedLines, foldersTo, foundRows, letterOf, treeOf, treeRows, wholePath, workFolders } from "./session-files.js";
import { diffClasses } from "./text-lines.js";

const { invoke } = window.__TAURI__.core;

const COPIED_SHOWN = 1200;

function link(text, title, run) {
  const node = element("button", "view-link", text);
  node.title = title;
  node.onclick = run;
  return node;
}

// The lines of a text without the empty one after its last line break.
function linesOf(text) {
  return text.replace(/\r?\n$/, "").split(/\r?\n/);
}

export class FilesView {
  // `session` is `{ account, short_id }`, `startedIn()` the folder it started in, or null.
  constructor(session, { startedIn, onError }) {
    this.session = session;
    this.startedIn = startedIn;
    this.onError = onError;
    // The folders of the session, the one shown, and its files (`folder_files`).
    this.folders = [];
    this.folder = null;
    this.names = [];
    this.tree = treeOf([]);
    // The changed files of the folder shown, by path.
    this.changes = new Map();
    this.open = new Set();
    // The line of the tree the keys are on, and the file shown on the right.
    this.cursor = null;
    this.shown = null;
    this.showsDiff = false;
    // Answers can cross: only the last one asked for counts.
    this.reading = 0;
    this.opening = 0;

    this.element = element("div", "view files-view");
    this.find = element("input", "files-find-input");
    this.find.type = "text";
    this.find.placeholder = "find a file";
    this.find.spellcheck = false;
    this.find.autocomplete = "off";
    this.find.oninput = () => this.drawTree();
    this.find.onkeydown = (event) => this.onFindKey(event);
    const find = element("label", "files-find");
    find.append(icon("search"), this.find);
    this.copies = element("select", "files-copies");
    this.copies.title = "the working copies of this session";
    this.copies.onchange = () => this.choose(this.folders[this.copies.selectedIndex]);
    this.list = element("div", "files-tree");
    this.list.tabIndex = 0;
    this.list.setAttribute("role", "tree");
    this.list.onkeydown = (event) => this.onTreeKey(event);
    this.list.onclick = (event) => {
      const row = event.target.closest(".files-row");
      if (row) this.press(this.rows[Number(row.dataset.index)]);
    };
    const side = element("div", "files-side");
    side.append(find, this.copies, this.list);

    this.name = element("span", "value");
    this.counts = element("button", "view-link files-counts");
    this.counts.onclick = () => {
      this.showsDiff = !this.showsDiff;
      this.read();
    };
    this.copyPath = link("copy path", "copy the whole path of this file", () => this.copy());
    this.editor = link("open in editor", "open this file in the editor of the system", () =>
      invoke("open_folder_file", { directory: this.folder.directory, name: this.shown }).catch((error) => this.onError(`${error}`)),
    );
    const bar = element("div", "view-bar");
    bar.append(this.name, this.counts, this.copyPath, this.editor);
    this.text = element("div", "files-text");
    this.text.tabIndex = 0;
    const main = element("div", "files-main");
    main.append(bar, this.text);
    this.element.append(side, main);
    this.rows = [];
    this.say("reading the files…");
  }

  // Read again each time: the session writes meanwhile. What is chosen, open and scrolled stays.
  async show() {
    const reading = ++this.reading;
    const blocks = await invoke("session_changes", { account: this.session.account, shortId: this.session.short_id }).catch(() => []);
    if (reading !== this.reading) return;
    const { folders, chosen } = workFolders(blocks, this.startedIn());
    this.folders = folders;
    if (folders.length === 0) {
      this.say("the folder of this session is not known yet: try again in a moment");
      return;
    }
    const kept = folders.find((folder) => folder.directory === this.folder?.directory);
    await this.choose(kept ?? folders[chosen]);
  }

  async choose(folder) {
    const reading = ++this.reading;
    const other = folder.directory !== this.folder?.directory;
    this.folder = folder;
    this.copies.replaceChildren(...this.folders.map((known) => element("option", "", homeShort(known.directory))));
    this.copies.selectedIndex = this.folders.indexOf(folder);
    this.copies.hidden = this.folders.length < 2;
    let listing;
    try {
      listing = await invoke("folder_files", { directory: folder.directory });
    } catch (error) {
      if (reading !== this.reading) return;
      this.names = [];
      this.tree = treeOf([]);
      this.drawTree();
      this.say(`${error}`);
      return;
    }
    if (reading !== this.reading) return;
    this.cut = listing.cut;
    this.changes = new Map(folder.files.map((file) => [file.path, file]));
    // A deleted file is not in the folder any more: it keeps its line, for its diff.
    this.names = [...new Set([...listing.files, ...this.changes.keys()])];
    this.tree = treeOf(this.names);
    if (other) {
      this.open = new Set(folder.files.flatMap((file) => foldersTo(file.path)));
      this.shown = null;
      this.showsDiff = false;
    }
    if (this.shown === null || !this.names.includes(this.shown)) {
      this.shown = folder.files[0]?.path ?? null;
      this.cursor = this.shown;
    }
    this.drawTree();
    this.reveal();
    if (this.shown === null) this.say(this.names.length === 0 ? "no file in this folder" : "pick a file");
    else await this.read(!other);
  }

  focus() {
    this.list.focus();
  }

  // The tree, or what "find a file" keeps of it.
  drawTree() {
    const query = this.find.value.trim();
    const { rows, more } = query ? foundRows(this.names, query) : treeRows(this.tree, this.open);
    this.rows = rows;
    const nodes = rows.map((row, index) => this.rowNode(row, index));
    if (rows.length === 0 && query) nodes.push(element("p", "files-note", "no file has that name"));
    if (more > 0) nodes.push(element("p", "files-note", `${more} more: find a file by its name`));
    else if (this.cut) nodes.push(element("p", "files-note", "this folder has more files than shown here"));
    const top = this.list.scrollTop;
    this.list.replaceChildren(...nodes);
    this.list.scrollTop = top;
  }

  rowNode(row, index) {
    const node = element("div", `files-row ${row.type}`);
    node.dataset.index = index;
    node.style.setProperty("--depth", row.depth);
    node.setAttribute("role", "treeitem");
    node.title = row.path;
    if (row.type === "folder") {
      node.setAttribute("aria-expanded", `${row.open}`);
      node.append(icon("chevron"));
    }
    node.append(element("span", "files-name", row.name));
    const letter = row.type === "file" ? letterOf(this.changes.get(row.path)) : "";
    if (letter) {
      node.append(element("span", "files-letter", letter));
      node.classList.toggle("deleted", letter === "D");
    }
    node.classList.toggle("cursor-on", row.path === this.cursor);
    node.classList.toggle("selected", row.type === "file" && row.path === this.shown);
    node.setAttribute("aria-selected", `${row.path === this.cursor}`);
    return node;
  }

  // The line the keys are on, in sight.
  reveal() {
    this.list.querySelector(".cursor-on")?.scrollIntoView({ block: "nearest" });
  }

  press(row) {
    this.cursor = row.path;
    if (row.type === "folder") {
      this.fold(row, !row.open);
      return;
    }
    const other = row.path !== this.shown;
    this.shown = row.path;
    if (other) this.showsDiff = false;
    this.drawTree();
    this.reveal();
    if (other) this.read();
  }

  fold(row, opened) {
    if (opened) this.open.add(row.path);
    else this.open.delete(row.path);
    this.drawTree();
    this.reveal();
  }

  moveTo(index) {
    const row = this.rows[Math.min(Math.max(index, 0), this.rows.length - 1)];
    if (!row) return;
    if (row.type === "file") this.press(row);
    else {
      this.cursor = row.path;
      this.drawTree();
      this.reveal();
    }
  }

  onTreeKey(event) {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const at = this.rows.findIndex((row) => row.path === this.cursor);
    const row = this.rows[at];
    if (event.key === "ArrowDown") this.moveTo(at + 1);
    else if (event.key === "ArrowUp") this.moveTo(at === -1 ? 0 : at - 1);
    else if (event.key === "Home") this.moveTo(0);
    else if (event.key === "End") this.moveTo(this.rows.length - 1);
    else if (event.key === "ArrowRight" && row?.type === "folder") row.open ? this.moveTo(at + 1) : this.fold(row, true);
    else if (event.key === "ArrowLeft" && row?.type === "folder" && row.open) this.fold(row, false);
    else if (event.key === "ArrowLeft") {
      const parent = this.rows.findIndex((other) => other.type === "folder" && other.path === foldersTo(this.cursor ?? "").at(-1));
      if (parent !== -1) this.moveTo(parent);
    } else if (event.key === "Enter" && row) row.type === "folder" ? this.press(row) : this.text.focus();
    else if (event.key === "/") this.find.focus();
    else return;
    event.preventDefault();
  }

  onFindKey(event) {
    if (event.key === "Escape" && this.find.value !== "") {
      this.find.value = "";
      this.drawTree();
      this.reveal();
    } else if (event.key === "Escape") this.list.focus();
    else if (event.key === "ArrowDown" || event.key === "Enter") {
      this.list.focus();
      this.moveTo(0);
    } else return;
    event.preventDefault();
  }

  // A sentence in place of a file.
  say(text) {
    this.opening += 1;
    for (const node of [this.counts, this.copyPath, this.editor]) node.hidden = true;
    this.name.textContent = "";
    this.text.replaceChildren(element("p", "files-note", text));
  }

  // The file shown, or its diff; with `stay`, read again where it was scrolled.
  async read(stay = false) {
    const opening = ++this.opening;
    const name = this.shown;
    const { directory, base } = this.folder;
    const file = this.changes.get(name);
    const deleted = file?.kind.type === "deleted";
    const asDiff = file !== undefined && (deleted || this.showsDiff);
    const diff = file ? invoke("file_diff", { copy: directory, base, path: name, from: file.kind.from ?? null }) : Promise.resolve("");
    const [text, changed] = await Promise.allSettled([asDiff ? diff : invoke("folder_file", { directory, name }), diff]);
    if (opening !== this.opening) return;
    this.drawBar(name, file, deleted);
    const top = stay ? this.text.scrollTop : 0;
    if (text.status === "rejected") this.text.replaceChildren(element("p", "files-note", `${text.reason}`));
    else if (asDiff) this.text.replaceChildren(this.diffPage(text.value));
    else {
      const lines = changed.status === "fulfilled" ? changedLines(changed.value) : new Set();
      // Every line of a new file is new.
      this.text.replaceChildren(this.textPage(text.value, (line) => file?.kind.type === "added" || lines.has(line)));
    }
    this.text.scrollTop = top;
  }

  drawBar(name, file, deleted) {
    this.name.textContent = file?.kind.type === "renamed" ? `${file.kind.from} → ${name}` : name;
    this.name.title = wholePath(this.folder.directory, name);
    this.counts.hidden = file === undefined;
    if (file) {
      const binary = file.added === null || file.removed === null;
      this.counts.replaceChildren(...(binary ? ["binary"] : [element("span", "change-added", `+${file.added}`), " ", element("span", "change-removed", `−${file.removed}`)]));
      this.counts.title = this.showsDiff || deleted ? "show the file" : "show what changed";
      this.counts.disabled = deleted;
      this.counts.classList.toggle("on", this.showsDiff && !deleted);
    }
    this.copyPath.hidden = false;
    this.editor.hidden = deleted;
  }

  // A node per line, one by one: a spread of tens of thousands passes the engine's limit on arguments.
  // `changed(number)` says whether a line is marked.
  textPage(text, changed) {
    if (text === "") return element("p", "files-note", "this file is empty");
    const page = element("div", "files-lines numbered");
    linesOf(text).forEach((line, index) => page.append(element("div", changed(index + 1) ? "changed" : "", line || " ")));
    return page;
  }

  diffPage(diff) {
    if (diff === "") return element("p", "files-note", "nothing changed in this file any more");
    const lines = linesOf(diff);
    const classes = diffClasses(lines);
    const page = element("div", "files-lines");
    lines.forEach((line, index) => page.append(element("div", classes[index], line || " ")));
    return page;
  }

  async copy() {
    try {
      await navigator.clipboard.writeText(wholePath(this.folder.directory, this.shown));
    } catch (error) {
      this.onError(`cannot copy: ${error}`);
      return;
    }
    this.copyPath.textContent = "copied";
    clearTimeout(this.copied);
    this.copied = setTimeout(() => (this.copyPath.textContent = "copy path"), COPIED_SHOWN);
  }

  // Kept with its session: the file open and the folders unfolded come back with it.
  get stays() {
    return true;
  }

  // No terminal here: the theme reaches it through the pane's variables.
  paint() {}

  dispose() {
    clearTimeout(this.copied);
    this.reading += 1;
    this.opening += 1;
    this.element.remove();
  }
}
