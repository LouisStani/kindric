import { test } from "node:test";
import assert from "node:assert/strict";
import { Press } from "./press.js";

const later = () => new Promise((resolve) => setTimeout(resolve, 5));

function page() {
  const [box, outside] = [new EventTarget(), new EventTarget()];
  const drawn = { times: 0 };
  return { press: new Press(box, () => (drawn.times += 1), outside), box, outside, drawn };
}

test("a page not pressed is drawn at once", () => {
  assert.equal(page().press.putsOff(), false);
});

test("a draw asked during a press comes once, after the click", async () => {
  const { press, box, outside, drawn } = page();
  box.dispatchEvent(new Event("pointerdown"));
  assert.equal(press.putsOff(), true);
  assert.equal(press.putsOff(), true);
  outside.dispatchEvent(new Event("pointerup"));
  assert.equal(drawn.times, 0, "the click has not come yet");
  assert.equal(press.putsOff(), false, "what the click does is drawn at once");
  await later();
  assert.equal(drawn.times, 1);
});

test("a press without a draw asked draws nothing", async () => {
  const { box, outside, drawn } = page();
  box.dispatchEvent(new Event("pointerdown"));
  outside.dispatchEvent(new Event("pointerup"));
  await later();
  assert.equal(drawn.times, 0);
});

test("a drag that takes the pointer away ends the press", async () => {
  const { press, box, outside, drawn } = page();
  box.dispatchEvent(new Event("pointerdown"));
  press.putsOff();
  outside.dispatchEvent(new Event("pointercancel"));
  await later();
  assert.equal(drawn.times, 1);
  assert.equal(press.putsOff(), false);
});

test("a second press at once keeps the draw for its own release", async () => {
  const { press, box, outside, drawn } = page();
  box.dispatchEvent(new Event("pointerdown"));
  press.putsOff();
  outside.dispatchEvent(new Event("pointerup"));
  box.dispatchEvent(new Event("pointerdown"));
  await later();
  assert.equal(drawn.times, 0);
  outside.dispatchEvent(new Event("pointerup"));
  await later();
  assert.equal(drawn.times, 1);
});
