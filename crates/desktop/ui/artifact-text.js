// A text in the viewer of the artifacts window (decision 837): notes, code, and patches with the
// colors of the changed files window.

import { element, unread } from "./artifact-dom.js";
import { STEP } from "./artifact-image.js";
import { lineClasses, wraps } from "./text-lines.js";

const BASE_PIXELS = 13;
const LEAST_ZOOM = 0.6;
const MOST_ZOOM = 3;
const LINE_STEP = 60;

export class TextView {
  // `read(file)` gives the text of a file, or fails with why not; `say(text)` shows the zoom.
  constructor({ read, say }) {
    this.read = read;
    this.say = say;
    this.text = null;
    this.scale = 1;
    this.request = 0;
    this.zooms = true;
    this.controls = [];
    this.root = element("div", "viewer-text");
  }

  clear() {
    this.request += 1;
    this.text = null;
    this.root.replaceChildren();
  }

  async show(file) {
    const request = ++this.request;
    let text;
    try {
      text = await this.read(file);
    } catch (error) {
      if (request !== this.request) return;
      this.text = null;
      this.root.replaceChildren(unread(`${error}`));
      return;
    }
    if (request !== this.request) return;
    this.text = text;
    const lines = text.replace(/\r?\n$/, "").split(/\r?\n/);
    const classes = lineClasses(file.name, lines);
    const page = element("div", wraps(file.name) ? "viewer-lines wrapped" : "viewer-lines");
    // A node per line, one by one: a spread of tens of thousands passes the engine's limit on arguments.
    lines.forEach((line, index) => page.append(element("div", classes[index], line || " ")));
    this.root.replaceChildren(page);
    this.root.scrollTo(0, 0);
    this.place();
  }

  place() {
    this.root.style.fontSize = `${BASE_PIXELS * this.scale}px`;
    this.say(this.text === null ? "" : `${Math.round(this.scale * 100)}%`);
  }

  zoom(factor) {
    this.scale = Math.min(Math.max(this.scale * factor, LEAST_ZOOM), MOST_ZOOM);
    this.place();
  }

  zoomIn() {
    this.zoom(STEP);
  }

  zoomOut() {
    this.zoom(1 / STEP);
  }

  whole() {
    this.scale = 1;
    this.place();
  }

  realSize() {
    this.whole();
  }

  // The keys that read on; false for any other.
  scroll(key) {
    const page = this.root.clientHeight * 0.9;
    if (key === "ArrowDown") this.root.scrollBy(0, LINE_STEP);
    else if (key === "ArrowUp") this.root.scrollBy(0, -LINE_STEP);
    else if (key === "PageDown" || key === " ") this.root.scrollBy(0, page);
    else if (key === "PageUp") this.root.scrollBy(0, -page);
    else if (key === "Home") this.root.scrollTo(0, 0);
    else if (key === "End") this.root.scrollTo(0, this.root.scrollHeight);
    else return false;
    return true;
  }

  // What the mouse selected, else the whole text.
  async copy() {
    if (this.text === null) return false;
    const selection = getSelection();
    const chosen = selection && this.root.contains(selection.anchorNode) ? selection.toString() : "";
    await navigator.clipboard.writeText(chosen || this.text);
    return true;
  }
}
