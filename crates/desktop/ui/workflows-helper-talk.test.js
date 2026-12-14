import { test } from "node:test";
import assert from "node:assert/strict";
import { accountFor, accountNames, differs, helperState, switchNote, talkLines } from "./workflows-helper-talk.js";

const talk = {
  account: "lystriq",
  session: "s-1",
  messages: [
    { from: "user", text: "rename it", at: 1 },
    { from: "helper", text: "Renamed.", at: 2 },
    { from: "kindric", text: "Stopped.", at: 3 },
  ],
  problems: [],
};

test("each message says who speaks", () => {
  assert.deepEqual(talkLines(talk), [
    { from: "user", who: null, text: "rename it" },
    { from: "helper", who: "helper", text: "Renamed." },
    { from: "kindric", who: "kindric", text: "Stopped." },
  ]);
  assert.deepEqual(talkLines(null), []);
});

test("the account is the talk's while it exists, else the first", () => {
  assert.equal(accountFor(talk, ["louis", "lystriq"]), "lystriq");
  assert.equal(accountFor(talk, ["louis"]), "louis");
  assert.equal(accountFor({ account: null }, []), "");
});

test("accounts come as names or as rows of the bar", () => {
  assert.deepEqual(accountNames([{ name: "a" }, "b", { name: "a" }, {}]), ["a", "b"]);
  assert.deepEqual(accountNames(undefined), []);
});

test("the state says a turn going, a failure, or the problems of the last check", () => {
  assert.equal(helperState({ working: true, talk }, null).wrong, false);
  assert.match(helperState({ working: true, talk }, null).text, /locked/);
  assert.deepEqual(helperState({ working: false, talk }, "no kindric"), { text: "no kindric", wrong: true });
  assert.deepEqual(helperState({ working: false, talk: { ...talk, problems: ["a", "b"] } }, null), { text: "last check: 2 problems", wrong: true });
  assert.deepEqual(helperState({ working: false, talk }, null), { text: "", wrong: false });
});

test("a blueprint differs when anything in it moved", () => {
  const one = { id: "b", nodes: [{ id: "n", x: 1 }] };
  assert.equal(differs(one, structuredClone(one)), false);
  assert.equal(differs(one, { id: "b", nodes: [{ id: "n", x: 2 }] }), true);
});

test("another account says a new session, only when one was going", () => {
  assert.match(switchNote(talk, "louis"), /new session/);
  assert.equal(switchNote(talk, "lystriq"), "");
  assert.equal(switchNote({ ...talk, session: null }, "louis"), "");
});
