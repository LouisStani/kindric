// Tests of the atlas's scene (decision 305): `node --test crates/desktop/ui/atlas.test.js`. The memory below has
// the shape atlas.rs gives: a core, small projects, galaxies of parts.

import { test } from "node:test";
import assert from "node:assert/strict";
import { buildScene, moveCenters, placeInForm, FORMS, seeded, anglesOf, projectPoint, groundUnder, healthByPath, worstOf, sunPaths, problemGroups, nextProblem, againPaths, problemLabel, readerText, actionsFor, linkTarget, fixAllPrompt, triageCards, cardsOfKind, kindCounts, nextCard, cardProblems, cardActions, mainAction, excerptOf, noteLines, gasPuffs, puffPoint, formReach, overviewOf, orbitPoint, orbitNormal, planetAxis, planetFrame } from "./atlas-scene.js";

function note(path, { bytes = 1200, lost = false } = {}) {
  return { path, description: path, date: "2026-11-01", lost, bytes };
}

function part(kind, label, count, prefix, extra = {}) {
  return { kind, label, notes: Array.from({ length: count }, (_, index) => note(`${prefix}/${kind}-${index}.md`, extra)) };
}

// A project of `decisions` decisions in runs of 24, as atlas.rs cuts them.
function project(name, decisions, { galaxy = decisions > 24, lost = 0 } = {}) {
  const prefix = `projets/${name}`;
  const parts = [part("knowledge", "knowledge", 5, prefix), part("lessons", "lessons", 1, prefix)];
  if (lost > 0) parts.push(part("others", "others", lost, prefix, { lost: true }));
  for (let start = 0; start < decisions; start += 24) {
    const count = Math.min(24, decisions - start);
    parts.push({ kind: "decisions", label: `${start + 1}–${start + count}`, notes: Array.from({ length: count }, (_, index) => note(`${prefix}/decisions/${start + index}.md`)) });
  }
  return { name, sun: { notes: [note(`${prefix}/status/now.md`)], updated: "2026-11-01", last_decision: "2026-11-02", stale: true }, parts, galaxy };
}

function memory() {
  return {
    center: { name: "", sun: null, parts: [part("global", "global", 4, "global"), part("skills", "skills", 7, "skills")], galaxy: false },
    systems: [
      project("big", 290),
      project("kindric", 284),
      project("middle", 150, { lost: 3 }),
      project("small", 8, { galaxy: false }),
      project("tiny", 1, { galaxy: false }),
      project("other", 60),
    ],
    warnings: [],
  };
}

function distance(a, b) {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
}

test("no project touches another one or the core, now and later", () => {
  const scene = buildScene(memory());
  for (const clock of [0, 7.5, 120]) {
    moveCenters(scene, clock);
    const projects = scene.projects;
    for (let i = 0; i < projects.length; i += 1) {
      for (let j = i + 1; j < projects.length; j += 1) {
        const [a, b] = [projects[i], projects[j]];
        assert.ok(distance(a.center, b.center) >= a.radius + b.radius, `${a.name} and ${b.name} overlap at ${clock} s`);
      }
    }
  }
});

test("a galaxy has a system for each part and one for its status; a small project has one", () => {
  const atlas = memory();
  const scene = buildScene(atlas);
  for (const source of atlas.systems) {
    const built = scene.projects.find((each) => each.name === source.name);
    assert.equal(built.systems.length, source.galaxy ? source.parts.length + 1 : 1, source.name);
  }
});

test("every file is drawn once: a planet, or a status on its sun", () => {
  const atlas = memory();
  const scene = buildScene(atlas);
  const all = (system) => [...system.parts.flatMap((each) => each.notes), ...(system.sun?.notes ?? [])].map((each) => each.path);
  const expected = [...all(atlas.center), ...atlas.systems.flatMap(all)].sort();
  const drawn = scene.systems.flatMap((system) => [...system.planets.map((planet) => planet.note.path), ...(system.status ?? []).map((each) => each.path)]).sort();
  assert.deepEqual(drawn, expected);
});

