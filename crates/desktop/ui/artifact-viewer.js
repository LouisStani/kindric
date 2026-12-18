// A file of the artifacts window over the whole window of kindric (decision 837), between a bar (its
// name, its zoom, what to do with it) and a strip of the other files. What is in the middle depends
// on the file: an image (artifact-image.js), a page or a PDF (artifact-page.js), a text
// (artifact-text.js), or two images side by side (artifact-compare.js). The artifacts window (artifacts.js) owns the files, the keys and the steps
// asked over the file.
//
// A view has `root`, `controls` (its buttons of the bar), show(file) and clear(); with `zooms`,
// zoomIn(), zoomOut(), whole() and realSize(); and, when it can, copy() and scroll(key).

import { button, element } from "./artifact-dom.js";
import { CompareView } from "./artifact-compare.js";
import { ImageView } from "./artifact-image.js";
import { PageView, PdfView } from "./artifact-page.js";
import { TextView } from "./artifact-text.js";

// How long the copy button says what it did.
const SAID_MS = 1500;

function sameFile(one, other) {
  return one !== null && other !== null && one.group === other.group && one.name === other.name;
}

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
    // The image kept on the left while two are compared; the file shown is then the right one.
    this.kept = null;
    this.percent = element("span", "viewer-percent");
    const say = (text) => (this.percent.textContent = text);
    this.views = {
      image: new ImageView({ load, say }),
      compare: new CompareView({ load, say }),
      page: new PageView({ address, say, on: { back: () => on.back(), step: (by) => this.step(by) } }),
      pdf: new PdfView({ address, say }),
      text: new TextView({ read, say }),
    };

    this.name = element("span", "viewer-name");
    this.position = element("span", "viewer-position");
    this.zoomers = element("span", "viewer-controls");
    this.zoomers.append(button("viewer-button", "−", "zoom out (-)", () => this.view.zoomOut()), this.percent, button("viewer-button", "+", "zoom in (+)", () => this.view.zoomIn()));
    this.controls = element("span", "viewer-controls");
    this.compareButton = button("viewer-button viewer-compare-button", "compare", "two images side by side (c)", () => this.compare());
    this.copyButton = button("viewer-button viewer-copy", "copy", "copy it (ctrl+c)", () => this.copy());
    const bar = element("div", "viewer-bar");
    bar.append(
      this.name,
      this.position,
      this.zoomers,
      this.controls,
      this.compareButton,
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
    const changed = files.length !== this.files.length || files.some((one, index) => !sameFile(one, this.files[index]));
    this.files = files;
    if (changed) this.drawStrip();
    const at = files.indexOf(file);
    const before = this.file;
    this.file = file;
    this.kept = files.find((one) => sameFile(one, this.kept)) ?? null;
    if (file.shown !== "image" || sameFile(file, this.kept)) this.kept = null;
    this.name.textContent = file.group ? `${file.group}/${file.name}` : file.name;
    this.name.title = this.name.textContent;
    this.position.textContent = `${at + 1} / ${files.length}`;
    this.previous.disabled = !this.beside(-1);
    this.next.disabled = !this.beside(1);
    this.compareButton.hidden = file.shown !== "image";
    this.compareButton.disabled = !this.comparing && !this.pair();
    this.compareButton.classList.toggle("selected", this.comparing);
    [...this.strip.children].forEach((thumb, index) => {
      thumb.classList.toggle("selected", index === at);
      thumb.classList.toggle("kept", files[index] === this.kept);
    });
    this.strip.children[at]?.scrollIntoView({ block: "nearest", inline: "center" });
    const view = this.views[this.comparing ? "compare" : file.shown];
    if (sameFile(file, before) && view === this.view) return;
    this.copyButton.textContent = "copy";
    this.use(view);
    view.show(file, this.kept);
  }

  get comparing() {
    return this.kept !== null;
  }

  // The image shown stays on the left and another comes beside it, which the steps then change;
  // once more, the image that stayed is alone again.
  compare() {
    const { kept, file } = this;
    if (kept !== null) {
      this.kept = null;
      this.on.show(kept);
      return;
    }
    const other = file?.shown === "image" ? this.pair() : undefined;
    if (!other) return;
    this.kept = file;
    this.on.show(other);
  }

  // The image to compare the one shown with: the next one, else the one before.
  pair() {
    const other = (file) => file.shown === "image" && file !== this.file;
    const at = this.files.indexOf(this.file);
    return this.files.slice(at).find(other) ?? this.files.slice(0, at).findLast(other);
  }

  // The file a step goes to, if any: while two images are compared, only another image.
  beside(by) {
    const at = this.files.indexOf(this.file);
    const others = by < 0 ? this.files.slice(0, Math.max(at, 0)).reverse() : this.files.slice(at + 1);
    return others.find((file) => !this.comparing || (file.shown === "image" && file !== this.kept));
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
    this.kept = null;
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
    const next = this.beside(by);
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
