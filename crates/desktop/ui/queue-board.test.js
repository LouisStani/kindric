// Tests of the queue of the control center: `node --test crates/desktop/ui/queue-board.test.js`.
// Requests have the shape of overview.rs's Request.

import { test } from "node:test";
import assert from "node:assert/strict";
import { askedLine, canSetAside, choiceOfKey, handledOf, nextRound, queueOf, saidOf } from "./queue-board.js";

const ask = (id, at, question = "Je fusionne ?") => ({ id, session_id: `s-${id}`, asked_at: at, kind: "ask", question, context: "c", from_reply: true });
const permission = (id, at) => ({ id, session_id: `s-${id}`, asked_at: at, kind: "permission", tool: "Bash", input: { command: "cargo build", description: "Build" } });
const choices = (id, at, questions) => ({ id, session_id: `s-${id}`, asked_at: at, kind: "question", questions });
const ids = (requests) => requests.map((request) => request.id);

test("the oldest request comes first, those put off last in the order they were put off", () => {
  const requests = [ask("c", 30), ask("a", 10), permission("b", 20), ask("d", 10)];
  assert.deepEqual(ids(queueOf(requests)), ["a", "d", "b", "c"]);
  assert.deepEqual(ids(queueOf(requests, ["a"])), ["d", "b", "c", "a"]);
  assert.deepEqual(ids(queueOf(requests, ["b", "a"])), ["d", "c", "b", "a"]);
  assert.deepEqual(ids(queueOf(requests, ["gone"])), ["a", "d", "b", "c"], "an id no longer there changes nothing");
});

test("a round gathers what came since nothing waited, and ends with an empty queue", () => {
  let round = nextRound([], [ask("a", 1), ask("b", 2)]);
  assert.deepEqual(ids(round), ["a", "b"]);
  round = nextRound(round, [ask("b", 2), ask("c", 3)]);
  assert.deepEqual(ids(round), ["a", "b", "c"], "a handled, c new");
  assert.deepEqual(ids(handledOf(round, [ask("b", 2), ask("c", 3)])), ["a"]);
  assert.deepEqual(nextRound(round, []), [], "nothing waits: the next request starts a round");
});

test("an answer says in a few words what it said", () => {
  assert.equal(saidOf({ kind: "allow" }), "allowed");
  assert.equal(saidOf({ kind: "deny" }), "denied");
  assert.equal(saidOf({ kind: "text", text: "oui" }), "oui");
  assert.equal(saidOf({ kind: "choices", answers: { "Quel taux ?": "0,8 %", "Où ?": ["a", "b"] } }), "0,8 % · a, b");
});

test("a request says what it asks in one line", () => {
  assert.equal(askedLine(ask("a", 1, "Je fusionne ?")), "Je fusionne ?");
  assert.equal(askedLine(permission("b", 1)), "wants to run cargo build");
  assert.equal(askedLine(choices("c", 1, [{ question: "Quel taux ?", options: [] }])), "Quel taux ?");
  assert.equal(askedLine(choices("d", 1, [])), "asks a question");
});

test("only a request no hook waits for can be set aside", () => {
  assert.equal(canSetAside(ask("a", 1)), true);
  assert.equal(canSetAside(permission("b", 1)), false);
  assert.equal(canSetAside(choices("c", 1, [])), false);
});

test("a digit picks an option of a question asked alone, the one after the last opens other", () => {
  const one = choices("a", 1, [{ question: "Quel taux ?", options: [{ label: "0,5 %" }, { label: "0,8 %" }] }]);
  assert.deepEqual(choiceOfKey(one, "2"), { question: "Quel taux ?", label: "0,8 %", multiSelect: false });
  assert.deepEqual(choiceOfKey(one, "3"), { question: "Quel taux ?", other: true });
  assert.equal(choiceOfKey(one, "4"), null, "nothing after other");
  assert.equal(choiceOfKey(one, "0"), null);
  assert.equal(choiceOfKey(one, "x"), null);
  const many = choices("m", 1, [{ question: "Où ?", multiSelect: true, options: [{ label: "a" }] }]);
  assert.deepEqual(choiceOfKey(many, "1"), { question: "Où ?", label: "a", multiSelect: true });
  const two = choices("b", 1, [{ question: "A ?", options: [{ label: "1" }] }, { question: "B ?", options: [{ label: "2" }] }]);
  assert.equal(choiceOfKey(two, "1"), null, "several questions: picked with the mouse");
  assert.equal(choiceOfKey(permission("c", 1), "1"), null);
});