test("a file keeps its kind of planet when the projects around it change", () => {
  const first = buildScene(memory());
  const fewer = memory();
  fewer.systems = fewer.systems.filter((each) => each.name !== "big");
  const second = buildScene(fewer);
  const types = (scene) => new Map(scene.systems.flatMap((system) => system.planets.map((planet) => [planet.note.path, planet.type])));
  const before = types(first);
  for (const [path, type] of types(second)) assert.equal(type, before.get(path), path);
});

test("a file INDEX.md does not name is a rock without rings", () => {
  const planets = buildScene(memory()).systems.flatMap((system) => system.planets);
  const lost = planets.filter((planet) => planet.note.lost);
  assert.equal(lost.length, 3);
  for (const planet of lost) {
    assert.equal(planet.type, "rock");
    assert.equal(planet.ring, false);
  }
});

test("only a lessons file with a lesson given again still listed is red", () => {
  const again = { path: "projets/kindric/lessons/lecons.md", level: "doubt", kind: "lesson-again", reason: "2026-11-01 menu, 2026-11-05 menu", line: 6 };
  const other = { path: "projets/kindric/knowledge/big.md", level: "doubt", kind: "big-note", reason: "25 KB", line: null };
  assert.deepEqual([...againPaths([again, other, { ...again, line: 9 }])], ["projets/kindric/lessons/lecons.md"]);
  // Set aside, it is no longer listed: nothing is red.
  assert.equal(againPaths([other]).size, 0);
  assert.equal(problemLabel(again), "a lesson given again: 2026-11-01 menu, 2026-11-05 menu");
  assert.deepEqual(actionsFor(again), ["dismiss"]);
});

test("every form puts the status at the centre of its galaxy and the other systems away from it", () => {
  for (const form of FORMS) {
    const random = seeded(7);
    assert.equal(placeInForm(form, 0, 15, random).radius, 0, form);
    for (let k = 1; k < 15; k += 1) assert.ok(placeInForm(form, k, 15, random).radius > 0, `${form} ${k}`);
  }
});

test("the point found under the pointer is drawn under the pointer", () => {
  const screen = { width: 1400, height: 860, lens: 946 };
  const camera = { target: { x: 120, y: -40, z: 300 }, dist: 2500, yaw: 0.6, pitch: 0.55 };
  for (const [x, y] of [[700, 430], [200, 150], [1300, 800], [900, 600]]) {
    const ground = groundUnder(camera, screen, x, y);
    const seen = projectPoint(camera, anglesOf(camera), screen, ground);
    assert.ok(Math.abs(seen.x - x) < 1e-6 && Math.abs(seen.y - y) < 1e-6, `${x},${y} came back at ${seen.x},${seen.y}`);
  }
});

// ----- Health (decision 537) -----

const finding = (path, level, kind = "dead-link", reason = "[[gone]]", line = null) => ({ path, level, kind, reason, line });

test("a note with a broken and a doubtful finding counts as broken", () => {
  const levels = healthByPath([finding("a.md", "doubt", "big-note", "25 KB"), finding("a.md", "broken"), finding("b.md", "doubt", "big-note", "30 KB")]);
  assert.equal(levels.get("a.md"), "broken");
  assert.equal(levels.get("b.md"), "doubt");
  assert.equal(worstOf(levels, ["b.md", "c.md"]), "doubt");
  assert.equal(worstOf(levels, ["c.md", "b.md", "a.md"]), "broken");
  assert.equal(worstOf(levels, ["c.md"]), null);
});

test("a project's sun stands for its status notes and its INDEX.md, the core's for nothing", () => {
  const scene = buildScene(memory());
  const small = scene.projects.find((each) => each.name === "small");
  assert.deepEqual(sunPaths(small.systems[0]), ["projets/small/status/now.md", "projets/small/INDEX.md"]);
  const galaxy = scene.projects.find((each) => each.galaxy);
  assert.deepEqual(sunPaths(galaxy.systems[0]), [`projets/${galaxy.name}/status/now.md`, `projets/${galaxy.name}/INDEX.md`]);
  assert.deepEqual(sunPaths(galaxy.systems[1]), []);
  assert.deepEqual(sunPaths(scene.core.systems[0]), []);
});

