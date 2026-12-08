// The update badge (decisions 691, 721): "↑ N" beside the app's name when main has changes this
// build lacks, and the list of them on a click. Rust fetches the copy kindric was built from and
// compares (`update_changes`); update-board.js says what to show. Nothing to show, or an error
// (no network, the copy gone): no badge, the error in the name's tooltip.

import { badgeText, badgeTitle, lineText } from "./update-board.js";

const { invoke } = window.__TAURI__.core;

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
    this.changes = [];
    badge.addEventListener("click", () => this.open());
  }

  start() {
    this.check();
    setInterval(() => this.check(), EVERY);
  }

  async check() {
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
    const text = badgeText(this.changes);
    this.badge.hidden = !text;
    this.badge.textContent = text;
    this.badge.title = text ? badgeTitle(this.changes) : "";
  }

  open() {
    this.lines.replaceChildren(...this.changes.map((change) => this.line(change)));
    this.dialog.showModal();
    this.dialog.focus({ preventScroll: true });
  }

  line(change) {
    const row = element("li");
    const text = lineText(change);
    row.title = text;
    if (change.pull !== null) row.append(element("span", "update-pull", `#${change.pull}`), " ");
    row.append(element("span", "update-title", change.title));
    return row;
  }
}
