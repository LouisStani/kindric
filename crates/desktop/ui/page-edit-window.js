// kindric's window « a page to change » (decisions 820, 821): a session called the `edit_page` tool
// of kindric's MCP server with an HTML file. The page is on the left, in a sandboxed frame as the
// artifacts'; on the right, what is selected, then the changes, as the session will read them.
// Nothing goes to the session but by the buttons of this window.

import { Edits, elementFrom, nudged, outcomeOf, pageLine, paletteFrom, rowOf } from "./page-edit-board.js";

const { invoke, convertFileSrc } = window.__TAURI__.core;

const PAGE_SCHEME = "kdpage";
const PAGE_SANDBOX = "allow-scripts allow-forms";

// The window opens by itself, maybe while the user types in a session: a key meant for the session
// must not close it.
const KEYS_AFTER_MS = 800;

const COLORS = new Set(["color", "background-color"]);
const NAMES = { color: "text color", "background-color": "background", "font-size": "text size", padding: "padding", margin: "margin", gap: "gap", width: "width", height: "height" };

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, run, { key, className = "" } = {}) {
  const node = element("button", `add-button ${className}`.trim(), text);
  node.type = "button";
  if (key) node.append(element("span", "add-key", key));
  node.addEventListener("click", run);
  return node;
}

function field(tag, className, label, value) {
  const node = element(tag, className);
  node.value = value;
  node.spellcheck = false;
  node.autocomplete = "off";
  node.setAttribute("aria-label", label);
  return node;
}

export class PageEditWindow {
  // `context()`: the sessions of the window, and whether the window « a session wants to add » is
  // open: the keys are its own then, and this one waits for it to close before it opens.
  constructor(dialog, { context }) {
    this.dialog = dialog;
    this.context = context;
    this.current = null;
    this.opening = false;
    // Requests already answered whose files are not gone yet: not shown again.
    this.answered = new Set();
    dialog.addEventListener("cancel", (event) => event.preventDefault());
    document.addEventListener("keydown", (event) => this.dialog.open && !this.context().covered && this.onKey(event));
    window.addEventListener("message", (event) => {
      if (this.current && event.source === this.current.frame.contentWindow && event.data?.by === "kindric:page") this.onPage(event.data);
    });
  }

  // The pages waiting, read every second: shows the oldest, and closes the one its session no
  // longer waits for, unless the user changed something on it: they read why first.
  async setRequests(requests) {
    const ids = new Set(requests.map((request) => request.id));
    for (const id of this.answered) if (!ids.has(id)) this.answered.delete(id);
    if (this.current && !ids.has(this.current.request.id)) {
      if (this.current.edits.done.length === 0) this.close();
      else if (!this.current.gone) {
        this.current.gone = true;
        this.say("the session stopped waiting: these changes cannot be sent any more.");
        this.renderFoot();
      }
    }
    if (this.current || this.opening || this.context().covered) return;
    const next = requests.find((request) => !this.answered.has(request.id));
    if (next) await this.open(next);
  }

  async open(request) {
    this.opening = true;
    try {
      const folder = await invoke("page_edit_folder", { session: request.session_id, id: request.id });
      const frame = element("iframe", "page-edit-frame");
      frame.setAttribute("sandbox", PAGE_SANDBOX);
      frame.title = "the page to change";
      frame.src = `${convertFileSrc("", PAGE_SCHEME)}${folder}/${encodeURIComponent(request.path.split(/[\\/]/).at(-1))}?edit`;
      this.current = { request, frame, edits: new Edits(), selected: null, palette: [], editing: true, ready: false, leaving: false, gone: false };
      this.openedAt = Date.now();
      this.build();
      this.dialog.showModal();
      frame.focus();
    } finally {
      this.opening = false;
    }
  }

  close() {
    this.current = null;
    this.dialog.close();
    this.dialog.replaceChildren();
  }

  tell(message) {
    this.current.frame.contentWindow?.postMessage({ ...message, to: "kindric:page" }, "*");
  }

  build() {
    const { request, frame } = this.current;
    const head = element("header", "page-edit-head");
    const who = element("p", "add-who");
    who.append(element("span", "add-dot"), element("span", "", pageLine(request, this.context().sessions)));
    this.modes = element("div", "page-edit-modes");
    head.append(who, this.modes);
    const body = element("div", "page-edit-body");
    const panel = element("aside", "page-edit-panel");
    this.chosen = element("section", "page-edit-chosen");
    this.list = element("section", "page-edit-changes");
    this.note = field("textarea", "page-edit-field page-edit-note", "anything else for the session", "");
    this.note.placeholder = "anything else…";
    this.note.rows = 2;
    this.note.addEventListener("input", () => this.renderFoot());
    this.notice = element("p", "page-edit-notice");
    this.notice.setAttribute("role", "status");
    this.foot = element("footer", "page-edit-foot");
    panel.append(this.chosen, this.list, this.note, this.notice, this.foot);
    body.append(frame, panel);
    const parts = [head, body];
    if (request.note) parts.splice(1, 0, element("p", "add-why", request.note));
    this.dialog.replaceChildren(...parts);
    this.renderModes();
    this.renderChosen();
    this.renderChanges();
  }

