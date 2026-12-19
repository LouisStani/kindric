// The files sessions kept for the user, the newest first, each with its group, under a bar of the
// groups that keeps one of them in the list (decisions 706, 707): those of a project in a window
// here, those of one session in its pane (artifacts-view.js). Rust owns the files (artifacts.rs):
// every change is a command, and this module draws what it reads back.

import { imageType } from "./panes.js";
import { ArtifactViewer } from "./artifact-viewer.js";
import { nearestShown } from "./artifact-zoom.js";
import { addTarget, chipIndex, drawnFrom, groupChips, groupInPlay, groupLabel, keptBy, newestFirst } from "./artifacts-board.js";

const { invoke, convertFileSrc } = window.__TAURI__.core;
// The protocol Rust serves a kept HTML file by (artifact_page.rs).
const PAGE_SCHEME = "kdpage";
// The preview in the list runs no script at all: a page that animates would run in every row.
const PREVIEW_SANDBOX = "";

const HINT = "a add · enter open · ← → group · m move · n new group · r rename · del delete · shift+del delete the group";
// The keys of the viewer, by what it shows.
const VIEW_HINTS = {
  image: "← → file · wheel + - zoom · 0 fit · 1 real size · double click both · c compare · ctrl+c copy · o open · m move · del delete · esc list",
  compare: "← → the image on the right · wheel + - zoom both · 0 fit · 1 real size · ctrl+c copy, o open, del delete the right one · c esc one image",
  page: "the keys go to the page · alt+← → file · ctrl+wheel, ctrl + - 0 zoom · esc list",
  pdf: "← → file · o open · m move · del delete · esc list · a click in the PDF gives it the keys, its links open only outside kindric",
  text: "← → file · ↑ ↓ scroll · + - 0 size · ctrl+c copy · o open · m move · del delete · esc list",
};
// A press that moves less than this is a click, not a drag.
const DRAG_PIXELS = 5;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

// A row is a file ({ type: "file", group, name, … }).
function sameRow(one, other) {
  return one !== null && other !== null && one.type === other.type && one.group === other.group && one.name === other.name;
}

function when(seconds) {
  if (!seconds) return "";
  return new Date(seconds * 1000).toLocaleString([], { dateStyle: "short", timeStyle: "short" });
}

// The list and the viewer, in `root`, which takes the keys; `body`, `hint` and `add` are its parts.
export class ArtifactsBoard {
  constructor({ root, body, hint, add }, { onError }) {
    this.root = root;
    this.body = body;
    this.hint = hint;
    this.onError = onError;
    // Text of the list: its keys, and what it says when it is empty.
    this.keys = HINT;
    this.empty = "nothing kept yet: sessions keep the files you ask for with keep_artifact, or press a to add one";
    this.project = null;
    this.closed = null;
    this.blocks = [];
    // The groups the bar shows, of those of `blocks` a file can move to.
    this.shown = [];
    // The chips of the bar, and the one chosen: its files are the rows.
    this.chips = [];
    this.chip = null;
    // Every file, the newest first, and those the chip keeps.
    this.files = [];
    this.rows = [];
    // What the confirmation is about: { type: "file", … } or { type: "group", group }.
    this.confirming = null;
    this.selected = 0;
    // "list", or a step over it: "view", "move", "name", "confirm".
    this.mode = "list";
    // True while a file is shown over the whole root, the steps asked over it included.
    this.viewing = false;
    this.viewer = new ArtifactViewer({
      load: (file) => this.thumbnail(file),
      address: (file) => this.pageUrl(file),
      read: (file) => invoke("artifact_text", this.args({ group: file.group, name: file.name })),
      thumb: (file) => this.picture(file),
      on: {
        show: (file) => this.showFile(file),
        back: () => this.back(),
        open: () => this.openOutside(this.currentFile()),
        move: () => this.startMove(),
        remove: () => this.startDelete(false),
        error: onError,
      },
    });
    // The list drawn and the rows it shows: moving the selection keeps it, and its page previews.
    this.list = null;
    this.listRows = null;
    // Loads a page's preview once its row comes into view.
    this.previews = null;
    this.choices = [];
    this.choice = 0;
    this.naming = null;
    this.thumbnails = new Map();
    // The names of the files found new since this opening: they stay marked while it lasts, moved or
    // not, though Rust no longer counts them as new.
    this.fresh = new Set();
    // Those Rust still counts as new.
    this.unseen = false;
    // What the list is drawn from, as a text: read again and the same, it is not drawn again.
    this.drawn = null;
    // The files changed while a step or a file covered the list: it is read again once back on it.
    this.late = false;
    this.request = 0;
    // True while the system's file picker is open: a second press does not open another one.
    this.adding = false;
    // The groups made here: they show though they are empty.
    this.made = new Set();
    add.onclick = () => this.add();
    root.addEventListener("keydown", (event) => this.onKey(event));
  }

