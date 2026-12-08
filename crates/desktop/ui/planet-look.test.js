// Tests of the planets' looks (decisions 713-715): `node --test crates/desktop/ui/planet-look.test.js`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { lookOf, TYPES, sizeScale, markedLook } from "./planet-look.js";

const paths = Array.from({ length: 5000 }, (_, index) => `projets/kindric/decisions/2026-12-08-${index}.md`);

test("the same path gives the same planet", () => {
  for (const path of paths.slice(0, 50)) assert.deepEqual(lookOf(path), lookOf(path));
});

test("every type turns up among many notes", () => {
  const seen = new Set(paths.map((path) => lookOf(path).type));
  assert.deepEqual([...seen].sort(), [...TYPES].sort());
});

test("a forced type is kept", () => {
  for (const type of TYPES) assert.equal(lookOf("projets/kindric/INDEX.md", type).type, type);
});

test("a planet has no moon: in the atlas a moon is a session that used the note", () => {
  for (const path of paths.slice(0, 200)) {
    const look = lookOf(path);
    assert.equal("moonCount" in look, false);
    assert.equal("moons" in look, false);
  }
});

test("colours stay between 0 and 1", () => {
  for (const path of paths.slice(0, 1000)) {
    const look = lookOf(path);
    const colours = [look.c1, look.c2, look.c3, look.c4, look.atmosphere, look.ring?.color].filter(Boolean);
    for (const colour of colours) {
      assert.equal(colour.length, 3);
      for (const channel of colour) assert.ok(channel >= 0 && channel <= 1, `${look.type}: ${channel}`);
    }
  }
});

test("giants are drawn bigger than rocks of the same weight", () => {
  assert.ok(sizeScale("gas") > sizeScale("rocky"));
  assert.ok(sizeScale("storm") > sizeScale("ice"));
});


test("a lost note is a grey rock and a lesson given again a red planet, without ring", () => {
  const lost = markedLook("knowledge/x.md", "lost");
  assert.equal(lost.type, "cratered");
  assert.equal(lost.ring, null);
  for (const c of [lost.c1, lost.c2, lost.c3]) assert.ok(Math.max(...c) - Math.min(...c) < 0.04, `grey: ${c}`);
  const again = markedLook("lessons/lecons.md", "again");
  assert.equal(again.type, "rocky");
  assert.equal(again.ring, null);
  assert.ok(again.c1[0] > again.c1[1] * 3 && again.c1[0] > again.c1[2] * 3, `red: ${again.c1}`);
});