test("the list shows the broken findings before the doubtful ones, each in its order", () => {
  const groups = problemGroups([finding("d1.md", "doubt"), finding("b1.md", "broken"), finding("d2.md", "doubt"), finding("b2.md", "broken")]);
  assert.deepEqual(groups.map((group) => [group.level, group.items.map((each) => each.path)]), [["broken", ["b1.md", "b2.md"]], ["doubt", ["d1.md", "d2.md"]]]);
  assert.deepEqual(problemGroups([finding("d1.md", "doubt")]).map((group) => group.level), ["doubt"]);
  assert.equal(problemLabel(finding("a.md", "broken")), "dead link [[gone]]");
  assert.equal(problemLabel({ ...finding("a.md", "doubt"), kind: "a-kind-to-come", reason: "said as it is" }), "said as it is");
});

test("once a problem is dealt with, the one that took its place in the list opens", () => {
  const keyed = (path, level) => ({ ...finding(path, level), key: path });
  const before = [keyed("d1.md", "doubt"), keyed("b1.md", "broken"), keyed("d2.md", "doubt"), keyed("b2.md", "broken")];
  const without = (gone) => before.filter((each) => each.key !== gone);
  // The list reads b1, b2, d1, d2: the place counts, not the order of the findings given.
  assert.equal(nextProblem(before, without("b2.md"), "b2.md").key, "d1.md");
  assert.equal(nextProblem(before, without("b1.md"), "b1.md").key, "b2.md");
  // The last one dealt with: the one before it; nothing left: nothing to open.
  assert.equal(nextProblem(before, without("d2.md"), "d2.md").key, "d1.md");
  assert.equal(nextProblem([keyed("a.md", "doubt")], [], "a.md"), null);
  // Still listed after the action (a dead link kept on another line): it is skipped.
  assert.equal(nextProblem(before, before, "b2.md").key, "d1.md");
  // Fixed from a planet, the problem may sit anywhere: the first one left opens when it is unknown.
  assert.equal(nextProblem(before, without("zz.md"), "zz.md").key, "b1.md");
});

test("the reader finds a line of the file once the header and the blank lines after it are cut", () => {
  const text = "---\ndescription: a\nupdated: 2026-11-01\n---\n\n- one\n- two [[gone]]\n\n";
  assert.deepEqual(readerText(text, 7), { lines: ["- one", "- two [[gone]]"], at: 1 });
  assert.equal(readerText(text, 2).at, -1);
  assert.equal(readerText(text).at, -1);
  assert.deepEqual(readerText("no header\r\n[[x]]", 2), { lines: ["no header", "[[x]]"], at: 1 });
});

// ----- The buttons (decision 540) -----

test("each problem gets the buttons that fit it, and can always be set aside", () => {
  const of = (kind, path, line = null, reason = "") => actionsFor({ kind, path, line, reason, level: "doubt" });
  assert.deepEqual(of("old-status", "projets/api/status/old.md"), ["archive", "dismiss"]);
  assert.deepEqual(of("job-folder-gone", "projets/api/status/old.md", 4), ["archive", "dismiss"]);
  assert.deepEqual(of("cited-path-gone", "projets/api/status/archive/old.md", 4), ["dismiss"]);
  assert.deepEqual(of("dead-link", "projets/api/knowledge/a.md", 3, "[[gone]]"), ["relink", "unlink", "dismiss"]);
  // A long note is for the session that fixes them all: here it can only be set aside.
  assert.deepEqual(of("big-note", "projets/api/knowledge/fiche.md", null, "126 KB"), ["dismiss"]);
  assert.deepEqual(of("not-indexed", "projets/api/knowledge/b.md"), ["dismiss"]);
});

