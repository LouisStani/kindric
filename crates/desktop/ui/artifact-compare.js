// Two images side by side in the viewer of the artifacts window (decision 837): the one kept on the
// left, the file of the viewer on the right. A zoom or a drag in one moves the other with it.

import { element } from "./artifact-dom.js";
import { ImageView } from "./artifact-image.js";

export class CompareView {
  // `load` and `say` as for an image; the zoom said is the one of the right image.
  constructor({ load, say }) {
    this.left = this.half(load, () => {});
    this.right = this.half(load, say);
    this.left.images.moved = () => this.right.images.follow(this.left.images);
    this.right.images.moved = () => this.left.images.follow(this.right.images);
    this.zooms = true;
    this.controls = this.right.images.controls;
    this.root = element("div", "viewer-compare");
    this.root.append(this.left.root, this.right.root);
  }

  half(load, say) {
    const images = new ImageView({ load, say });
    const name = element("p", "viewer-half-name");
    const root = element("div", "viewer-half");
    root.append(name, images.root);
    return { root, name, images, file: null };
  }

  clear() {
    for (const half of [this.left, this.right]) {
      half.file = null;
      half.images.clear();
    }
  }

  // The image that stays keeps its zoom, and the one that comes takes it.
  async show(file, kept) {
    await Promise.all([this.put(this.left, kept, this.right), this.put(this.right, file, this.left)]);
  }

  async put(half, file, other) {
    if (half.file !== null && half.file.group === file.group && half.file.name === file.name) return;
    half.file = file;
    half.name.textContent = file.group ? `${file.group}/${file.name}` : file.name;
    half.name.title = half.name.textContent;
    await half.images.show(file);
    half.images.follow(other.images);
  }

  zoomIn() {
    this.right.images.zoomIn();
  }

  zoomOut() {
    this.right.images.zoomOut();
  }

  whole() {
    this.right.images.whole();
  }

  realSize() {
    this.right.images.realSize();
  }

  copy() {
    return this.right.images.copy();
  }
}