  // What this opening shows as new is no longer new for the bar and the overview.
  async markSeen() {
    if (!this.unseen) return;
    this.unseen = false;
    try {
      await invoke("artifacts_seen", this.args({}));
    } catch (error) {
      this.onError(`artifacts still shown as new: ${error}`);
    }
  }

  // Every command takes the place of the files: a project, and a closed group or null.
  args(extra) {
    return { project: this.project, closed: this.closed, ...extra };
  }

  // The groups of `blocks` the bar shows.
  groupsShown(blocks) {
    return blocks;
  }

  // The keys reach the board only while its root has the focus (a form takes it to type a name).
  takeKeys() {
    this.root.focus({ preventScroll: true });
  }

  current() {
    return this.rows[this.selected] ?? null;
  }

  // The file chosen, or null when the list is empty.
  currentFile() {
    return this.current();
  }

  // Reads the files again; `keep` is the file to select afterwards, if it is still there.
  async reload(keep) {
    const request = ++this.request;
    const fromList = this.mode === "list";
    let blocks;
    try {
      blocks = await invoke("artifacts_view", this.args({}));
    } catch (error) {
      if (request !== this.request) return;
      this.leaveViewer();
      this.body.replaceChildren(element("p", "muted", `${error}`));
      return;
    }
    if (request !== this.request) return;
    // The user opened a file or a step meanwhile: not taken away from them.
    if (fromList && this.mode !== "list") {
      this.late = true;
      return;
    }
    for (const file of blocks.flatMap((block) => block.files)) {
      if (!file.new) continue;
      this.unseen = true;
      this.fresh.add(file.name);
    }
    this.blocks = blocks;
    this.shown = this.groupsShown(blocks);
    const drawn = `${drawnFrom(this.shown)} ${JSON.stringify([...this.fresh])}`;
    if (drawn === this.drawn) {
      if (fromList && this.list && this.body.contains(this.list)) return;
    } else {
      this.drawn = drawn;
      this.files = newestFirst(this.shown);
      this.chips = groupChips(this.shown);
      this.chip = this.chips[chipIndex(this.chips, this.chip)];
      this.rows = keptBy(this.files, this.chip);
    }
    const found = keep === null ? -1 : this.rows.findIndex((row) => sameRow(row, keep));
    this.selected = found >= 0 ? found : Math.min(this.selected, Math.max(this.rows.length - 1, 0));
    this.mode = "list";
    // Moved or deleted from the viewer: it goes on with the file there, or the nearest one.
    const next = this.viewing ? nearestShown(this.rows, this.selected) : -1;
    if (next >= 0) {
      this.selected = next;
      this.mode = "view";
    } else this.leaveViewer();
    this.render();
  }

  // What changed while the list was covered.
  readAgain() {
    return this.reload(this.current());
  }

  // ← → : the next or previous chip; the list keeps its files, the newest first.
  moveChip(step) {
    if (this.chips.length === 0) return;
    const at = this.chips.indexOf(this.chip);
    this.chip = this.chips[(at + step + this.chips.length) % this.chips.length];
    this.rows = keptBy(this.files, this.chip);
    this.selected = 0;
    this.render();
  }

  render() {
    this.hint.textContent = this.mode === "list" ? this.keys : "esc back";
    if (this.mode !== "name") this.takeKeys();
    if (this.mode === "view") return this.renderView();
    if (this.mode === "move") return this.renderChoices();
    if (this.mode === "name") return this.renderNaming();
    if (this.mode === "confirm") return this.renderConfirm();
    this.renderList();
  }