test("the link comes from a finding, and one session is asked to fix them all", () => {
  assert.equal(linkTarget({ reason: "[[roblox/README]]" }), "roblox/README");
  const findings = [
    { path: "projets/api/knowledge/fiche.md", line: null, kind: "big-note", reason: "126 KB", level: "doubt" },
    { path: "projets/api/INDEX.md", line: 4, kind: "indexed-missing", reason: "status/gone.md", level: "broken" },
  ];
  const prompt = fixAllPrompt(findings, "/home/u/.kindric/memory").split("\n");
  assert.equal(prompt[0], "The memory of kindric, in /home/u/.kindric/memory, has 2 problems found by its health check:");
  // The broken ones first, each with its file, its line and what is wrong.
  assert.deepEqual(prompt.slice(1, 3), ["- projets/api/INDEX.md:4 : INDEX.md names a missing file: status/gone.md", "- projets/api/knowledge/fiche.md : 126 KB: long for an agent to read"]);
  assert.ok(prompt.some((line) => line.startsWith("Never change a decision (decisions/), nor a note written by the user") && line.includes("INDEX.md files are the exception")));
  // A skill is not split: it only loads its own file. A supersedes is in a decision: left alone.
  assert.ok(prompt.some((line) => line.includes("outside projets/ (a skill, a global note), leave it as it is")));
  assert.ok(prompt.includes("- a supersedes naming no file: it is in a decision, leave it;"));
  assert.match(prompt[prompt.length - 1], /^When you are done, tell me what you changed/);
});

// ----- Sorting, a note at a time (decision 574) -----

test("a note's problems make one card, the notes with a broken one first", () => {
  const cards = triageCards([
    finding("projets/a/status/s.md", "doubt", "old-status", "not written to for 20 days"),
    finding("projets/a/INDEX.md", "broken", "indexed-missing", "AGENTS.md", 9),
    finding("projets/a/status/s.md", "doubt", "cited-path-gone", "~/gone", 4),
    finding("projets/a/knowledge/k.md", "doubt", "big-note", "30 KB"),
  ]);
  assert.deepEqual(cards.map((card) => [card.path, card.level, card.findings.length]), [
    ["projets/a/INDEX.md", "broken", 1],
    ["projets/a/status/s.md", "doubt", 2],
    ["projets/a/knowledge/k.md", "doubt", 1],
  ]);
  assert.deepEqual(cardsOfKind(cards, "cited-path-gone").map((card) => card.path), ["projets/a/status/s.md"]);
  assert.equal(cardsOfKind(cards, null).length, 3);
});

test("the filters count each kind, in the list's order", () => {
  const counts = kindCounts([
    finding("a.md", "doubt", "old-status", "old"),
    finding("b.md", "doubt", "cited-path-gone", "~/x", 2),
    finding("c.md", "broken"),
    finding("d.md", "doubt", "old-status", "old"),
  ]);
  assert.deepEqual(counts, [{ kind: "dead-link", count: 1, level: "broken" }, { kind: "old-status", count: 2, level: "doubt" }, { kind: "cited-path-gone", count: 1, level: "doubt" }]);
});

test("after an action the card stays while it holds a problem, else the next one takes its place", () => {
  const before = [
    finding("a.md", "doubt", "dead-link", "[[x]]", 3),
    finding("a.md", "doubt", "dead-link", "[[y]]", 5),
    finding("b.md", "doubt", "old-status", "old"),
    finding("c.md", "doubt", "old-status", "old"),
  ];
  // One of two links fixed: the same card, its other link left.
  assert.equal(nextCard(before, before.slice(1), "a.md").path, "a.md");
  // Its broken link fixed, a card moves behind the broken ones: still that card, not its old place.
  const mixed = [finding("m.md", "broken", "dead-link", "[[x]]", 3), finding("m.md", "doubt", "old-status", "old"), finding("n.md", "broken")];
  assert.equal(nextCard(mixed, mixed.slice(1), "m.md").path, "m.md");
  // The card emptied: the one in its place; the last one: the one before; nothing left: null.
  assert.equal(nextCard(before, before.slice(2), "a.md").path, "b.md");
  assert.equal(nextCard(before, before.slice(0, 3), "c.md").path, "b.md");
  assert.equal(nextCard([before[2]], [], "b.md"), null);
  // Within a filter, its cards only.
  assert.equal(nextCard(before, before.slice(0, 2).concat(before[3]), "b.md", "old-status").path, "c.md");
  assert.equal(nextCard(before, before.slice(0, 2), "c.md", "old-status"), null);
});

