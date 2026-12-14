// The Helper panel of the blueprint editor (decision 811, screen 2 of the mockups): the user
// tells the blueprint's helper what to change; `kindric flow-helper` takes the turn out of the
// window, in a folder of its own, and the blueprint it writes is saved as it goes. Meanwhile the
// editor is locked and drawn again from what is saved, every second. The helper cannot launch.

import { accountFor, accountNames, helperState, switchNote, talkLines } from "./workflows-helper-talk.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

// How often a turn going is read again.
const READ_EVERY = 1000;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export class WorkflowHelper {
  // `root`: the .wf-helper box. `editor`: { context() → { accounts }, flush(), lock(on),
  // reload() } of workflows-editor.js.
  constructor(root, editor) {
    this.root = root;
    this.editor = editor;
    this.id = null;
    this.view = null;
    this.failed = null;
    // How many messages the talk holds once the turn asked has started: until then it goes.
    this.pending = null;
    this.timer = null;
    this.lines = root.querySelector(".wf-helper-lines");
    this.state = root.querySelector(".wf-helper-state");
    this.note = root.querySelector(".wf-helper-note");
    this.account = root.querySelector(".wf-helper-account");
    this.text = root.querySelector(".wf-helper-text");
    this.send = root.querySelector(".wf-helper-send");
    this.stopButton = root.querySelector(".wf-helper-stop");
    this.forgetButton = root.querySelector(".wf-helper-forget");
    this.send.addEventListener("click", () => this.say());
    this.stopButton.addEventListener("click", () => this.stop());
    this.forgetButton.addEventListener("click", () => this.forget());
    this.account.addEventListener("change", () => this.drawNote());
    this.text.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
      event.preventDefault();
      this.say();
    });
    listen("workflow-helper-failed", (event) => {
      if (event.payload?.blueprint !== this.id) return;
      this.failed = event.payload.message;
      this.pending = null;
      this.read();
    });
  }

  // Shows the talk with the helper of blueprint `id`; a turn already going locks the editor.
  async open(id) {
    this.close();
    this.id = id;
    this.view = null;
    this.failed = null;
    this.pending = null;
    this.text.value = "";
    const accounts = accountNames(this.editor.context().accounts);
    this.account.replaceChildren(...accounts.map((name) => new Option(name, name)));
    this.root.hidden = !id;
    if (id) await this.read();
  }

  // The editor left: no more reading.
  close() {
    clearTimeout(this.timer);
    this.timer = null;
    this.id = null;
  }

  async read() {
    const id = this.id;
    if (!id) return;
    clearTimeout(this.timer);
    let view;
    try {
      view = await invoke("workflow_helper", { id });
    } catch (error) {
      if (this.id !== id) return;
      this.failed = String(error);
      this.draw();
      return;
    }
    if (this.id !== id) return;
    const was = this.view?.working ?? false;
    const first = this.view === null;
    const started = this.pending === null || view.working || view.talk.messages.length >= this.pending;
    if (started) this.pending = null;
    view.working = view.working || !started;
    this.view = view;
    if (first || !this.account.value) this.account.value = accountFor(view.talk, [...this.account.options].map((option) => option.value));
    if (view.working || was) await this.editor.reload();
    this.editor.lock(view.working);
    this.draw();
    if (view.working) this.timer = setTimeout(() => this.read(), READ_EVERY);
  }

  draw() {
    const view = this.view;
    const shown = talkLines(view?.talk);
    this.lines.replaceChildren(...shown.map((line) => {
      const box = element("div", `wf-helper-msg ${line.from}`);
      if (line.who) box.append(element("div", "wf-helper-who", line.who));
      box.append(element("div", "wf-helper-said", line.text));
      return box;
    }));
    if (shown.length === 0) this.lines.append(element("p", "muted", "Tell it what to change: it edits this blueprint, it cannot launch it."));
    // Down to the last message, once the panel has its height (it may not have one yet).
    this.lines.scrollTop = this.lines.scrollHeight;
    requestAnimationFrame(() => { this.lines.scrollTop = this.lines.scrollHeight; });
    const state = helperState(view, this.failed);
    this.state.textContent = state.text;
    this.state.classList.toggle("wrong", state.wrong);
    const working = view?.working ?? false;
    this.send.hidden = working;
    this.stopButton.hidden = !working;
    this.text.disabled = working;
    this.account.disabled = working;
    this.forgetButton.disabled = working || (view?.talk?.messages ?? []).length === 0;
    this.drawNote();
  }

  drawNote() {
    this.note.textContent = this.view?.working ? "" : switchNote(this.view?.talk, this.account.value);
    this.note.hidden = !this.note.textContent;
  }

  async say() {
    const text = this.text.value.trim();
    if (!this.id || !text || this.view?.working) return;
    this.failed = null;
    this.send.disabled = true;
    try {
      await this.editor.flush();
      await invoke("workflow_helper_say", { id: this.id, account: this.account.value, text });
      this.text.value = "";
      this.pending = (this.view?.talk?.messages ?? []).length + 1;
      this.editor.lock(true);
      // The turn takes the lock as it starts: read once it may have, then every second.
      this.view = { ...this.view, working: true, talk: { ...this.view?.talk, messages: [...(this.view?.talk?.messages ?? []), { from: "user", text }] } };
      this.draw();
      this.timer = setTimeout(() => this.read(), READ_EVERY);
    } catch (error) {
      this.failed = String(error);
      this.draw();
    }
    this.send.disabled = false;
  }

  async stop() {
    if (!this.id) return;
    try {
      await invoke("workflow_helper_stop", { id: this.id });
    } catch (error) {
      this.failed = String(error);
      this.draw();
    }
  }

  async forget() {
    if (!this.id) return;
    try {
      await invoke("workflow_helper_forget", { id: this.id });
      this.failed = null;
      this.view = null;
      await this.read();
    } catch (error) {
      this.failed = String(error);
      this.draw();
    }
  }
}
