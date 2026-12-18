// Tests of the column of sessions: `node --test crates/desktop/ui/sidebar.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { aboutOf, ageOf, countsOf, isFolded, toggled } from "./sidebar.js";

const session = (more) => ({ short_id: "ab12", account: "louis", state: "working", ...more });

test("an age is one number and one letter", () => {
  const now = 1_000_000_000;
  const ago = (seconds) => ageOf(now / 1000 - seconds, now);
  assert.deepEqual([ago(0), ago(59), ago(60), ago(3599), ago(3600), ago(86399), ago(86400 * 3)], ["now", "now", "1m", "59m", "1h", "23h", "3d"]);
  assert.equal(ago(-30), "now", "a clock a little ahead");
  assert.deepEqual([ageOf(null, now), ageOf(undefined, now)], ["", ""]);
});

test("the second line says what a session asks, before anything else it does", () => {
  assert.equal(aboutOf(session({ asks: true, waiting_for: "run the tests", progress: "testing" })), "asks: run the tests");
  assert.equal(aboutOf(session({ asks: true })), "asks you");
});

test("the second line gives the account, then what the session does", () => {
  assert.equal(aboutOf(session({ progress: "reading main.rs" })), "louis · reading main.rs");
  assert.equal(aboutOf(session({})), "louis · working");
  assert.equal(aboutOf(session({ state: "waiting", finished: true, progress: "reading main.rs" })), "louis · done");
  assert.equal(aboutOf(session({ short_id: null, progress: "reading" })), "louis · in another terminal");
});

test("a session that needs the user is not counted at work too", () => {
  const sessions = [session({}), session({ asks: true }), session({ unread: 2 }), session({ state: "waiting" }), session({ short_id: null })];
  assert.deepEqual(countsOf(sessions), { need: 3, working: 1 });
  assert.deepEqual(countsOf([]), { need: 0, working: 0 });
});

test("a narrow window folds the column without changing what was chosen", () => {
  const wide = { chosen: false, narrow: false, openedNarrow: false };
  assert.equal(isFolded(wide), false);
  assert.equal(isFolded(toggled(wide)), true);
  const narrow = { ...wide, narrow: true };
  assert.equal(isFolded(narrow), true);
  const opened = toggled(narrow);
  assert.equal(isFolded(opened), false);
  assert.equal(opened.chosen, false);
  assert.equal(isFolded(toggled(opened)), true);
});
