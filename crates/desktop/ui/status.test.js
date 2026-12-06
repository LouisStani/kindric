// Tests of the status place of the bar: `node --test crates/desktop/ui/status.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { statusOf } from "./status.js";

test("a notice shows even while an error lasts", () => {
  const errors = ["claude agents --json: No such file or directory (os error 2)"];
  assert.deepEqual(statusOf(errors, 'ui.json: unknown piece of bar "clock"', ""), {
    text: 'ui.json: unknown piece of bar "clock"',
    kind: "notice",
  });
});

test("once the notice is gone, the errors, then what lasts", () => {
  assert.deepEqual(statusOf(["one", "two"], "", "louis: login to renew"), { text: "one · two", kind: "error" });
  assert.deepEqual(statusOf([], "", "louis: login to renew"), { text: "louis: login to renew", kind: "lasting" });
  assert.deepEqual(statusOf([], "", ""), { text: "", kind: "lasting" });
});