test("a card says each kind once and offers what repairs it first", () => {
  const status = {
    path: "projets/a/status/s.md",
    findings: [
      finding("projets/a/status/s.md", "doubt", "old-status", "not written to for 20 days, 296 decisions since"),
      finding("projets/a/status/s.md", "doubt", "cited-path-gone", "~/one", 3),
      finding("projets/a/status/s.md", "doubt", "cited-path-gone", "~/two", 4),
    ],
  };
  assert.deepEqual(cardProblems(status).map((line) => line.text), ["not written to for 20 days, 296 decisions since", "cites 2 paths no longer there"]);
  assert.deepEqual(cardActions(status), { actions: ["archive", "dismiss"], link: null });
  assert.equal(mainAction(cardActions(status).actions), "archive");

  const links = { path: "projets/a/knowledge/k.md", findings: [finding("projets/a/knowledge/k.md", "broken", "dead-link", "[[x]]", 7), finding("projets/a/knowledge/k.md", "broken", "dead-link", "[[y]]", 9)] };
  const { actions, link } = cardActions(links);
  assert.deepEqual(actions, ["relink", "unlink", "dismiss"]);
  assert.equal(link.reason, "[[x]]");
  assert.equal(mainAction(actions), "relink");
  assert.deepEqual(cardProblems(links).map((line) => line.text), ["2 dead links"]);

  assert.equal(mainAction(cardActions({ path: "g.md", findings: [finding("projets/a/lessons/lecons.md", "doubt", "lesson-again", "2026-11-05 a lesson", 10)] }).actions), "dismiss");
  assert.equal(mainAction(cardActions({ path: "k.md", findings: [finding("projets/a/knowledge/k.md", "doubt", "big-note", "30 KB")] }).actions), "dismiss");
});

test("a line is cut around what is wrong in it, which stays whole", () => {
  const text = (excerpt) => excerpt.parts.map((part) => (part.marked ? `[${part.text}]` : part.text)).join("");
  // Short: not cut.
  const short = excerptOf("- see ~/gone here", ["~/gone"]);
  assert.equal(text(short), "- see [~/gone] here");
  assert.deepEqual([short.cutStart, short.cutEnd, short.whole], [false, false, false]);
  // Long, the mark in the middle: cut on both sides, the mark whole and in the window.
  const line = `${"a".repeat(100)} ~/Dev/Proj/kindric/.claude/worktrees/memory ${"b".repeat(100)}`;
  const middle = excerptOf(line, ["~/Dev/Proj/kindric/.claude/worktrees/memory"], 60);
  assert.equal(text(middle).length, 62);
  assert.match(text(middle), /^a+ \[~\/Dev\/Proj\/kindric\/\.claude\/worktrees\/memory\] b+$/);
  assert.deepEqual([middle.cutStart, middle.cutEnd], [true, true]);
  // At the start: nothing cut before it.
  const start = excerptOf(`~/gone ${"c".repeat(100)}`, ["~/gone"], 40);
  assert.deepEqual([start.cutStart, start.cutEnd], [false, true]);
  assert.equal(text(start), `[~/gone] ${"c".repeat(33)}`);
  // Two marks on a line: both marked.
  assert.equal(text(excerptOf("AGENTS.md and CLAUDE.md", ["AGENTS.md", "CLAUDE.md"])), "[AGENTS.md] and [CLAUDE.md]");
  // No mark in the line: its start, the line itself being the problem.
  const lesson = excerptOf("x".repeat(120), ["not there"], 80);
  assert.deepEqual([lesson.parts[0].text.length, lesson.cutEnd, lesson.whole], [80, true, true]);
});

test("a card shows the lines in question, or the first lines of text with their numbers", () => {
  const text = "---\ndescription: a\n---\n\n- one\n\n- two ~/gone\n- three\n- four\n- five\n";
  assert.deepEqual(noteLines(text, [7]), [{ number: 7, text: "- two ~/gone" }]);
  assert.deepEqual(noteLines(text, []).map((line) => line.number), [5, 7, 8, 9]);
  assert.deepEqual(noteLines(text, [], 2).map((line) => line.text), ["- one", "- two ~/gone"]);
  assert.deepEqual(noteLines("no header\nx", []).map((line) => line.number), [1, 2]);
  assert.deepEqual(noteLines(text, [99]), []);
});

