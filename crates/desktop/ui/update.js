// The update badge (decisions 691, 721): "↑ N" in the column of sessions when main has changes this
// build lacks, and the list of them on a click, with "update". Rust fetches the copy kindric was
// built from and compares (`update_changes`), then brings main forward and installs the three
// programs again (`update_install`, its steps told by `update-progress`); update-board.js says
// what to show. Nothing to show, or an error (no network, the copy gone): no badge, the error in
// the name's tooltip. Once installed, the badge says to restart, this program running the old
// code, and the list's button starts the window again on the new one (`update_restart`).

import { INSTALLED, badgeText, badgeTitle, lineText, stepText } from "./update-board.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const EVERY = 30 * 60 * 1000;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export class UpdateBadge {
  constructor(badge, brand, dialog) {
    this.badge = badge;
    this.brand = brand;
    this.dialog = dialog;
    this.lines = dialog.querySelector(".update-lines");
    this.button = dialog.querySelector(".update-go");
    this.state = dialog.querySelector(".update-state");
    this.hint = dialog.querySelector(".update-hint");
    this.changes = [];
    this.running = false;
    this.installed = false;
    badge.addEventListener("click", () => this.open());
    this.button.addEventListener("click", () => this.act());
    dialog.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && event.target === dialog) this.act();
    });
    listen("update-progress", (event) => this.say(stepText(event.payload), ""));
  }

  start() {
    this.check();
    setInterval(() => this.check(), EVERY);
  }

  async check() {
    if (this.running || this.installed) return;
    try {
      this.changes = await invoke("update_changes");
      this.brand.removeAttribute("title");
    } catch (error) {
      this.changes = [];
      this.brand.title = `no update check: ${error}`;
    }
    this.render();
  }

  render() {
    const text = this.installed ? "↻ restart" : badgeText(this.changes);
    this.badge.hidden = !text;
    this.badge.textContent = text;
    this.badge.title = this.installed ? INSTALLED : text ? badgeTitle(this.changes) : "";
    const action = this.installed ? "restart now" : "update";
    this.button.textContent = action;
    this.button.hidden = !this.installed && !this.changes.length;
    this.button.disabled = this.running;
    this.hint.textContent = this.button.hidden || this.running ? "esc close" : `enter ${action} · esc close`;
  }

  act() {
    if (this.installed) this.restart();
    else this.install();
  }

  // The window closes and comes back on the new programs; the sessions go on meanwhile.
  async restart() {
    if (this.running) return;
    this.running = true;
    this.render();
    this.say("starting again…", "");
    try {
      await invoke("update_restart");
    } catch (error) {
      this.say(String(error), "error");
      this.running = false;
      this.render();
    }
  }

  open() {
    this.lines.replaceChildren(...this.changes.map((change) => this.line(change)));
    if (this.installed) this.say(INSTALLED, "done");
    else if (!this.running) this.say("", "");
    this.render();
    this.dialog.showModal();
    this.dialog.focus({ preventScroll: true });
  }

  line(change) {
    const row = element("li");
    row.title = lineText(change);
    if (change.pull !== null) row.append(element("span", "update-pull", `#${change.pull}`), " ");
    row.append(element("span", "update-title", change.title));
    return row;
  }

  // Esc closes the window, not the work: it goes on and the badge tells when it is done.
  async install() {
    if (this.running || this.installed || !this.changes.length) return;
    this.running = true;
    this.render();
    try {
      await invoke("update_install");
      this.installed = true;
      this.say(INSTALLED, "done");
    } catch (error) {
      this.say(String(error), "error");
    }
    this.running = false;
    this.render();
  }

  say(text, kind) {
    this.state.className = `update-state ${kind}`.trim();
    this.state.textContent = text;
    this.state.hidden = !text;
  }
}