  say(text) {
    this.notice.textContent = text;
  }

  renderModes() {
    const { editing } = this.current;
    const choice = (name, wanted, title) => {
      const node = button(name, () => this.setEditing(wanted), { className: editing === wanted ? "page-edit-on" : "" });
      node.setAttribute("aria-pressed", String(editing === wanted));
      node.title = title;
      return node;
    };
    this.modes.replaceChildren(choice("use", false, "clicks work as in the real page"), choice("edit", true, "clicks select an element"), element("span", "add-key", "F2"));
  }

  setEditing(editing) {
    this.current.editing = editing;
    this.tell({ act: "mode", editing });
    this.renderModes();
    this.renderChosen();
    this.current.frame.focus();
  }

  // What is selected, with what can be changed on it.
  renderChosen() {
    const { selected, editing, edits, palette } = this.current;
    if (!selected || !editing) {
      const hint = editing ? "Click something on the page to change it or comment it. F2 uses the page as it works: open a menu there, then come back to change it." : "The page works as the real one. F2 goes back to changing it.";
      this.chosen.replaceChildren(element("p", "page-edit-empty", hint));
      return;
    }
    const path = element("p", "page-edit-path");
    for (const step of selected.path) {
      const up = element("button", "page-edit-step", step.name);
      up.type = "button";
      up.addEventListener("click", () => this.tell({ act: "select", id: step.id }));
      path.append(up, element("span", "", " › "));
    }
    path.append(element("strong", "", selected.name));
    const parts = [path];
    if (selected.text !== null) {
      const text = field("textarea", "page-edit-field page-edit-text", "text", selected.text);
      text.rows = Math.min(4, Math.ceil(selected.text.length / 34) || 1);
      this.follows(text, (value) => this.ask("text", { value }));
      parts.push(this.labelled("text", text));
    }
    const comment = field("textarea", "page-edit-field page-edit-comment", "comment for the session", edits.commentOf(selected.id));
    comment.placeholder = "what should change here…";
    comment.rows = 2;
    this.follows(comment, (value) => {
      edits.comment(selected, value.trim());
      this.renderChanges();
      return true;
    });
    parts.push(this.labelled("comment", comment));
    for (const [property, value] of Object.entries(selected.styles)) {
      const input = field("input", "page-edit-field", NAMES[property] ?? property, value);
      this.follows(input, (wanted) => this.ask("style", { property, value: wanted.trim() }, property));
      input.addEventListener("keydown", (event) => {
        if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
        const next = nudged(input.value, (event.key === "ArrowUp" ? 1 : -1) * (event.shiftKey ? 10 : 1));
        if (next === null) return;
        event.preventDefault();
        input.value = next;
        input.dispatchEvent(new Event("input"));
      });
      parts.push(this.labelled(NAMES[property] ?? property, input));
      if (COLORS.has(property)) parts.push(this.swatches(input, palette));
    }
    const order = element("div", "page-edit-order");
    const earlier = button("earlier", () => this.move(-1), { key: "←" });
    const later = button("later", () => this.move(1), { key: "→" });
    const remove = button("remove", () => this.remove(), { key: "del" });
    earlier.disabled = !selected.earlier;
    later.disabled = !selected.later;
    remove.disabled = !selected.removable;
    order.append(earlier, later, remove);
    parts.push(order);
    this.chosen.replaceChildren(...parts);
  }

  labelled(name, input) {
    const label = element("label", "page-edit-row");
    label.append(element("span", "", name), input);
    return label;
  }

  // The colors the page already uses.
  swatches(input, palette) {
    const row = element("div", "page-edit-swatches");
    for (const { value, color } of palette) {
      const swatch = element("button", "page-edit-swatch");
      swatch.type = "button";
      swatch.title = value;
      swatch.setAttribute("aria-label", value);
      swatch.style.background = color;
      swatch.addEventListener("click", () => {
        this.current.edits.settle();
        input.value = value;
        input.dispatchEvent(new Event("input"));
        this.current.edits.settle();
      });
      row.append(swatch);
    }
    return row;
  }

  // The page follows the field while the user types; leaving it ends the change.
  follows(input, run) {
    input.addEventListener("input", () => run(input.value));
    input.addEventListener("change", () => this.current?.edits.settle());
  }

  ask(act, message, property) {
    const { selected, edits } = this.current;
    if (selected) this.tell({ act, id: selected.id, n: edits.next(act, selected.id, property), ...message });
  }

  move(step) {
    const { selected } = this.current;
    if (step < 0 ? selected?.earlier : selected?.later) this.ask("move", { step });
  }

  remove() {
    if (this.current.selected?.removable) this.ask("remove", {});
  }

  undo() {
    const { edits, selected } = this.current;
    const last = edits.undo();
    if (!last) return;
    if (last.act === "comment") this.renderChosen();
    else this.tell({ act: "undo", n: last.n });
    if (last.act === "remove" && !selected) this.tell({ act: "select", id: last.id });
    this.renderChanges();
  }