// ----- The gas (decision 586) -----

test("a galaxy's gas is puffs around its systems, a small project's fewer around its sun, the same each time", () => {
  const scene = buildScene(memory());
  const again = buildScene(memory());
  const galaxy = scene.projects.find((project) => project.name === "big");
  const small = scene.projects.find((project) => project.name === "small");
  assert.equal(galaxy.puffs.length, 64);
  assert.equal(small.puffs.length, 16);
  assert.equal(galaxy.puffs.filter((puff) => puff.dark).length, 9);
  assert.deepEqual(again.projects.find((project) => project.name === "big").puffs, galaxy.puffs);
  for (const project of [galaxy, small]) {
    for (const puff of project.puffs) {
      const at = puffPoint(project, puff, 0);
      const away = Math.hypot(at.x - project.center.x, at.y - project.center.y, at.z - project.center.z);
      assert.ok(away <= project.radius * 1.6, `${project.name}: a puff ${away.toFixed(0)} away, radius ${project.radius.toFixed(0)}`);
    }
  }
  // It turns with the galaxy: the same distance from its middle later.
  const [first] = galaxy.puffs;
  const distance = (clock) => {
    const at = puffPoint(galaxy, first, clock);
    return Math.hypot(at.x - galaxy.center.x, at.y - galaxy.center.y, at.z - galaxy.center.z);
  };
  assert.ok(Math.abs(distance(0) - distance(40)) < 1e-6);
  assert.notDeepEqual(puffPoint(galaxy, first, 0), puffPoint(galaxy, first, 40));
  assert.equal(gasPuffs(small, seeded(1)).length, 16);
});

test("a project's gas has several colours of its own nebula, and two projects side by side have different ones", () => {
  const scene = buildScene(memory());
  const galaxy = scene.projects.find((project) => project.name === "big");
  const tones = new Set(galaxy.puffs.filter((puff) => !puff.dark).map((puff) => puff.tone));
  assert.ok(tones.size >= 3, `only ${[...tones]}`);
  for (const puff of galaxy.puffs) assert.ok(galaxy.nebula[puff.tone], `tone ${puff.tone}`);
  const around = scene.projects.filter((project) => !project.isCore);
  for (let index = 1; index < around.length; index += 1) assert.notDeepEqual(around[index].nebula, around[index - 1].nebula);
});

test("a galaxy of more systems reaches farther, as crowded as a small one, in every form", () => {
  for (const form of FORMS) {
    const farthest = (n) => {
      const random = seeded(3);
      return Math.max(...Array.from({ length: n }, (_, k) => placeInForm(form, k, n, random).radius));
    };
    for (const n of [8, 34, 132]) assert.ok(farthest(n) <= formReach(n) * 1.3, `${form} ${n}: ${farthest(n).toFixed(0)}`);
    assert.ok(farthest(132) > farthest(34) * 1.4, `${form}: ${farthest(34).toFixed(0)} then ${farthest(132).toFixed(0)}`);
  }
  // As crowded within half as much again: the systems over the area they take.
  const crowd = (n) => n / formReach(n) ** 2;
  assert.ok(crowd(34) / crowd(132) < 1.5 && crowd(132) / crowd(34) < 1.5, `${crowd(34)} and ${crowd(132)}`);
});

test("a galaxy's gas grows with its systems", () => {
  const atlas = memory();
  atlas.systems.push(project("huge", 24 * 150));
  const huge = buildScene(atlas).projects.find((each) => each.name === "huge");
  assert.equal(huge.puffs.length, huge.systems.length * 2);
});

