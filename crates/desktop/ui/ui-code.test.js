// Tests of ui.js on the page: `node --test crates/desktop/ui/ui-code.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { aboutText, moduleAddress, nextStep } from "./ui-code.js";

const fresh = { ran: false, putOff: null };

test("nothing is asked or run without ui.js", () => {
  assert.deepEqual(nextStep({ runs: false, waiting: false, text: "" }, fresh), { load: false, ask: false });
});

test("a new ui.js is asked about and not run", () => {
  assert.deepEqual(nextStep({ runs: false, waiting: true, text: "a" }, fresh), { load: false, ask: true });
});

test("an approved ui.js runs once per page", () => {
  const code = { runs: true, waiting: false, text: "" };
  assert.equal(nextStep(code, fresh).load, true);
  assert.equal(nextStep(code, { ran: true, putOff: null }).load, false);
});

test("a change is asked about while the approved version runs", () => {
  assert.deepEqual(nextStep({ runs: true, waiting: true, text: "b" }, fresh), { load: true, ask: true });
});

test("a text put off is not asked again, a newer one is", () => {
  const seen = { ran: false, putOff: "a" };
  assert.equal(nextStep({ runs: false, waiting: true, text: "a" }, seen).ask, false);
  assert.equal(nextStep({ runs: false, waiting: true, text: "a2" }, seen).ask, true);
});

test("the dialog says what the code can do and how long it is", () => {
  const about = aboutText({ runs: false, text: "one\ntwo", path: "/d/ui.js" });
  assert.match(about, /^\/d\/ui\.js is new \(2 lines\)/);
  assert.match(about, /type in them/);
  assert.match(aboutText({ runs: true, text: "x\n", path: "p" }), /changed \(1 line\)/);
});

test("the module is asked by the kdui protocol, never from a cache", () => {
  const address = moduleAddress((path, scheme) => `${scheme}://localhost/${path}`);
  assert.match(address, /^kdui:\/\/localhost\/ui\.js\?at=\d+$/);
});