  renderList() {
    if (this.files.length === 0 && this.chips.length <= 2) {
      this.body.replaceChildren(element("p", "muted artifacts-empty", this.empty));
      return;
    }
    if (this.list && this.listRows === this.rows && this.body.contains(this.list)) {
      [...this.list.children].forEach((row, index) => row.classList.toggle("selected", index === this.selected));
    } else {
      this.previews?.disconnect();
      this.previews = new IntersectionObserver((seen) => this.loadPreviews(seen));
      const list = element("ol", "artifacts-list");
      this.rows.forEach((row, index) => list.append(this.item(row, index)));
      if (this.rows.length === 0) list.append(element("li", "artifact muted", `nothing in ${this.chip.label}: m moves a file here, or a adds one`));
      const top = this.list?.scrollTop ?? 0;
      this.body.replaceChildren(this.chipBar(), list);
      list.scrollTop = top;
      this.list = list;
      this.listRows = this.rows;
    }
    this.list.querySelector(".selected")?.scrollIntoView({ block: "nearest" });
  }

  // The groups, empty ones included: a click keeps one in the list, a file dropped on one moves
  // there ("all" takes no file).
  chipBar() {
    const bar = element("div", "artifacts-chips");
    bar.setAttribute("role", "tablist");
    for (const chip of this.chips) {
      const button = element("button", "artifacts-chip", chip.label);
      button.type = "button";
      button.tabIndex = -1;
      button.setAttribute("role", "tab");
      button.setAttribute("aria-selected", String(chip === this.chip));
      button.classList.toggle("selected", chip === this.chip);
      button.append(element("span", "artifacts-chip-count", ` ${chip.count}`));
      if (!chip.all) button.dataset.group = chip.group ?? "";
      button.onclick = () => this.moveChip(this.chips.indexOf(chip) - this.chips.indexOf(this.chip));
      bar.append(button);
    }
    return bar;
  }

  item(file, index) {
    const row = element("li", "artifact");
    row.classList.toggle("selected", index === this.selected);
    const thumb = element("span", "artifact-thumb", file.shown === "image" ? "" : (file.name.split(".").pop() || "file").slice(0, 4));
    if (file.shown === "image") this.picture(file).then((image) => image && thumb.replaceChildren(image));
    if (file.shown === "page") {
      thumb.pageFile = file;
      this.previews.observe(thumb);
    }
    row.append(thumb, element("span", "artifact-name", file.name));
    if (this.fresh.has(file.name)) row.append(element("span", "artifact-new", "new"));
    row.append(element("span", file.group === null ? "artifact-group-name unsorted" : "artifact-group-name", groupLabel(file.group)));
    row.append(element("span", "artifact-date", when(file.modified)));
    row.title = file.group ? `${file.group}/${file.name}` : file.name;
    row.onclick = () => {
      this.selected = index;
      this.openFile(file);
    };
    row.onmousedown = (event) => this.drag(event, row, file);
    return row;
  }