test("the biggest project has a side of its own, and the overview reaches every project", () => {
  const atlas = memory();
  atlas.systems.push(project("huge", 24 * 150));
  const scene = buildScene(atlas);
  const huge = scene.projects.find((each) => each.name === "huge");
  const others = scene.projects.filter((each) => !each.isCore && each !== huge);
  assert.ok(huge.center.x < 0, `huge at x ${huge.center.x.toFixed(0)}`);
  const middle = others.reduce((sum, each) => sum + each.center.x, 0) / others.length;
  assert.ok(middle > 0, `the others around x ${middle.toFixed(0)}`);
  const { middle: at, reach } = overviewOf(scene.projects);
  for (const each of scene.projects) {
    assert.ok(Math.hypot(each.center.x - at.x, each.center.y - at.y, each.center.z - at.z) + each.radius <= reach + 1e-6, each.name);
  }
});

// ----- The frame a planet is lit and turned in (real 3D, the decision after 715) -----

const angleBetween = (a, b) => Math.acos(Math.max(-1, Math.min(1, a[0] * b[0] + a[1] * b[1] + a[2] * b[2])));
const frameSystem = { center: { x: 0, y: 0, z: 0 }, inc: 0, node: 0 };
const frameCamera = { target: { x: 0, y: 0, z: 0 }, dist: 200, yaw: 0, pitch: 0.06 };
const frameTurn = planetAxis({ system: frameSystem, look3d: { seed: 0.3, tilt: 0.2 } });

test("the orbit normal stands square to the orbit", () => {
  const s = { center: { x: 0, y: 0, z: 0 }, inc: 0.5, node: 1.2 };
  const n = orbitNormal(s);
  for (const angle of [0, 1, 2.5, 4]) {
    const p = orbitPoint(s, 10, angle);
    assert.ok(Math.abs(p.x * n.x + p.y * n.y + p.z * n.z) < 1e-9);
  }
});

test("seen edge on, the light never jumps as a planet passes in front of its sun and behind it", () => {
  const angles = anglesOf(frameCamera);
  let last = null;
  let worst = 0;
  for (let k = 0; k <= 720; k += 1) {
    const at = orbitPoint(frameSystem, 30, (k / 720) * Math.PI * 2);
    const { light } = planetFrame(frameCamera, angles, at, frameSystem.center, frameTurn);
    if (last) worst = Math.max(worst, angleBetween(last, light));
    last = light;
  }
  assert.ok(worst < (3 * Math.PI) / 180, `a step of ${(worst * 180) / Math.PI} degrees`);
});

test("behind its sun a planet is lit on the side it shows, in front of it on the far side", () => {
  const angles = anglesOf(frameCamera);
  const behind = planetFrame(frameCamera, angles, { x: 0, y: 0, z: 30 }, frameSystem.center, frameTurn).light;
  const before = planetFrame(frameCamera, angles, { x: 0, y: 0, z: -30 }, frameSystem.center, frameTurn).light;
  assert.ok(behind[2] > 0.9, `behind: ${behind}`);
  assert.ok(before[2] < -0.9, `in front: ${before}`);
});

test("the axis stays put while the planet goes round, and turns with the camera", () => {
  const angles = anglesOf(frameCamera);
  const first = planetFrame(frameCamera, angles, orbitPoint(frameSystem, 30, 0), frameSystem.center, frameTurn).axis;
  for (const angle of [1, 2, 3, 4, 5]) {
    const axis = planetFrame(frameCamera, angles, orbitPoint(frameSystem, 30, angle), frameSystem.center, frameTurn).axis;
    assert.ok(angleBetween(first, axis) < (10 * Math.PI) / 180);
  }
  const turned = planetFrame({ ...frameCamera, yaw: 1 }, anglesOf({ ...frameCamera, yaw: 1 }), orbitPoint(frameSystem, 30, 0), frameSystem.center, frameTurn).axis;
  assert.ok(angleBetween(first, turned) > 0.3 || Math.abs(first[1]) > 0.95);
});

test("the axis and the start of longitude stay square to each other", () => {
  for (const seed of [0.1, 0.5, 0.9]) {
    const { axis, east } = planetAxis({ system: { inc: 0.7, node: 2 }, look3d: { seed, tilt: -0.4 } });
    assert.ok(Math.abs(axis.x * east.x + axis.y * east.y + axis.z * east.z) < 1e-9);
  }
});