  onPage(data) {
    const current = this.current;
    if (data.kind === "ready") {
      if (current.ready) {
        current.edits = new Edits();
        current.selected = null;
        this.say("the page loaded itself again: the changes made on it are gone.");
      }
      current.ready = true;
      current.palette = paletteFrom(data.palette);
      this.tell({ act: "mode", editing: current.editing });
      this.renderChosen();
      this.renderChanges();
    } else if (data.kind === "selected") {
      current.selected = elementFrom(data.element);
      current.edits.settle();
      this.renderChosen();
    } else if (data.kind === "changed") {
      current.edits.add(data);
      this.mark(true);
      this.renderChanges();
    } else if (data.kind === "refused") this.mark(false);
    else if (data.kind === "write") this.chosen.querySelector(".page-edit-text, .page-edit-comment")?.focus();
    else if (data.kind === "key") this.act(data.key);
  }

  // The field in use says when what it holds is no value the page can take.
  mark(taken) {
    const active = document.activeElement;
    if (this.chosen.contains(active)) active.classList.toggle("page-edit-wrong", !taken);
  }

  renderChanges() {
    const kept = this.current.edits.kept();
    const head = element("div", "page-edit-list-head");
    const undo = button("undo", () => this.undo(), { key: "ctrl+z" });
    undo.disabled = this.current.edits.done.length === 0;
    head.append(element("p", "add-label", kept.length === 1 ? "1 change" : `${kept.length} changes`), undo);
    const list = element("ol", "page-edit-list");
    for (const change of kept) {
      const { title, detail } = rowOf(change);
      const item = element("li");
      const row = element("button", "page-edit-change");
      row.type = "button";
      row.title = change.where;
      row.append(element("strong", "", title), element("span", "", detail));
      row.addEventListener("click", () => this.tell({ act: "select", id: change.id }));
      item.append(row);
      list.append(item);
    }
    this.list.replaceChildren(head, list);
    this.renderFoot();
  }

  renderFoot() {
    const { edits, leaving, gone } = this.current;
    const some = edits.lines().length > 0 || this.note.value.trim() !== "";
    if (leaving || gone) {
      const back = button("keep changing", () => this.leave(false));
      const drop = button("close, lose them", () => (gone ? this.close() : this.send("closed")), { className: "page-edit-drop" });
      this.foot.replaceChildren(...(gone ? [drop] : [back, drop]));
      return;
    }
    const send = button("send", () => this.send("changes"), { className: some ? "add-main" : "" });
    send.disabled = !some;
    const approve = button(some ? "approve with these" : "approve", () => this.send("approved"), { className: some ? "" : "add-main" });
    this.foot.replaceChildren(button("close", () => this.leave(true), { key: "esc" }), send, approve);
  }

  // Closing with changes asks once: they are nowhere else.
  leave(wanted) {
    const some = this.current.edits.lines().length > 0 || this.note.value.trim() !== "";
    if (wanted && !some) {
      this.send("closed");
      return;
    }
    this.current.leaving = wanted;
    this.say(wanted ? "the session did not get these changes yet." : "");
    this.renderFoot();
  }

  async send(kind) {
    const { request, edits } = this.current;
    for (const each of this.foot.querySelectorAll("button")) each.disabled = true;
    try {
      await invoke("page_edit_answer", { session: request.session_id, id: request.id, outcome: outcomeOf(kind, edits, this.note.value) });
    } catch (error) {
      if (this.current?.request !== request) return;
      if (kind === "closed") {
        this.answered.add(request.id);
        this.close();
        return;
      }
      this.say(`not sent: ${error}`);
      this.renderFoot();
      return;
    }
    this.answered.add(request.id);
    if (this.current?.request === request) this.close();
  }

  // A key pressed in the page or in the window, out of its fields.
  act(key) {
    if (!this.current || this.context().covered || Date.now() - this.openedAt < KEYS_AFTER_MS) return;
    if (key === "F2") this.setEditing(!this.current.editing);
    else if (key === "undo") this.undo();
    else if (key === "Delete" || key === "Backspace") this.remove();
    else if (key === "ArrowLeft" || key === "ArrowUp") this.move(-1);
    else if (key === "ArrowRight" || key === "ArrowDown") this.move(1);
    else if (key === "Escape") {
      if (this.current.leaving) this.leave(false);
      else if (this.current.selected && this.current.editing) this.tell({ act: "select", id: null });
      else this.leave(true);
    }
  }

  onKey(event) {
    const undo = event.key.toLowerCase() === "z" && (event.ctrlKey || event.metaKey);
    const typing = event.target.closest?.("input, textarea");
    if (event.key === "F2") event.preventDefault();
    else if (typing) {
      if (event.key === "Escape" || (event.key === "Enter" && !event.shiftKey && typing !== this.note)) {
        event.preventDefault();
        typing.blur();
        this.current.frame.focus();
      }
      return;
    } else if (undo) event.preventDefault();
    if (event.ctrlKey && !undo) return;
    this.act(undo ? "undo" : event.key);
  }
}