  async thumbnail(file) {
    const key = `${file.group ?? ""}/${file.name}`;
    if (!this.thumbnails.has(key)) {
      this.thumbnails.set(
        key,
        invoke("artifact_bytes", this.args({ group: file.group, name: file.name })).then(
          (bytes) => URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: imageType(file.name) })),
          () => null,
        ),
      );
    }
    return this.thumbnails.get(key);
  }

  loadPreviews(seen) {
    for (const entry of seen) {
      if (!entry.isIntersecting) continue;
      this.previews.unobserve(entry.target);
      this.preview(entry.target, entry.target.pageFile);
    }
  }

  // On an error the thumbnail keeps its "html".
  async preview(thumb, file) {
    const frame = await this.picture(file);
    if (frame === null) return;
    thumb.classList.add("page-preview");
    thumb.replaceChildren(frame);
  }

  // What a small box shows of `file`: the image, or the page itself, drawn at a window's size and
  // shrunk by the style; null for any other file, or one that cannot be read.
  async picture(file) {
    if (file.shown === "image") {
      const url = await this.thumbnail(file);
      return url && Object.assign(element("img"), { src: url, alt: "" });
    }
    if (file.shown !== "page") return null;
    const frame = element("iframe", "artifact-preview");
    frame.setAttribute("sandbox", PREVIEW_SANDBOX);
    frame.setAttribute("aria-hidden", "true");
    frame.tabIndex = -1;
    frame.inert = true;
    try {
      frame.src = await this.pageUrl(file);
    } catch {
      return null;
    }
    return frame;
  }

  // Where the protocol serves `file`: built here, as convertFileSrc would also encode the slash.
  async pageUrl(file) {
    const folder = await invoke("artifact_page_folder", this.args({ group: file.group, name: file.name }));
    return `${convertFileSrc("", PAGE_SCHEME)}${folder}/${encodeURIComponent(file.name)}`;
  }

  async forgetThumbnails() {
    const urls = await Promise.all(this.thumbnails.values());
    for (const url of urls) if (url) URL.revokeObjectURL(url);
    this.thumbnails.clear();
  }

  renderView() {
    const file = this.currentFile();
    if (!file) return;
    this.viewer.ask(null);
    // In the page first: the viewer measures its stage.
    if (!this.body.contains(this.viewer.root)) this.body.replaceChildren(this.viewer.root);
    this.viewer.show(
      this.rows.filter((row) => row.shown !== "other"),
      file,
    );
    this.hint.textContent = VIEW_HINTS[this.viewer.comparing ? "compare" : file.shown];
  }

  // A file over the whole root; the list comes back with it selected.
  showFile(file) {
    this.selected = this.rows.indexOf(file);
    this.viewing = true;
    this.root.classList.add("viewing");
    this.mode = "view";
    this.render();
  }

  leaveViewer() {
    this.viewing = false;
    this.root.classList.remove("viewing");
    this.viewer.clear();
  }

  // What a step asks: over the file shown, else in place of the list.
  place(content) {
    if (this.viewing) this.viewer.ask(content);
    else this.body.replaceChildren(content);
  }

  renderChoices() {
    const file = this.currentFile();
    const list = element("ol", "artifacts-list");
    list.append(element("li", "artifact-group", `move ${file.name} to`));
    this.choices.forEach((choice, index) => {
      const row = element("li", "artifact", choice.label);
      row.classList.toggle("selected", index === this.choice);
      row.onclick = () => {
        this.choice = index;
        this.chooseTarget();
      };
      list.append(row);
    });
    this.place(list);
  }

  renderNaming() {
    const form = element("form", "artifact-naming");
    const label = element("label", "", this.naming.label);
    const input = Object.assign(element("input"), { value: this.naming.value, spellcheck: false, autocomplete: "off" });
    label.append(input);
    form.append(label);
    form.onsubmit = (event) => {
      event.preventDefault();
      this.submitName(input.value);
    };
    this.place(form);
    input.focus();
    input.select();
  }

  renderConfirm() {
    const about = this.confirming;
    const text =
      about.type === "file"
        ? `delete ${about.name}? enter deletes it, esc keeps it`
        : `remove the group ${about.group}${this.session ? " from the whole project" : ""}? its files go back to unsorted. enter removes it, esc keeps it`;
    this.place(element("p", "artifact-confirm", text));
  }

  // From a step over a file, back to the file; from two images, to one; from anything else, back to
  // the list.
  back() {
    if (this.mode === "view" && this.viewer.comparing) return this.viewer.compare();
    if (this.viewing && this.mode !== "view") this.mode = "view";
    else {
      this.leaveViewer();
      this.mode = "list";
    }
    this.render();
    if (this.mode !== "list" || !this.late) return;
    this.late = false;
    return this.readAgain();
  }

  async run(command, extra, keep) {
    try {
      await invoke(command, this.args(extra));
    } catch (error) {
      this.onError(`${error}`);
    }
    await this.reload(keep);
  }

  // Files chosen in the system's picker are copied into the group of the chip chosen, or into
  // unsorted under "all"; the first one is selected afterwards.
  async add() {
    if (this.adding || this.mode !== "list") return;
    this.adding = true;
    const group = addTarget(this.chip);
    let added = { names: [], errors: [] };
    try {
      added = await invoke("add_artifacts", this.args({ group }));
    } catch (error) {
      added.errors = [`${error}`];
    } finally {
      this.adding = false;
    }
    if (added.errors.length > 0) this.onError(added.errors.join(" · "));
    const first = added.names.length > 0 ? { type: "file", group, name: added.names[0] } : this.current();
    await this.reload(first);
  }

  async openFile(file) {
    if (file.shown === "other") await this.openOutside(file);
    else this.showFile(file);
  }

  // With the app the system gives it.
  async openOutside(file) {
    if (!file) return;
    try {
      await invoke("open_artifact", this.args({ group: file.group, name: file.name }));
    } catch (error) {
      this.onError(`${error}`);
    }
  }

  startMove() {
    const file = this.currentFile();
    if (!file) return;
    const groups = this.blocks.map((block) => block.name).filter((name) => name !== file.group);
    this.choices = [...groups.map((name) => ({ label: name ?? "unsorted", group: name })), { label: "new group…", create: true }];
    this.choice = 0;
    this.mode = "move";
    this.render();
  }

  chooseTarget() {
    const target = this.choices[this.choice];
    const file = this.currentFile();
    if (!target || !file) return;
    if (target.create) {
      this.startNaming("new group for this file", "", { moveFile: file });
      return;
    }
    this.moveFile(file, target.group);
  }

  moveFile(file, to) {
    if (file.group === to) return this.back();
    return this.run("move_artifact", { group: file.group, name: file.name, to }, { ...file, group: to });
  }

  startNaming(label, value, purpose) {
    this.naming = { label, value, ...purpose };
    this.mode = "name";
    this.render();
  }

  async submitName(text) {
    const name = text.trim();
    const naming = this.naming;
    if (!name) return this.back();
    if (naming.rename !== undefined) {
      this.made.add(name);
      // The chip of the group renamed stays chosen under its new name.
      if (!this.chip?.all && this.chip?.group === naming.rename) this.chip = { ...this.chip, group: name };
      return this.run("rename_artifact_group", { from: naming.rename, to: name }, this.current() && { ...this.current(), group: this.current().group === naming.rename ? name : this.current().group });
    }
    try {
      await invoke("create_artifact_group", this.args({ group: name }));
    } catch (error) {
      this.onError(`${error}`);
      return this.reload(this.current());
    }
    this.made.add(name);
    if (naming.moveFile) return this.run("move_artifact", { group: naming.moveFile.group, name: naming.moveFile.name, to: name }, { ...naming.moveFile, group: name });
    await this.reload(this.current());
  }

  // The group of the chip chosen, else the selected file's. "unsorted" is not a group.
  startRename() {
    const group = groupInPlay(this.chip, this.currentFile());
    if (group === null) {
      this.onError("choose a group, or a file of a group, to rename it");
      return;
    }
    this.startNaming(`rename the group ${group}`, group, { rename: group });
  }

  // Delete asks first: the selected file, or with shift the group of the chip chosen.
  startDelete(group) {
    const file = this.currentFile();
    if (group) {
      if (this.chip.all || this.chip.group === null) {
        this.onError("choose a group with ← →, then shift+del to delete it");
        return;
      }
      this.confirming = { type: "group", group: this.chip.group };
    } else if (file) this.confirming = file;
    else return;
    this.mode = "confirm";
    this.render();
  }

  // A file follows the mouse and drops on a chip of the bar; a press that does not move is a click.
  drag(event, row, file) {
    if (event.button !== 0 || this.mode !== "list") return;
    const startX = event.clientX;
    const startY = event.clientY;
    let dragging = false;
    let target = null;
    const move = (moved) => {
      if (!dragging && Math.hypot(moved.clientX - startX, moved.clientY - startY) < DRAG_PIXELS) return;
      dragging = true;
      row.classList.add("dragging");
      const head = document.elementFromPoint(moved.clientX, moved.clientY)?.closest(".artifacts-chip[data-group]");
      if (head !== target) {
        target?.classList.remove("drop-target");
        target = head ?? null;
        target?.classList.add("drop-target");
      }
    };
    const release = () => {
      document.removeEventListener("mousemove", move);
      document.removeEventListener("mouseup", release);
      row.classList.remove("dragging");
      target?.classList.remove("drop-target");
      if (!dragging) return;
      // The click that ends a drag does not open the file.
      row.onclick = null;
      if (target) this.moveFile(file, target.dataset.group === "" ? null : target.dataset.group);
      else this.render();
    };
    document.addEventListener("mousemove", move);
    document.addEventListener("mouseup", release);
  }

  onKey(event) {
    // With ctrl, alt or cmd, only the viewer has keys: the others are the shortcuts of kindric.
    if (this.mode !== "view" && (event.ctrlKey || event.metaKey || event.altKey)) return;
    if (this.mode === "name") {
      if (event.key === "Escape") {
        event.preventDefault();
        this.back();
      }
      return;
    }
    if (event.key === "Escape") {
      if (this.mode === "list") return;
      event.preventDefault();
      this.back();
      return;
    }
    const handled = this.mode === "list" ? this.onListKey(event.key, event.shiftKey) : this.mode === "view" ? this.onViewKey(event) : this.onStepKey(event.key);
    if (handled) {
      event.preventDefault();
      event.stopPropagation();
    }
  }

  onListKey(key, shift) {
    const file = this.currentFile();
    if (key === "ArrowDown" || key === "ArrowUp") {
      const step = key === "ArrowDown" ? 1 : -1;
      this.selected = Math.min(Math.max(this.selected + step, 0), Math.max(this.rows.length - 1, 0));
      this.render();
    } else if (key === "ArrowLeft" || key === "ArrowRight") this.moveChip(key === "ArrowRight" ? 1 : -1);
    else if (key === "Enter" && file) this.openFile(file);
    else if (key === "a") this.add();
    else if (key === "m" && file) this.startMove();
    else if (key === "n") this.startNaming("new group", "", {});
    else if (key === "r") this.startRename();
    else if (key === "Delete" || key === "Backspace") this.startDelete(shift);
    else return false;
    return true;
  }

  onViewKey({ key, code, ctrlKey, metaKey, altKey, shiftKey }) {
    const command = ctrlKey || metaKey;
    // Ctrl+Shift+0 to 9 go to the tabs.
    if (command && shiftKey && code.startsWith("Digit")) return false;
    if (altKey) {
      if (command || (key !== "ArrowLeft" && key !== "ArrowRight")) return false;
      this.viewer.step(key === "ArrowLeft" ? -1 : 1);
      return true;
    }
    if (command && key.toLowerCase() === "c") {
      this.viewer.copy();
      return true;
    }
    // With or without ctrl. The place of the key too: a French keyboard types its digits with shift.
    if (key === "+" || key === "=") this.viewer.zoom("zoomIn");
    else if (key === "-") this.viewer.zoom("zoomOut");
    else if (key === "0" || code === "Digit0") this.viewer.zoom("whole");
    else if (command) return false;
    else if (key === "1" || code === "Digit1") this.viewer.zoom("realSize");
    else if (key === "ArrowLeft") this.viewer.step(-1);
    else if (key === "ArrowRight") this.viewer.step(1);
    else if (this.viewer.scroll(key)) return true;
    else if (key === "c") this.viewer.compare();
    else if (key === "o") this.openOutside(this.currentFile());
    else if (key === "m") this.startMove();
    else if (key === "Delete" || key === "Backspace") this.startDelete(false);
    else if (key === "Enter" || key === " ") this.back();
    else return false;
    return true;
  }

  onStepKey(key) {
    if (this.mode === "move" && (key === "ArrowDown" || key === "ArrowUp")) {
      const step = key === "ArrowDown" ? 1 : -1;
      this.choice = Math.min(Math.max(this.choice + step, 0), this.choices.length - 1);
      this.render();
    } else if (this.mode === "move" && key === "Enter") this.chooseTarget();
    else if (this.mode === "confirm" && key === "Enter") {
      const about = this.confirming;
      if (about.type === "file") this.run("delete_artifact", { group: about.group, name: about.name }, null);
      else this.run("remove_artifact_group", { group: about.group }, null);
    } else return false;
    return true;
  }
}

