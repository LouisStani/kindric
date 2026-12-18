// An HTML page or a PDF in the viewer of the artifacts window (decision 837), each in a frame the
// kdpage protocol fills (artifact_page.rs). A page is drawn at the width of a window, a desktop, a
// tablet or a phone, and zooms as in a browser; a PDF has the reader of the web engine, with its
// own zoom and search.

import { button, element, unread } from "./artifact-dom.js";
import { STEP } from "./artifact-image.js";
import { pageBox, wheelFactor } from "./artifact-zoom.js";

// What the page may do in its frame: run its scripts and its forms, nothing outside the frame.
const PAGE_SANDBOX = "allow-scripts allow-forms";
const WIDTHS = [
  { label: "full", width: null, title: "as wide as the window" },
  { label: "desktop", width: 1440, title: "1440 pixels wide" },
  { label: "tablet", width: 820, title: "820 pixels wide" },
  { label: "phone", width: 390, title: "390 pixels wide" },
];
const LEAST_ZOOM = 0.25;
const MOST_ZOOM = 5;

class FrameView {
  constructor({ address, say }) {
    this.address = address;
    this.say = say;
    this.frame = null;
    this.box = null;
    this.request = 0;
    this.controls = [];
    this.root = element("div", "viewer-frame");
  }

  clear() {
    this.request += 1;
    this.frame = null;
    this.root.replaceChildren();
  }

  async show(file) {
    const request = ++this.request;
    this.frame = null;
    let url;
    try {
      url = await this.address(file);
    } catch (error) {
      if (request === this.request) this.root.replaceChildren(unread(`${error}`));
      return;
    }
    if (request !== this.request) return;
    const frame = element("iframe", "artifact-page");
    frame.title = file.name;
    this.prepare(frame);
    frame.src = url;
    this.frame = frame;
    this.box = element("div", "viewer-frame-box");
    this.box.append(frame);
    this.root.replaceChildren(this.box);
    this.place();
  }
}

export class PdfView extends FrameView {
  // Not sandboxed: the reader of the web engine loses its page count and its zoom there, and what
  // the protocol serves beside a PDF sandboxes itself. Its links cannot leave kindric
  // (stays_in_kindric in artifact_page.rs). It has the keys only once clicked.
  prepare(frame) {
    frame.classList.add("pdf");
  }

  place() {
    this.say("");
  }
}

export class PageView extends FrameView {
  // `address(file)` gives where the protocol serves the file, `say(text)` shows the zoom; `on` has
  // back() and step(by), for the keys pressed inside the page.
  constructor({ address, say, on }) {
    super({ address, say });
    this.on = on;
    this.zooms = true;
    this.scale = 1;
    this.width = WIDTHS[0];
    this.controls = WIDTHS.map((width) => button("viewer-button viewer-width", width.label, width.title, () => this.setWidth(width)));
    this.markWidth();
    new ResizeObserver(() => this.place()).observe(this.root);
    window.addEventListener("message", (event) => {
      if (this.frame && event.source === this.frame.contentWindow) this.told(event.data);
    });
  }

  prepare(frame) {
    frame.setAttribute("sandbox", PAGE_SANDBOX);
    // The page gets the keys at once (a page judged with the keyboard needs them).
    frame.onload = () => frame.focus();
  }

  // From the script Rust adds to the page (artifact-page-keys.js). The page itself may send
  // anything: nothing here does more than the keys of the viewer.
  told(message) {
    if (message === "kindric:back") this.on.back();
    else if (message === "kindric:previous") this.on.step(-1);
    else if (message === "kindric:next") this.on.step(1);
    else if (message === "kindric:zoom-in") this.zoomIn();
    else if (message === "kindric:zoom-out") this.zoomOut();
    else if (message === "kindric:zoom-none") this.whole();
    else if (message?.kindric === "wheel" && Number.isFinite(message.deltaY)) this.zoom(wheelFactor({ deltaY: message.deltaY, deltaMode: message.deltaMode, ctrlKey: true }));
  }

  // The width and the zoom stay from one page to the next.
  setWidth(width) {
    this.width = width;
    this.markWidth();
    this.place();
  }

  markWidth() {
    this.controls.forEach((control, index) => control.classList.toggle("selected", WIDTHS[index] === this.width));
  }

  place() {
    const stage = { width: this.root.clientWidth, height: this.root.clientHeight };
    if (!this.frame || stage.width === 0 || stage.height === 0) return;
    const box = pageBox(stage, this.width.width, this.scale);
    Object.assign(this.box.style, { width: `${box.width * box.scale}px`, marginLeft: `${box.x}px` });
    Object.assign(this.frame.style, { width: `${box.width}px`, height: `${box.height}px`, transform: `scale(${box.scale})` });
    this.say(`${Math.round(box.scale * 100)}%`);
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
}
