// Where an image or a page stands in the viewer of the artifacts window (decision 837), without the
// DOM.
// A view is { scale, x, y }: the image drawn at `scale`, its top left corner at (x, y) of the
// stage. `image` and `stage` are { width, height } in CSS pixels, `at` a point of the stage.

export const LARGEST_SCALE = 16;

function clamp(value, least, most) {
  return Math.min(Math.max(value, least), most);
}

// One axis of the corner: centred while the image is smaller than the stage, else never leaving
// an empty edge.
function corner(wanted, drawn, room) {
  return drawn <= room ? (room - drawn) / 2 : clamp(wanted, room - drawn, 0);
}

function placed(scale, x, y, image, stage) {
  return { scale, x: corner(x, image.width * scale, stage.width), y: corner(y, image.height * scale, stage.height) };
}

// The whole image in the stage, never drawn larger than it is.
export function fitScale(image, stage) {
  const scale = Math.min(1, stage.width / image.width, stage.height / image.height);
  return Number.isFinite(scale) && scale > 0 ? scale : 1;
}

export function fitView(image, stage) {
  return placed(fitScale(image, stage), 0, 0, image, stage);
}

export function isFitted(view, image, stage) {
  return Math.abs(view.scale / fitScale(image, stage) - 1) < 0.001;
}

// Zooms to `scale`, the point of the image under `at` staying there. Never below the whole image.
export function zoomTo(view, scale, at, image, stage) {
  const next = clamp(scale, fitScale(image, stage), LARGEST_SCALE);
  const ratio = next / view.scale;
  return placed(next, at.x - (at.x - view.x) * ratio, at.y - (at.y - view.y) * ratio, image, stage);
}

export function panned(view, dx, dy, image, stage) {
  return placed(view.scale, view.x + dx, view.y + dy, image, stage);
}

// A double click: from the whole image to its real size, and back. An image already whole at its
// real size goes to twice that.
export function toggled(view, at, image, stage) {
  if (!isFitted(view, image, stage)) return fitView(image, stage);
  return zoomTo(view, fitScale(image, stage) < 1 ? 1 : 2, at, image, stage);
}

// The view of `other`, shown beside an image that stands at `view`: as much larger than its whole as
// that image, with the same part of it in the middle.
export function matched(view, image, stage, other, otherStage) {
  const whole = fitScale(other, otherStage);
  const scale = clamp((view.scale / fitScale(image, stage)) * whole, whole, LARGEST_SCALE);
  const along = (start, size, room) => (room / 2 - start) / (size * view.scale);
  const x = otherStage.width / 2 - along(view.x, image.width, stage.width) * other.width * scale;
  const y = otherStage.height / 2 - along(view.y, image.height, stage.height) * other.height * scale;
  return placed(scale, x, y, other, otherStage);
}

// The stage changed size: an image shown whole stays whole, another keeps its scale and the point
// in the middle.
export function resized(view, image, before, stage) {
  if (isFitted(view, image, before)) return fitView(image, stage);
  const moved = { ...view, x: view.x + (stage.width - before.width) / 2, y: view.y + (stage.height - before.height) / 2 };
  return zoomTo(moved, view.scale, { x: stage.width / 2, y: stage.height / 2 }, image, stage);
}

// How much a turn of the wheel, or a pinch (which comes as a wheel with ctrl), zooms.
export function wheelFactor({ deltaY, deltaMode, ctrlKey }) {
  const lines = deltaMode === 1 ? 16 : 1;
  return Math.exp(-deltaY * lines * (ctrlKey ? 0.012 : 0.0016));
}

// How a page is drawn in the stage: the frame's own size in CSS pixels, then its scale and its left
// edge. `width` is the width the page believes it has, null for the window's: a zoom then leaves it
// less room, as in a browser. A page wider than the stage is drawn smaller, to be seen whole.
export function pageBox(stage, width, zoom) {
  const scale = width === null ? zoom : Math.min(1, stage.width / width) * zoom;
  const own = width ?? stage.width / scale;
  return { width: own, height: stage.height / scale, scale, x: Math.max((stage.width - own * scale) / 2, 0) };
}

// The row to show once the one at `index` may have left the list: the file there, else the next one
// the viewer shows, else the one before; -1 when it shows none of the rows.
export function nearestShown(rows, index) {
  const shows = (row) => row.shown !== "other";
  const after = rows.findIndex((row, at) => at >= index && shows(row));
  return after >= 0 ? after : rows.slice(0, index).findLastIndex(shows);
}
