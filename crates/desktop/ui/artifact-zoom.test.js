// Tests of the viewer's zoom (decision 837): `node --test crates/desktop/ui/artifact-zoom.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { LARGEST_SCALE, fitView, isFitted, matched, nearestShown, pageBox, panned, resized, toggled, wheelFactor, zoomTo } from "./artifact-zoom.js";

const stage = { width: 1000, height: 500 };
const wide = { width: 2000, height: 500 };
const small = { width: 100, height: 50 };

test("an image opens whole and centred, never larger than it is", () => {
  assert.deepEqual(fitView(wide, stage), { scale: 0.5, x: 0, y: 125 });
  assert.deepEqual(fitView(small, stage), { scale: 1, x: 450, y: 225 });
  // A stage not laid out yet gives no size to fit.
  assert.equal(fitView(wide, { width: 0, height: 0 }).scale, 1);
});

test("a zoom keeps the point of the image under the pointer", () => {
  const image = { width: 2000, height: 1000 };
  const at = { x: 250, y: 100 };
  const before = fitView(image, stage);
  const after = zoomTo(before, 2, at, image, stage);
  assert.equal(after.scale, 2);
  const under = (view) => [(at.x - view.x) / view.scale, (at.y - view.y) / view.scale];
  assert.deepEqual(under(after), under(before));
});

test("a zoom stops at the whole image and at the largest scale", () => {
  const view = fitView(wide, stage);
  assert.deepEqual(zoomTo(view, 0.01, { x: 0, y: 0 }, wide, stage), view);
  assert.equal(zoomTo(view, 1000, { x: 0, y: 0 }, wide, stage).scale, LARGEST_SCALE);
});

test("a drag stops at the edges, and does not move an image that is whole", () => {
  const zoomed = zoomTo(fitView(wide, stage), 1, { x: 500, y: 250 }, wide, stage);
  assert.deepEqual(zoomed, { scale: 1, x: -500, y: 0 });
  assert.deepEqual(panned(zoomed, 100, 40, wide, stage), { scale: 1, x: -400, y: 0 });
  assert.equal(panned(zoomed, 5000, 0, wide, stage).x, 0);
  assert.equal(panned(zoomed, -5000, 0, wide, stage).x, -1000);
  assert.deepEqual(panned(fitView(wide, stage), 30, 30, wide, stage), fitView(wide, stage));
});

test("a double click goes to the real size and back; a small image goes to twice its size", () => {
  const at = { x: 500, y: 250 };
  const real = toggled(fitView(wide, stage), at, wide, stage);
  assert.equal(real.scale, 1);
  assert.deepEqual(toggled(real, at, wide, stage), fitView(wide, stage));
  assert.equal(toggled(fitView(small, stage), at, small, stage).scale, 2);
});

test("a window resized keeps a whole image whole, and the middle of a zoomed one", () => {
  const larger = { width: 1600, height: 900 };
  assert.deepEqual(resized(fitView(wide, stage), wide, stage, larger), fitView(wide, larger));
  const image = { width: 4000, height: 4000 };
  const view = zoomTo(fitView(image, stage), 1, { x: 500, y: 250 }, image, stage);
  const after = resized(view, image, stage, larger);
  assert.equal(after.scale, 1);
  assert.deepEqual([800 - after.x, 450 - after.y], [500 - view.x, 250 - view.y]);
  assert.ok(!isFitted(after, image, larger));
});

test("an image beside another shows the same part of it, at the same size on the screen", () => {
  const half = { width: 500, height: 500 };
  const image = { width: 1000, height: 1000 };
  const view = zoomTo(fitView(image, half), 2, { x: 100, y: 400 }, image, half);
  assert.deepEqual(matched(view, image, half, image, half), view);
  // The same picture with twice the pixels.
  assert.deepEqual(matched(view, image, half, { width: 2000, height: 2000 }, half), { ...view, scale: 1 });
});

test("an image beside another stays whole with it, and keeps its own edges", () => {
  const half = { width: 500, height: 500 };
  const flat = { width: 1000, height: 250 };
  const tall = { width: 250, height: 1000 };
  assert.deepEqual(matched(fitView(flat, half), flat, half, tall, half), fitView(tall, half));
  // The flat image at its left edge: the tall one, not as wide as its half, stays centred.
  const left = panned(zoomTo(fitView(flat, half), 1, { x: 0, y: 0 }, flat, half), 9999, 0, flat, half);
  assert.deepEqual(matched(left, flat, half, tall, half), { scale: 1, x: 125, y: -250 });
});

test("the wheel zooms in upwards and out downwards, by the same amount", () => {
  const up = wheelFactor({ deltaY: -100, deltaMode: 0, ctrlKey: false });
  const down = wheelFactor({ deltaY: 100, deltaMode: 0, ctrlKey: false });
  assert.ok(up > 1 && down < 1);
  assert.ok(Math.abs(up * down - 1) < 1e-9);
  // A pinch has small deltas: each weighs more.
  assert.ok(wheelFactor({ deltaY: -10, deltaMode: 0, ctrlKey: true }) > wheelFactor({ deltaY: -10, deltaMode: 0, ctrlKey: false }));
});

test("a page fills the window, and a zoom leaves it less room", () => {
  assert.deepEqual(pageBox({ width: 1200, height: 800 }, null, 1), { width: 1200, height: 800, scale: 1, x: 0 });
  assert.deepEqual(pageBox({ width: 1200, height: 800 }, null, 2), { width: 600, height: 400, scale: 2, x: 0 });
});

test("a page as wide as a phone stands in the middle, one wider than the window is drawn smaller", () => {
  assert.deepEqual(pageBox({ width: 1200, height: 800 }, 390, 1), { width: 390, height: 800, scale: 1, x: 405 });
  assert.deepEqual(pageBox({ width: 720, height: 800 }, 1440, 1), { width: 1440, height: 1600, scale: 0.5, x: 0 });
  // Zoomed past the window, it starts at its left edge and the stage scrolls.
  assert.deepEqual(pageBox({ width: 600, height: 800 }, 400, 2), { width: 400, height: 400, scale: 2, x: 0 });
});

test("once a file left the list, the next one shown comes, else the one before, else none", () => {
  const rows = [{ shown: "image" }, { shown: "other" }, { shown: "text" }, { shown: "other" }];
  assert.equal(nearestShown(rows, 0), 0);
  assert.equal(nearestShown(rows, 1), 2);
  assert.equal(nearestShown(rows, 3), 2);
  assert.equal(nearestShown([{ shown: "other" }], 0), -1);
  assert.equal(nearestShown([], 0), -1);
});
