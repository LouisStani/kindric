// A file of the artifacts window over the whole window of kindric (decision 837), between a bar (its
// name, its zoom, what to do with it) and a strip of the other files. What is in the middle depends
// on the file: an image (artifact-image.js), a page or a PDF (artifact-page.js), a text
// (artifact-text.js). The artifacts window (artifacts.js) owns the files, the keys and the steps
// asked over the file.
//
// A view has `root`, `controls` (its buttons of the bar), show(file) and clear(); with `zooms`,
// zoomIn(), zoomOut(), whole() and realSize(); and, when it can, copy() and scroll(key).

import { button, element } from "./artifact-dom.js";
import { ImageView } from "./artifact-image.js";
import { PageView, PdfView } from "./artifact-page.js";
import { TextView } from "./artifact-text.js";

// How long the copy button says what it did.
const SAID_MS = 1500;

export class ArtifactViewer {
  // `load` gives the address of an image or null, `address` where a page or a PDF is served, `read`
  // a text, `thumb` what the strip shows of a file (a node) or null; `on` has show(file), back(),
  // open(), move(), remove() and error(message).
  constructor({ load, address, read, thumb, on }) {
    this.thumb = thumb;
    this.on = on;
    this.files = [];
    this.file = null;
    this.view = null;
    this.percent = element("span", "viewer-percent");
    const say = (text) => (this.percent.textContent = text);
    this.views = {
      image: new ImageView({ load, say }),
      page: new PageView({ address, say, on: { back: () => on.back(), step: (by) => this.step(by) } }),
      pdf: new PdfView({ address, say }),
      text: new TextView({ read, say }),
    };

    this.name = element("span", "viewer-name");
    this.position = element("span", "viewer-position");
    this.zoomers = element("span", "viewer-controls");
    this.zoomers.append(button("viewer-button", "−", "zoom out (-)", () => this.view.zoomOut()), this.percent, button("viewer-button", "+", "zoom in (+)", () => this.view.zoomIn()));
    this.controls = element("span", "viewer-controls");
    this.copyButton = button("viewer-button viewer-copy", "copy", "copy it (ctrl+c)", () => this.copy());
    const bar = element("div", "viewer-bar");
    bar.append(
      this.name,
      this.position,
      this.zoomers,
      this.controls,
      element("span", "viewer-gap"),
      this.copyButton,
      button("viewer-button", "open", "open with the system's app (o)", () => on.open()),
      button("viewer-button", "move", "move to a group (m)", () => on.move()),
      button("viewer-button", "delete", "delete (del)", () => on.remove()),
      element("span", "viewer-gap"),
      button("viewer-button", "back", "back to the list (esc)", () => on.back()),
    );

    this.previous = button("viewer-step viewer-previous", "‹", "previous file (←)", () => this.step(-1));
    this.next = button("viewer-step viewer-next", "›", "next file (→)", () => this.step(1));
    this.panel = element("div", "viewer-panel");
    this.panel.hidden = true;
    this.stage = element("div", "viewer-content");
    const middle = element("div", "viewer-middle");
    middle.append(this.previous, this.stage, this.next, this.panel);

    this.strip = element("div", "viewer-strip");
    this.strip.addEventListener("wheel", (event) => this.scrollStrip(event), { passive: false });
    this.root = element("div", "artifact-viewer");
    this.root.append(bar, middle, this.strip);

    this.thumbs = new IntersectionObserver((seen) => this.loadThumbs(seen), { root: this.strip, rootMargin: "0px 200px" });
  }

  // Shows `file`, one of `files`, those the strip lists.
  show(files, file) {
    const changed = files.length !== this.files.length || files.some((one, index) => one.group !== this.files[index].group || one.name !== this.files[index].name);
    this.files = files;
    if (changed) this.drawStrip();
    const at = files.indexOf(file);
    this.name.textContent = file.group ? `${file.group}/${file.name}` : file.name;
    this.name.title = this.name.textContent;
    this.position.textContent = `${at + 1} / ${files.length}`;
    this.previous.disabled = at <= 0;
    this.next.disabled = at >= files.length - 1;
    [...this.strip.children].forEach((thumb, index) => thumb.classList.toggle("selected", index === at));
    this.strip.children[at]?.scrollIntoView({ block: "nearest", inline: "center" });
    const same = this.file !== null && this.file.group === file.group && this.file.name === file.name;
    this.file = file;
    if (same) return;
    this.copyButton.textContent = "copy";
    this.use(this.views[file.shown]);
    this.view.show(file);
  }

  // Puts `view` in the middle, with its buttons in the bar; the one before lets go of its file.
  use(view) {
    if (view === this.view) return;
    this.view?.clear();
    this.view = view;
    this.percent.textContent = "";
    this.zoomers.hidden = !view.zooms;
    this.controls.replaceChildren(...view.controls);
    this.copyButton.hidden = !view.copy;
    this.stage.replaceChildren(view.root);
  }

  // Nothing shown any more: the file and the strip let go of what they hold.
  clear() {
    this.files = [];
    this.file = null;
    this.view?.clear();
    this.thumbs.disconnect();
    this.strip.replaceChildren();
    this.ask(null);
  }

  // A step over the file (where to move it, whether to delete it); null takes it away.
  ask(content) {
    this.panel.hidden = content === null;
    this.panel.replaceChildren(...(content === null ? [] : [content]));
  }

  // "zoomIn", "zoomOut", "whole" or "realSize", where the view has them.
  zoom(how) {
    if (this.view?.zooms) this.view[how]();
  }

  // The keys that read on, where the view has some; false for any other.
  scroll(key) {
    return this.view?.scroll?.(key) ?? false;
  }

  step(by) {
    const next = this.files[this.files.indexOf(this.file) + by];
    if (next) this.on.show(next);
  }

  drawStrip() {
    this.thumbs.disconnect();
    this.strip.replaceChildren(
      ...this.files.map((file, index) => {
        const thumb = button("viewer-thumb", file.name, file.group ? `${file.group}/${file.name}` : file.name, () => this.on.show(this.files[index]));
        thumb.file = file;
        this.thumbs.observe(thumb);
        return thumb;
      }),
    );
  }

  loadThumbs(seen) {
    for (const { isIntersecting, target } of seen) {
      if (!isIntersecting) continue;
      this.thumbs.unobserve(target);
      this.thumb(target.file).then((node) => node && target.replaceChildren(node));
    }
  }

  // The strip runs sideways: a wheel that only turns up and down moves along it too.
  scrollStrip(event) {
    if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
    event.preventDefault();
    this.strip.scrollLeft += event.deltaY * (event.deltaMode === 1 ? 16 : 1);
  }

  async copy() {
    if (!this.view?.copy) return;
    try {
      if (!(await this.view.copy())) return;
      this.copyButton.textContent = "copied";
      setTimeout(() => (this.copyButton.textContent = "copy"), SAID_MS);
    } catch (error) {
      this.on.error(`${this.file?.name} not copied: ${error.message ?? error}`);
    }
  }
}
