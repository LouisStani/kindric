// An image in the viewer of the artifacts window (decision 837): it zooms to the pointer and
// follows a drag. Where it stands is computed by artifact-zoom.js.

import { button, element, unread } from "./artifact-dom.js";
import { fitView, matched, panned, resized, toggled, wheelFactor, zoomTo } from "./artifact-zoom.js";

export const STEP = 1.25;

export class ImageView {
  // `load(file)` gives the address of an image, or null; `say(text)` shows the zoom.
  constructor({ load, say }) {
    this.load = load;
    this.say = say;
    this.image = null;
    this.view = null;
    this.size = { width: 0, height: 0 };
    this.request = 0;
    this.zooms = true;
    // Called once the person moved or zoomed the image.
    this.moved = () => {};
    this.controls = [
      button("viewer-button", "fit", "the whole image (0)", () => this.whole()),
      button("viewer-button", "1:1", "its real size (1)", () => this.realSize()),
    ];
    this.root = element("div", "viewer-stage");
    this.root.addEventListener("wheel", (event) => this.wheel(event), { passive: false });
    this.root.addEventListener("pointerdown", (event) => this.press(event));
    this.root.addEventListener("dblclick", (event) => this.change((view, image, stage) => toggled(view, this.point(event), image, stage)));
    new ResizeObserver(() => this.resize()).observe(this.root);
  }

  clear() {
    this.request += 1;
    this.image = null;
    this.view = null;
    this.root.replaceChildren();
  }

  // The image shown stays until the next one is read.
  async show(file) {
    const request = ++this.request;
    const url = await this.load(file);
    const image = Object.assign(element("img"), { alt: file.name, draggable: false });
    let read = false;
    if (url !== null) {
      image.src = url;
      // Decoded before it shows: a large image would first be an empty stage.
      read = await image.decode().then(
        () => true,
        () => false,
      );
    }
    if (request !== this.request) return;
    if (!read) {
      this.image = null;
      this.view = null;
      this.say("");
      this.root.replaceChildren(unread(`${file.name} cannot be shown`));
      return;
    }
    this.image = image;
    this.root.replaceChildren(image);
    this.size = this.stageSize();
    this.view = fitView(this.imageSize(), this.size);
    this.place();
  }

  imageSize() {
    return { width: this.image.naturalWidth || 1, height: this.image.naturalHeight || 1 };
  }

  stageSize() {
    return { width: this.root.clientWidth, height: this.root.clientHeight };
  }

  point(event) {
    const box = this.root.getBoundingClientRect();
    return { x: event.clientX - box.left, y: event.clientY - box.top };
  }

  middle() {
    return { x: this.size.width / 2, y: this.size.height / 2 };
  }

  place() {
    const { scale, x, y } = this.view;
    this.image.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
    this.say(`${Math.round(scale * 100)}%`);
    this.root.classList.toggle("movable", this.imageSize().width * scale > this.size.width || this.imageSize().height * scale > this.size.height);
  }

  // `next(view, image, stage)` gives the new view.
  change(next) {
    if (!this.view) return;
    this.view = next(this.view, this.imageSize(), this.size);
    this.place();
    this.moved();
  }

  // Stands as `other`, an ImageView shown beside this one.
  follow(other) {
    if (!this.view || !other.view) return;
    this.view = matched(other.view, other.imageSize(), other.size, this.imageSize(), this.size);
    this.place();
  }

  zoom(factor, at = this.middle()) {
    this.change((view, image, stage) => zoomTo(view, view.scale * factor, at, image, stage));
  }

  zoomIn() {
    this.zoom(STEP);
  }

  zoomOut() {
    this.zoom(1 / STEP);
  }

  whole() {
    this.change((_view, image, stage) => fitView(image, stage));
  }

  realSize() {
    this.change((view, image, stage) => zoomTo(view, 1, this.middle(), image, stage));
  }

  resize() {
    const before = this.size;
    const after = this.stageSize();
    // Taken out of the page, the stage has no size: the image keeps its place.
    if (after.width === 0 || after.height === 0) return;
    this.size = after;
    this.change((view, image, stage) => resized(view, image, before, stage));
  }

  wheel(event) {
    event.preventDefault();
    this.zoom(wheelFactor(event), this.point(event));
  }

  press(event) {
    if (event.button !== 0 || !this.view) return;
    let last = event;
    this.root.setPointerCapture(event.pointerId);
    this.root.classList.add("moving");
    const move = (moved) => {
      const [dx, dy] = [moved.clientX - last.clientX, moved.clientY - last.clientY];
      last = moved;
      this.change((view, image, stage) => panned(view, dx, dy, image, stage));
    };
    const release = () => {
      this.root.classList.remove("moving");
      this.root.removeEventListener("pointermove", move);
      this.root.removeEventListener("pointerup", release);
      this.root.removeEventListener("pointercancel", release);
    };
    this.root.addEventListener("pointermove", move);
    this.root.addEventListener("pointerup", release);
    this.root.addEventListener("pointercancel", release);
  }

  // The image at its real size, as a PNG: the one kind every clipboard takes.
  async copy() {
    if (!this.image) return false;
    const canvas = document.createElement("canvas");
    const { width, height } = this.imageSize();
    canvas.width = width;
    canvas.height = height;
    canvas.getContext("2d").drawImage(this.image, 0, 0);
    const png = new Promise((done, failed) => canvas.toBlob((blob) => (blob ? done(blob) : failed(new Error("the image could not be read")))));
    // The promise goes in as it is: waiting for it first would lose the key press the clipboard asks for.
    await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
    return true;
  }
}
