// An image of the artifacts window over the whole window of kindric (decision 837): it zooms to the
// pointer and follows a drag, between a bar (its name, its zoom, what to do with it) and a strip of
// the other images. The artifacts window (artifacts.js) owns the files, the keys and the steps
// asked over the image: this module draws one image and tells what the hand did.

import { fitView, panned, resized, toggled, wheelFactor, zoomTo } from "./artifact-zoom.js";

const STEP = 1.25;
// How long the copy button says what it did.
const SAID_MS = 1500;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(className, text, title, run) {
  const node = element("button", className, text);
  node.type = "button";
  node.tabIndex = -1;
  node.title = title;
  // The keys stay with the window, whatever button was pressed.
  node.onmousedown = (event) => event.preventDefault();
  node.onclick = run;
  return node;
}

export class ArtifactViewer {
  // `load(file)` gives the address of an image, or null; `on` has show(file), back(), open(),
  // move(), remove() and error(message).
  constructor({ load, on }) {
    this.load = load;
    this.on = on;
    this.files = [];
    this.file = null;
    this.image = null;
    this.view = null;
    this.size = { width: 0, height: 0 };
    this.request = 0;

    this.name = element("span", "viewer-name");
    this.position = element("span", "viewer-position");
    this.percent = element("span", "viewer-percent");
    this.copyButton = button("viewer-button viewer-copy", "copy", "copy the image (ctrl+c)", () => this.copy());
    const bar = element("div", "viewer-bar");
    bar.append(
      this.name,
      this.position,
      button("viewer-button", "−", "zoom out (-)", () => this.zoomOut()),
      this.percent,
      button("viewer-button", "+", "zoom in (+)", () => this.zoomIn()),
      button("viewer-button", "fit", "the whole image (0)", () => this.fit()),
      button("viewer-button", "1:1", "its real size (1)", () => this.realSize()),
      element("span", "viewer-gap"),
      this.copyButton,
      button("viewer-button", "open", "open with the system's app (o)", () => on.open()),
      button("viewer-button", "move", "move to a group (m)", () => on.move()),
      button("viewer-button", "delete", "delete (del)", () => on.remove()),
      element("span", "viewer-gap"),
      button("viewer-button", "back", "back to the list (esc)", () => on.back()),
    );

    this.stage = element("div", "viewer-stage");
    this.stage.addEventListener("wheel", (event) => this.wheel(event), { passive: false });
    this.stage.addEventListener("pointerdown", (event) => this.press(event));
    this.stage.addEventListener("dblclick", (event) => this.change((view, image, stage) => toggled(view, this.point(event), image, stage)));
    this.previous = button("viewer-step viewer-previous", "‹", "previous image (←)", () => this.step(-1));
    this.next = button("viewer-step viewer-next", "›", "next image (→)", () => this.step(1));
    this.panel = element("div", "viewer-panel");
    this.panel.hidden = true;
    const middle = element("div", "viewer-middle");
    middle.append(this.stage, this.previous, this.next, this.panel);

    this.strip = element("div", "viewer-strip");
    this.strip.addEventListener("wheel", (event) => this.scrollStrip(event), { passive: false });
    this.root = element("div", "artifact-viewer");
    this.root.append(bar, middle, this.strip);

    this.thumbs = new IntersectionObserver((seen) => this.loadThumbs(seen), { root: this.strip, rootMargin: "0px 200px" });
    new ResizeObserver(() => this.resize()).observe(this.stage);
  }

  // Shows `file`, one of `files`, the images the strip lists.
  show(files, file) {
    const changed = files.length !== this.files.length || files.some((one, index) => one.group !== this.files[index].group || one.name !== this.files[index].name);
    this.files = files;
    if (changed) this.drawStrip();
    const at = files.indexOf(file);
    this.name.textContent = file.group ? `${file.group}/${file.name}` : file.name;
    this.name.title = this.name.textContent;
    this.position.textContent = `${at + 1} / ${files.length}`;
    this.previous.hidden = at <= 0;
    this.next.hidden = at >= files.length - 1;
    [...this.strip.children].forEach((thumb, index) => thumb.classList.toggle("selected", index === at));
    this.strip.children[at]?.scrollIntoView({ block: "nearest", inline: "center" });
    const same = this.file !== null && this.file.group === file.group && this.file.name === file.name;
    this.file = file;
    if (!same) this.loadImage(file);
  }