// Those of a project, in the window of Ctrl+Shift+A.
export class ArtifactsWindow extends ArtifactsBoard {
  constructor(dialog, { onError, onClose }) {
    const part = (name) => dialog.querySelector(`.artifacts-${name}`);
    super({ root: dialog, body: part("body"), hint: part("hint"), add: part("add") }, { onError });
    this.dialog = dialog;
    this.title = part("title");
    this.keys = `${HINT} · esc close`;
    // Escape closes the window only from the list: a step over it goes back to the list first.
    dialog.addEventListener("cancel", (event) => {
      if (this.mode === "list") return;
      event.preventDefault();
      this.back();
    });
    dialog.addEventListener("close", () => {
      this.leaveViewer();
      this.forgetThumbnails();
      onClose();
    });
  }

  // `project` is the folder of a project, null for "other"; `closed`, the closed group whose
  // artifacts to show, null for those of the open accounts.
  async open(project, label, closed = null) {
    this.project = project;
    this.closed = closed;
    this.selected = 0;
    this.chip = null;
    this.mode = "list";
    this.leaveViewer();
    this.title.textContent = closed ? `artifacts · ${label} · ${closed}` : `artifacts · ${label}`;
    this.body.replaceChildren();
    this.fresh = new Set();
    this.unseen = false;
    this.drawn = null;
    this.late = false;
    this.dialog.showModal();
    await this.reload(null);
    await this.markSeen();
  }
}
