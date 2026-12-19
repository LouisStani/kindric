import { test } from "node:test";
import assert from "node:assert/strict";

import { Pulls } from "./pulls.js";

const CART = { account: "work", short_id: "1-1" };
const found = (number) => ({ type: "found", pull: { number, state: "open", checks: [] }, others: [] });

// A reader whose answers come when the test says.
function reader() {
  const asked = [];
  const read = (session, wanted) => new Promise((give, refuse) => asked.push({ session, wanted, give, refuse }));
  return { asked, read };
}

const settle = () => new Promise((done) => setImmediate(done));

function store(read) {
  const clock = { now: 1_000_000 };
  const told = [];
  return { clock, told, pulls: new Pulls({ read, onChange: (session) => told.push(session.short_id), now: () => clock.now }) };
}

test("a session is read once at a time, and its page is told", async () => {
  const { asked, read } = reader();
  const { pulls, told } = store(read);
  const shown = [{ session: CART, stamp: "a", looked: false, working: false }];
  pulls.follow(shown);
  pulls.follow(shown);
  pulls.refresh(CART);
  assert.equal(asked.length, 1);
  asked[0].give(found(42));
  await settle();
  assert.equal(pulls.of({ ...CART }).answer.pull.number, 42);
  assert.deepEqual(told, ["1-1", "1-1"]);
});

test("the one chosen replaces the one being read, whatever comes first", async () => {
  const { asked, read } = reader();
  const { pulls } = store(read);
  pulls.refresh(CART, "a");
  pulls.choose(CART, "https://github.com/a/b/pull/41");
  assert.equal(asked[1].wanted, "https://github.com/a/b/pull/41");
  asked[1].give(found(41));
  asked[0].give(found(42));
  await settle();
  assert.equal(pulls.of(CART).answer.pull.number, 41);
  assert.equal(pulls.of(CART).stamp, "a");
});

test("offline for a moment, what was read stays, with the reason", async () => {
  const { asked, read } = reader();
  const { pulls } = store(read);
  pulls.refresh(CART);
  asked[0].give(found(42));
  await settle();
  pulls.refresh(CART);
  asked[1].refuse("offline");
  await settle();
  assert.equal(pulls.of(CART).answer.pull.number, 42);
  assert.equal(pulls.of(CART).problem, "offline");
  pulls.refresh(CART);
  asked[2].give(found(42));
  await settle();
  assert.equal(pulls.of(CART).problem, null);
});

test("a session gone is forgotten", async () => {
  const { asked, read } = reader();
  const { pulls } = store(read);
  pulls.refresh(CART);
  asked[0].give(found(42));
  await settle();
  pulls.keepOnly((session) => session.short_id === "1-1");
  assert.ok(pulls.of(CART));
  pulls.keepOnly(() => false);
  assert.equal(pulls.of(CART), undefined);
});