  // Nothing shown any more: the image and the strip let go of their pictures.
  clear() {
    this.request += 1;
    this.files = [];
    this.file = null;
    this.image = null;
    this.view = null;
    this.thumbs.disconnect();
    this.strip.replaceChildren();
    this.stage.replaceChildren();
    this.ask(null);
  }

  // A step over the image (where to move it, whether to delete it); null takes it away.
  ask(content) {
    this.panel.hidden = content === null;
    this.panel.replaceChildren(...(content === null ? [] : [content]));
  }

  // The image shown stays until the next one is read.
  async loadImage(file) {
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
      this.percent.textContent = "";
      this.stage.replaceChildren(element("p", "muted viewer-unread", `${file.name} cannot be shown`));
      return;
    }
    this.image = image;
    this.stage.replaceChildren(image);
    this.size = this.stageSize();
    this.view = fitView(this.imageSize(), this.size);
    this.place();
  }

  imageSize() {
    return { width: this.image.naturalWidth || 1, height: this.image.naturalHeight || 1 };
  }

  stageSize() {
    return { width: this.stage.clientWidth, height: this.stage.clientHeight };
  }

  point(event) {
    const box = this.stage.getBoundingClientRect();
    return { x: event.clientX - box.left, y: event.clientY - box.top };
  }

  middle() {
    return { x: this.size.width / 2, y: this.size.height / 2 };
  }

  place() {
    const { scale, x, y } = this.view;
    this.image.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
    this.percent.textContent = `${Math.round(scale * 100)}%`;
    this.stage.classList.toggle("movable", this.imageSize().width * scale > this.size.width || this.imageSize().height * scale > this.size.height);
  }

  // `next(view, image, stage)` gives the new view.
  change(next) {
    if (!this.view) return;
    this.view = next(this.view, this.imageSize(), this.size);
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

  fit() {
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
    this.stage.setPointerCapture(event.pointerId);
    this.stage.classList.add("moving");
    const move = (moved) => {
      const [dx, dy] = [moved.clientX - last.clientX, moved.clientY - last.clientY];
      last = moved;
      this.change((view, image, stage) => panned(view, dx, dy, image, stage));
    };
    const release = () => {
      this.stage.classList.remove("moving");
      this.stage.removeEventListener("pointermove", move);
      this.stage.removeEventListener("pointerup", release);
      this.stage.removeEventListener("pointercancel", release);
    };
    this.stage.addEventListener("pointermove", move);
    this.stage.addEventListener("pointerup", release);
    this.stage.addEventListener("pointercancel", release);
  }

  step(by) {
    const next = this.files[this.files.indexOf(this.file) + by];
    if (next) this.on.show(next);
  }

  drawStrip() {
    this.thumbs.disconnect();
    this.strip.replaceChildren(
      ...this.files.map((file, index) => {
        const thumb = button("viewer-thumb", undefined, file.group ? `${file.group}/${file.name}` : file.name, () => this.on.show(this.files[index]));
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
      this.load(target.file).then((url) => url && target.replaceChildren(Object.assign(element("img"), { src: url, alt: "" })));
    }
  }

  // The strip runs sideways: a wheel that only turns up and down moves along it too.
  scrollStrip(event) {
    if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
    event.preventDefault();
    this.strip.scrollLeft += event.deltaY * (event.deltaMode === 1 ? 16 : 1);
  }

  // The image at its real size, as a PNG: the one kind every clipboard takes.
  async copy() {
    if (!this.image) return;
    const canvas = document.createElement("canvas");
    const { width, height } = this.imageSize();
    canvas.width = width;
    canvas.height = height;
    canvas.getContext("2d").drawImage(this.image, 0, 0);
    const png = new Promise((done, failed) => canvas.toBlob((blob) => (blob ? done(blob) : failed(new Error("the image could not be read")))));
    try {
      // The promise goes in as it is: waiting for it first would lose the key press the clipboard asks for.
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
      this.copyButton.textContent = "copied";
      setTimeout(() => (this.copyButton.textContent = "copy"), SAID_MS);
    } catch (error) {
      this.on.error(`image not copied: ${error.message ?? error}`);
    }
  }
}
