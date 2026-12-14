import { test } from "node:test";
import assert from "node:assert/strict";

import { chain, duration, endText, folderName, gaveText, goingCount, history, lastRun, lasted, matching, projectsOf, runningCount, scheduleText, stage, startedByText, startsOf, when } from "./workflows-board.js";

// Local noon, 14 Dec 2026, in seconds and milliseconds.
const NOON = new Date(2026, 11, 14, 12, 0).getTime();
const at = (day, hours, minutes = 0) => Math.floor(new Date(2026, 11, day, hours, minutes).getTime() / 1000);

const triage = {
  blueprint: {
    id: "triage",
    name: "Sentry triage → PR",
    description: "fixes the top Sentry issue, opens a PR",
    nodes: [
      { id: "note", title: "PR ready", kind: "notify" },
      { id: "fix", title: "Fix the top issue", kind: "agent" },
      { id: "start", title: "Start", kind: "start", inputs: [], schedules: [{ when: { every: "week", days: ["mon", "tue", "wed", "thu", "fri"], times: ["08:00"] }, missed: "once", project: "/w/kindric" }], events: [] },
    ],
  },
  problems: [],
  order: ["start", "fix", "note"],
};

const notes = {
  blueprint: { id: "notes", name: "Release notes", description: "from merged PRs", nodes: [{ id: "start", title: "Start", kind: "start", inputs: [{ name: "from_tag" }, { name: "to_tag" }], schedules: [], events: [] }] },
  problems: [],
  order: ["start"],
};

const row = (fields) => ({ id: "r", blueprint: "triage", name: "Sentry triage → PR", project: "/w/kindric", account: null, started_by: { by: "hand" }, started: at(14, 8), ended: null, nodes: [], gave: [], ...fields });
const node = (id, title, pass, state, missing = null) => ({ id, title, kind: "agent", pass, state, missing });

test("dates read as today, yesterday or the day, in local time", () => {
  assert.equal(when(at(14, 8), NOON), "today 08:00");
  assert.equal(when(at(13, 22, 41), NOON), "yesterday 22:41");
  assert.equal(when(at(7, 7), NOON), "Dec 7 07:00");
});

test("durations read in minutes, hours or days", () => {
  assert.equal(duration(30), "under a minute");
  assert.equal(duration(41 * 60), "41 min");
  assert.equal(duration(190 * 60), "3 h 10");
  assert.equal(duration(120 * 60), "2 h");
  assert.equal(duration(50 * 3600), "2 d");
  assert.equal(lasted(row({ started: at(14, 11) }), NOON), "1 h");
});

test("a project shows by its last folder", () => {
  assert.equal(folderName("/home/me/Dev/kindric/"), "kindric");
  assert.equal(folderName("C:\\work\\Socials"), "Socials");
});

test("nodes come as a run meets them, with their short kind", () => {
  assert.deepEqual(chain(triage).map((one) => one.kind), ["start", "agent", "notify"]);
  assert.deepEqual(chain({ blueprint: { nodes: [{ id: "a", title: "A", kind: "strange" }] } }), [{ id: "a", title: "A", kind: "command" }]);
});

test("a blueprint says how it starts and what a missed start does", () => {
  assert.deepEqual(startsOf(triage.blueprint), { line: "weekdays 08:00", detail: "missed: runs once at next start" });
  assert.deepEqual(startsOf(notes.blueprint), { line: "by hand or by an agent", detail: "inputs: from_tag, to_tag" });
  const listening = { nodes: [{ kind: "start", inputs: [], schedules: [], events: [{ on: "pr_opened", project: "/w/Socials" }] }] };
  assert.deepEqual(startsOf(listening), { line: "event: PR opened", detail: "Socials" });
  assert.equal(scheduleText({ when: { every: "minutes", minutes: 15 } }), "every 15 min");
  assert.equal(scheduleText({ when: { every: "week", days: ["sun", "mon"], times: ["07:00", "19:00"] } }), "Mon, Sun 07:00, 19:00");
  assert.equal(scheduleText({ when: { every: "week", days: ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], times: ["07:30"] } }), "every day 07:30");
});

test("the bar counts the runs going and the launches waiting", () => {
  const listing = { runs: [row({ id: "a" }), row({ id: "b", ended: { at: at(14, 9), end: "finished" } }), row({ id: "c", blueprint: "notes" })], waiting: [{ id: "w", blueprint: "triage" }] };
  assert.equal(goingCount(listing), 3);
  assert.equal(runningCount(listing, "triage"), 2);
  assert.equal(runningCount(listing, "notes"), 1);
  assert.equal(lastRun(listing, "triage").id, "a");
  assert.equal(lastRun(listing, "other"), null);
  assert.equal(goingCount(undefined), 0);
});

test("a going run says where it is, its pass, a wait for an account and what sent it back", () => {
  const going = row({
    nodes: [
      node("start", "Start", 1, { state: "done", at: 1, seq: 1 }),
      node("fix", "Fix the top issue", 2, { state: "running" }),
      node("review", "Review", 1, { state: "waiting", until: at(14, 14), why: "account louis at its limit" }),
      node("sum", "Sum up", 1, { state: "done", at: 3, seq: 3 }, "the risk list"),
      node("note", "PR ready", 0, null),
    ],
  });
  const seen = stage(going, NOON);
  assert.deepEqual(seen.boxes.map((box) => box.state), ["done", "running", "waiting", "done", "none"]);
  assert.equal(seen.head, "2/5 · Fix the top issue, Review");
  assert.deepEqual(seen.badges, [
    { kind: "back", text: "Sum up lacks the risk list" },
    { kind: "pass", text: "Fix the top issue pass 2" },
    { kind: "waiting", text: "account louis at its limit · resumes today 14:00" },
  ]);
  assert.equal(stage(row({ nodes: [node("start", "Start", 0, null)] }), NOON).head, "0/1 · starting");
});

test("an ended run says only how it ended", () => {
  const ended = row({ ended: { at: at(14, 9), end: "stopped" }, nodes: [node("start", "Start", 1, { state: "done", at: 1, seq: 1 }), node("fix", "Fix", 9, { state: "stopped", at: 2 })] });
  assert.deepEqual(stage(ended, NOON), { boxes: [{ id: "start", title: "Start", state: "done", pass: 1 }, { id: "fix", title: "Fix", state: "stopped", pass: 9 }], done: 1, total: 2, head: "1/2 · stopped by you", badges: [] });
  assert.equal(endText({ end: "finished" }), "finished");
});

test("who started a run reads in a few words", () => {
  assert.equal(startedByText({ by: "hand" }), "by hand");
  assert.equal(startedByText({ by: "session", session: "3f2a9c01-aaaa" }), "session 3f2a9c01");
  assert.equal(startedByText({ by: "schedule", late: true }), "schedule · missed, ran at start");
  assert.equal(startedByText({ by: "event", what: "PR #212 opened" }), "event: PR #212 opened");
});

test("what a run gave shows last node first, on one line, cut after three", () => {
  const gave = [{ node: "a", name: "one", value: "1" }, { node: "b", name: "two", value: "line\nbreak" }, { node: "c", name: "three", value: "3" }, { node: "d", name: "pr_url", value: "https://x/1" }];
  assert.equal(gaveText(row({ gave })), "pr_url https://x/1 · three 3 · two line break · +1");
});

test("the history keeps the runs ended in the last 30 days", () => {
  const listing = { runs: [row({ id: "going" }), row({ id: "recent", ended: { at: at(10, 8), end: "finished" } }), row({ id: "old", ended: { at: at(14, 8) - 31 * 86400, end: "finished" } })] };
  assert.deepEqual(history(listing, NOON).map((one) => one.id), ["recent"]);
});

test("projects are listed once, by folder name", () => {
  assert.deepEqual(projectsOf([row({ project: "/w/Socials" }), row({ project: "/w/kindric" }), row({ project: "/w/Socials" })]), ["/w/kindric", "/w/Socials"]);
});

test("a search keeps the blueprints whose name or description has every word", () => {
  assert.deepEqual(matching([triage, notes], "sentry PR").map((one) => one.blueprint.id), ["triage"]);
  assert.deepEqual(matching([triage, notes], "merged").map((one) => one.blueprint.id), ["notes"]);
  assert.equal(matching([triage, notes], " ").length, 2);
});
