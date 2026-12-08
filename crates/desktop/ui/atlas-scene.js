// The memory atlas without the screen: where every project, system and planet is, how the
// camera sees a point, and the sky behind. Pure functions, so `node --test` can check them
// (atlas.test.js); atlas.js draws what they give.

import { lookOf, sizeScale } from "./planet-look.js";

export const TAU = Math.PI * 2;
// Planets are drawn this much bigger than their orbits need, so they can be seen and clicked.
export const PLANET_SCALE = 1.6;
// Room left between two projects, and between a project and the core.
export const PROJECT_GAP = 50;
// A galaxy of n systems reaches FORM_SPACING × √n - FORM_SHIFT, FORM_LEAST at least.
const FORM_SPACING = 173;
const FORM_SHIFT = 208;
const FORM_LEAST = 200;
export const START = { yaw: 0.6, pitch: 0.55 };
export const TYPES = ["gas", "rock", "ice", "lava", "ocean"];
export const FORMS = ["spiral3", "barred", "ring", "spiral2", "elliptical", "irregular", "spiral4"];
const CORE_KINDS = ["global", "setup", "perso", "skills"];

// ----- Small pure helpers -----

// The same sky and the same places at every opening.
export function seeded(seed) {
  let state = seed | 0;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let value = Math.imul(state ^ (state >>> 15), 1 | state);
    value ^= value + Math.imul(value ^ (value >>> 7), 61 | value);
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
  };
}

// FNV-1a: a file keeps its look from one opening to the next.
export function hashOf(text) {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) hash = Math.imul(hash ^ text.charCodeAt(index), 0x01000193);
  return hash >>> 0;
}

function gauss(random) {
  return Math.sqrt(-2 * Math.log(random() + 1e-9)) * Math.cos(TAU * random());
}

export function ease(t) {
  return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2;
}

// `2026-11-06` → `06/11`.
export function day(date) {
  return date ? `${date.slice(8, 10)}/${date.slice(5, 7)}` : "none";
}

export function newest(notes) {
  return [...notes].sort((one, other) => (other.date ?? "").localeCompare(one.date ?? ""))[0];
}

export function hslToRgb(hue, saturation, lightness) {
  const h = (((hue % 360) + 360) % 360) / 360;
  const s = saturation / 100;
  const l = lightness / 100;
  const channel = (n) => {
    const k = (n + h * 12) % 12;
    const a = s * Math.min(l, 1 - l);
    return l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
  };
  return [channel(0), channel(8), channel(4)];
}

// The color tables of an feComponentTransfer: noise in grey becomes the ramp of `stops`.
export function tables(stops) {
  const colors = stops.map(([hue, saturation, lightness]) => hslToRgb(hue, saturation, lightness));
  return [0, 1, 2].map((channel) => colors.map((color) => color[channel].toFixed(3)).join(" "));
}

// The surfaces of the five kinds of planet (the models drawn on Claude Design, decision 291).
export const MODELS = {
  gas: { noise: ["fractalNoise", "0.0025 0.05", 4, 7], stops: (h) => [[h + 20, 40, 22], [h, 70, 46], [h + 15, 85, 72], [h - 12, 65, 38], [h + 30, 55, 86], [h + 5, 70, 58]] },
  rock: { noise: ["turbulence", "0.018", 5, 3], stops: (h) => [[h, 12, 10], [h + 10, 18, 26], [h, 22, 40], [h + 25, 20, 55], [h, 12, 72]] },
  ice: { noise: ["fractalNoise", "0.01 0.025", 4, 11], stops: (h) => [[h, 45, 40], [h + 10, 45, 62], [h, 35, 80], [0, 0, 96], [h - 10, 55, 72], [h, 40, 55]] },
  lava: { noise: ["turbulence", "0.022", 4, 5], stops: (h) => [[h, 20, 3], [h, 22, 7], [h, 25, 11], [h, 25, 13], [18, 100, 48], [42, 100, 68]] },
  ocean: { noise: ["fractalNoise", "0.011", 5, 21], stops: (h) => [[h, 85, 12], [h, 80, 22], [h, 75, 32], [h - 8, 70, 40], [115, 40, 30], [85, 35, 42], [40, 30, 60]] },
};

// How far a galaxy of n systems reaches: about as far as the forms drew a galaxy of 7 and of 36
// systems before, and beyond that its area grows with its systems, so that a big project is a big
// galaxy about as crowded as the others (decision 704).
export function formReach(n) {
  return Math.max(FORM_LEAST, FORM_SPACING * Math.sqrt(n) - FORM_SHIFT);
}

// Where the k-th of n systems of a galaxy sits, so that its real systems draw its form.
export function placeInForm(form, k, n, random) {
  if (k === 0) return { radius: 0, angle: 0, height: 0 };
  const reach = formReach(n);
  const i = k - 1;
  const m = Math.max(1, n - 1);
  const t = (i + 1) / m;
  const flat = (amount) => (random() - 0.5) * reach * amount;
  if (form === "ring") {
    // Wide enough for its systems: one turn per eight of them, from the inside out.
    const turns = Math.max(1, Math.round(m / 8));
    return { radius: reach * (0.62 + 0.38 * t) + flat(0.08), angle: t * turns * TAU, height: flat(0.08) };
  }
  if (form === "elliptical") {
    const radius = reach * (0.2 + 0.8 * Math.sqrt(t));
    return { radius, angle: i * 2.39996, height: flat(0.5) * (1 - radius / (reach * 1.15)) };
  }
  if (form === "irregular") {
    const [angle, radius] = [[0.4, 0.6], [2.6, 0.85], [4.4, 0.45]][i % 3];
    return { radius: reach * radius + flat(0.4), angle: angle + (random() - 0.5) * 0.9, height: flat(0.25) };
  }
  if (form === "barred") {
    // A fifth of its systems along the bar, the others on two arms that leave its ends.
    const bar = Math.max(2, Math.round(m / 5));
    if (i < bar) return { radius: reach * (0.15 + (0.4 * Math.floor(i / 2) * 2) / bar), angle: i % 2 ? Math.PI : 0, height: flat(0.06) };
    const j = i - bar;
    const along = (Math.floor(j / 2) + 1) / Math.ceil((m - bar) / 2);
    return { radius: reach * (0.6 + 0.4 * along), angle: (j % 2) * Math.PI + along * 2.6, height: flat(0.07) };
  }
  const arms = form === "spiral2" ? 2 : form === "spiral4" ? 4 : 3;
  const along = (Math.floor(i / arms) + 1) / Math.ceil(m / arms);
  // A long arm winds more, up to a turn and a bit.
  const twist = Math.min(7, Math.ceil(m / arms) * (arms === 2 ? 0.62 : 0.55));
  return { radius: reach * (0.15 + 0.85 * along), angle: ((i % arms) * TAU) / arms + along * twist, height: flat(0.07) };
}

// A galaxy lies in its own plane: tipped by `inc`, turned by `node`.
export function tilt(project, v) {
  if (!project.inc) return v;
  const ci = Math.cos(project.inc);
  const si = Math.sin(project.inc);
  const cn = Math.cos(project.node);
  const sn = Math.sin(project.node);
  const y = v.y * ci - v.z * si;
  const z = v.y * si + v.z * ci;
  return { x: v.x * cn - z * sn, y, z: v.x * sn + z * cn };
}

// A point of a system's orbit plane, at `radius` and `angle` from its sun.
export function orbitPoint(system, radius, angle) {
  const lx = Math.cos(angle) * radius;
  const lz = Math.sin(angle) * radius;
  const y = -lz * Math.sin(system.inc);
  const z = lz * Math.cos(system.inc);
  const cn = Math.cos(system.node);
  const sn = Math.sin(system.node);
  return { x: system.center.x + lx * cn - z * sn, y: system.center.y + y, z: system.center.z + lx * sn + z * cn };
}

export function planetPosition(planet, clock) {
  return orbitPoint(planet.system, planet.orbit, planet.theta0 + planet.omega * clock);
}

// The normal of a system's orbit plane: the turn of orbitPoint applied to the up direction.
export function orbitNormal(system) {
  const si = Math.sin(system.inc);
  const sn = Math.sin(system.node);
  const cn = Math.cos(system.node);
  return { x: -si * sn, y: Math.cos(system.inc), z: si * cn };
}

function cross(a, b) {
  return { x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x };
}

function dot(a, b) {
  return a.x * b.x + a.y * b.y + a.z * b.z;
}

function unit(v) {
  const l = Math.hypot(v.x, v.y, v.z) || 1;
  return { x: v.x / l, y: v.y / l, z: v.z / l };
}

// The axis a planet turns on, fixed in the world, and a direction across it that marks where its
// longitude starts: the normal of its orbit, leant by an angle and toward a side drawn from its path.
export function planetAxis(planet) {
  const n = orbitNormal(planet.system);
  const { seed, tilt } = planet.look3d;
  const u = unit(cross(n, Math.abs(n.z) < 0.9 ? { x: 0, y: 0, z: 1 } : { x: 1, y: 0, z: 0 }));
  const v = cross(n, u);
  const side = ((seed * 7.31) % 1) * TAU;
  const lean = 0.25 + Math.abs(tilt);
  const d = { x: u.x * Math.cos(side) + v.x * Math.sin(side), y: u.y * Math.cos(side) + v.y * Math.sin(side), z: u.z * Math.cos(side) + v.z * Math.sin(side) };
  const axis = unit({ x: n.x * Math.cos(lean) + d.x * Math.sin(lean), y: n.y * Math.cos(lean) + d.y * Math.sin(lean), z: n.z * Math.cos(lean) + d.z * Math.sin(lean) });
  const east = unit(cross(axis, Math.abs(axis.z) < 0.9 ? { x: 0, y: 0, z: 1 } : { x: 1, y: 0, z: 0 }));
  return { axis, east };
}

// A direction of the world turned as the camera sees it: x right, y up, z toward the viewer.
function toView(angles, d) {
  const { cy, sy, cp, sp } = angles;
  const z1 = d.x * sy + d.z * cy;
  return { x: d.x * cy - d.z * sy, y: d.y * cp + z1 * sp, z: d.y * sp - z1 * cp };
}

// What a planet's image needs to be lit and turned as it stands, in the frame of the square it is
// drawn in: x right, y up, z toward the viewer along the ray from the eye to the planet, so that a
// planet off the middle of the screen is seen a little from its side. `light` points to the sun.
export function planetFrame(camera, angles, at, sun, turn) {
  const p = toView(angles, { x: at.x - camera.target.x, y: at.y - camera.target.y, z: at.z - camera.target.z });
  const back = unit({ x: -p.x, y: -p.y, z: camera.dist - p.z });
  const right = unit(cross({ x: 0, y: 1, z: 0 }, back));
  const up = cross(back, right);
  const frame = (d) => {
    const v = toView(angles, d);
    return [dot(v, right), dot(v, up), dot(v, back)];
  };
  const toSun = unit({ x: sun.x - at.x, y: sun.y - at.y, z: sun.z - at.z });
  return { light: frame(toSun), axis: frame(turn.axis), east: frame(turn.east) };
}

// ----- The scene: projects, systems, planets, out of what atlas.rs read -----

function planetOf(note, kind, system, project, random) {
  const look = hashOf(note.path);
  const pick = seeded(look);
  const type = TYPES[look % TYPES.length];
  // The 3D look (planet-gl.js); `type`, `hue` and `ring` below are for the 2D planets.
  const look3d = lookOf(note.path);
  const size = Math.max(0.7, Math.min(6, (0.8 + 1.4 * Math.log10(Math.max(note.bytes, 120) / 120)) * sizeScale(look3d.type)));
  return {
    note,
    look3d,
    kind,
    lost: note.lost,
    system,
    project,
    type: note.lost ? "rock" : type,
    hue: (system.hue + (pick() - 0.5) * 50 + 360) % 360,
    variant: Math.floor(pick() * 3),
    ring: !note.lost && pick() < (type === "gas" ? 0.45 : 0.1),
    ringTilt: (pick() - 0.5) * 0.8,
    size,
    orbit: 0,
    theta0: random() * TAU,
    omega: 0,
    spin: (0.4 + pick() * 0.8) * (pick() < 0.5 ? -1 : 1),
    phase: pick() * 10,
  };
}

function hueOf(projectHue, kind) {
  if (kind === "knowledge") return projectHue + 55;
  if (kind === "lessons") return projectHue - 55;
  if (kind === "others") return projectHue + 180;
  if (CORE_KINDS.includes(kind)) return projectHue + CORE_KINDS.indexOf(kind) * 70;
  return projectHue;
}

// A sun and the notes around it, each on its own orbit, the first ones closest; orbits go either way.
function systemOf(project, label, hue, sunRadius, entries, random, extra = {}) {
  const star = extra.main ? "main" : ["main", "main", "giant", "dwarf", "main"][Math.floor(random() * 5)];
  const system = {
    project,
    label,
    hue: (hue + 360) % 360,
    center: { x: 0, y: 0, z: 0 },
    sunRadius: sunRadius * (star === "giant" ? 1.7 : star === "dwarf" ? 0.55 : 1),
    star,
    inc: (random() - 0.5) * 1.2,
    node: random() * TAU,
    planets: [],
    radius: 0,
    ...extra,
  };
  let orbit = system.sunRadius * 3 + 6;
  for (const { note, kind } of entries) {
    const planet = planetOf(note, kind, system, project, random);
    orbit += 2.2 + planet.size * PLANET_SCALE * 0.95 + (planet.ring ? planet.size * 1.4 : 0) + random() * 0.8;
    planet.orbit = orbit;
    planet.omega = (TAU / (7 * (orbit / 30) ** 1.5)) * (random() < 0.5 ? -1 : 1);
    system.planets.push(planet);
  }
  system.radius = orbit + 8;
  return system;
}

export function buildScene(atlas) {
  const projects = [];
  const center = { name: "memory", isCore: true, hue: 42, center: { x: 0, y: 0, z: 0 }, systems: [], galaxy: false, sun: null, total: 0 };
  const coreEntries = atlas.center.parts.flatMap((part) => part.notes.map((note) => ({ note, kind: part.kind })));
  const core = systemOf(center, "memory", 42, 14, coreEntries, seeded(42), { main: true });
  core.status = [];
  center.systems.push(core);
  center.radius = core.radius;
  center.total = coreEntries.length;
  projects.push(center);
  let galaxies = 0;
  atlas.systems.forEach((source, index) => {
    const random = seeded(hashOf(source.name));
    // The golden angle: two projects side by side never get close colors.
    const hue = (index * 137.508 + 20) % 360;
    const status = source.sun?.notes ?? [];
    const project = {
      name: source.name,
      hue,
      sun: source.sun,
      galaxy: source.galaxy,
      systems: [],
      radius: 0,
      total: status.length + source.parts.reduce((sum, part) => sum + part.notes.length, 0),
      turn: random() < 0.5 ? -1 : 1,
      inc: 0,
      node: 0,
      center: { x: 0, y: 0, z: 0 },
    };
    const entries = (part) => part.notes.map((note) => ({ note, kind: part.kind }));
    if (!source.galaxy) {
      const system = systemOf(project, source.name, hue, 9, source.parts.flatMap(entries), random, { main: true, status, stale: source.sun?.stale ?? false });
      project.systems.push(system);
      project.radius = system.radius;
    } else {
      project.inc = (0.35 + random() * 0.85) * (random() < 0.5 ? -1 : 1);
      project.node = random() * TAU;
      project.form = FORMS[galaxies % FORMS.length];
      galaxies += 1;
      const parts = [{ label: "status", kind: "status", notes: [] }, ...source.parts];
      parts.forEach((part, k) => {
        const place = placeInForm(project.form, k, parts.length, random);
        const extra = k === 0 ? { main: true, status, stale: source.sun?.stale ?? false } : { kind: part.kind };
        const system = systemOf(project, part.label, hueOf(hue, part.kind), k === 0 ? 11 : 7, entries(part), random, extra);
        const reach = formReach(parts.length);
        system.home = { ...place, thick: (random() - 0.5) * reach * 0.35 * Math.max(0.35, 1 - place.radius / (reach * 1.2)) };
        project.systems.push(system);
        project.radius = Math.max(project.radius, place.radius + system.radius);
      });
    }
    projects.push(project);
  });
  spread(projects);
  projects.filter((project) => !project.isCore).forEach((project, index) => {
    project.nebula = NEBULAE[index % NEBULAE.length];
  });
  center.nebula = CORE_NEBULA;
  for (const project of projects) project.puffs = gasPuffs(project, seeded(Math.round(project.hue * 7) + 3));
  return { projects, systems: projects.flatMap((project) => project.systems), core: center };
}

// What the overview shows (decision 704): the middle of the projects, each weighing its area, and
// how far from it the farthest one ends. The projects turn together about the core, so the reach
// stays the same while the middle turns with them.
export function overviewOf(projects) {
  const weight = projects.reduce((sum, project) => sum + project.radius ** 2, 0) || 1;
  const middle = { x: 0, y: 0, z: 0 };
  for (const project of projects) {
    const share = project.radius ** 2 / weight;
    middle.x += project.center.x * share;
    middle.y += project.center.y * share;
    middle.z += project.center.z * share;
  }
  const reach = Math.max(...projects.map((project) => Math.hypot(project.center.x - middle.x, project.center.y - middle.y, project.center.z - middle.z) + project.radius));
  return { middle, reach };
}

// Each project as close to the core as its size allows, then pushed apart in 3D until none touch.
// The biggest has a side of its own, the others gather on the other side (decision 704).
function spread(projects) {
  const core = projects.find((project) => project.isCore);
  const around = projects.filter((project) => !project.isCore);
  const biggest = around.reduce((best, project) => (best && best.radius >= project.radius ? best : project), null);
  const others = around.filter((project) => project !== biggest);
  if (biggest) {
    biggest.dist = core.radius + PROJECT_GAP + biggest.radius;
    biggest.dir = { x: -0.97, y: 0.08, z: 0.23 };
  }
  others.forEach((project, index) => {
    project.dist = core.radius + PROJECT_GAP + project.radius;
    const y = (1 - (2 * (index + 0.5)) / others.length) * 0.55;
    // Within 125 degrees of the side facing away from the biggest.
    const angle = ((((index * 2.39996) % TAU) / TAU) - 0.5) * 4.4;
    const k = Math.sqrt(1 - y * y);
    project.dir = { x: Math.cos(angle) * k, y, z: Math.sin(angle) * k };
  });
  const at = (project) => ({ x: project.dir.x * project.dist, y: project.dir.y * project.dist, z: project.dir.z * project.dist });
  for (let round = 0; round < 600; round += 1) {
    let moved = false;
    for (let i = 0; i < around.length; i += 1) {
      for (let j = i + 1; j < around.length; j += 1) {
        const a = around[i];
        const b = around[j];
        const pa = at(a);
        const pb = at(b);
        const dx = pa.x - pb.x;
        const dy = pa.y - pb.y;
        const dz = pa.z - pb.z;
        const distance = Math.hypot(dx, dy, dz) || 1;
        const need = a.radius + b.radius + PROJECT_GAP;
        if (distance >= need) continue;
        moved = true;
        const push = ((need - distance) * 0.5) / distance;
        for (const [project, position, sign] of [[a, pa, 1], [b, pb, -1]]) {
          const q = { x: position.x + dx * push * sign, y: position.y + dy * push * sign * 0.6, z: position.z + dz * push * sign };
          const n = Math.hypot(q.x, q.y, q.z);
          // Too crowded at this distance: step outward a little.
          if (round > 200) project.dist += 2;
          const dir = { x: q.x / n, y: Math.max(-0.7, Math.min(0.7, q.y / n)), z: q.z / n };
          const m = Math.hypot(dir.x, dir.y, dir.z);
          project.dir = { x: dir.x / m, y: dir.y / m, z: dir.z / m };
        }
      }
    }
    if (!moved) break;
  }
  for (const project of around) project.center = at(project);
}

// ----- The sky behind: stars and a band of the Milky Way; it moves with the view only -----

export function buildSky(random) {
  const randomDirection = () => {
    const u = random() * 2 - 1;
    const angle = random() * TAU;
    const s = Math.sqrt(1 - u * u);
    return { x: Math.cos(angle) * s, y: u, z: Math.sin(angle) * s };
  };
  // The band crosses the first view on a diagonal: its plane holds the view direction and a slanted line.
  const cy = Math.cos(START.yaw);
  const sy = Math.sin(START.yaw);
  const cp = Math.cos(START.pitch);
  const sp = Math.sin(START.pitch);
  const forward = { x: cp * sy, y: -sp, z: cp * cy };
  const slant = { x: cy + 0.55 * sp * sy, y: 0.55 * cp, z: -sy + 0.55 * sp * cy };
  const n = { x: forward.y * slant.z - forward.z * slant.y, y: forward.z * slant.x - forward.x * slant.z, z: forward.x * slant.y - forward.y * slant.x };
  const length = Math.hypot(n.x, n.y, n.z);
  const band = { x: n.x / length, y: n.y / length, z: n.z / length };
  const nearBand = (spread) => {
    const d = randomDirection();
    const k = d.x * band.x + d.y * band.y + d.z * band.z - gauss(random) * spread;
    const v = { x: d.x - band.x * k, y: d.y - band.y * k, z: d.z - band.z * k };
    const m = Math.hypot(v.x, v.y, v.z);
    return { x: v.x / m, y: v.y / m, z: v.z / m };
  };
  const colors = ["#fff4e6", "#e9efff", "#ffe2c4", "#cfe0ff", "#ffd6e8", "#fffbe9"];
  // Stars in a few batches of one color and one brightness: thousands of them stay cheap.
  const batches = [];
  for (const color of colors) for (const [alpha, size] of [[0.22, 0.6], [0.45, 0.8], [0.7, 1.1], [0.95, 1.6]]) batches.push({ color, alpha, size, stars: [] });
  for (let index = 0; index < 9000; index += 1) {
    const star = index % 10 < 7 ? nearBand(index % 10 < 4 ? 0.035 : 0.09) : randomDirection();
    const b = random() ** 3;
    const level = b < 0.15 ? 0 : b < 0.4 ? 1 : b < 0.75 ? 2 : 3;
    batches[Math.floor(random() * colors.length) * 4 + level].stars.push(star);
  }
  return {
    batches,
    glow: Array.from({ length: 130 }, () => ({ dir: nearBand(0.03), size: 0.07 + random() * 0.1, alpha: 0.05 + random() * 0.05, hue: 205 + random() * 30 })),
    dust: Array.from({ length: 110 }, () => ({ dir: nearBand(0.02), size: 0.02 + random() * 0.05, alpha: 0.35 + random() * 0.35 })),
    bright: Array.from({ length: 14 }, () => ({ dir: randomDirection(), hue: [210, 40, 0, 190, 280][Math.floor(random() * 5)], size: 14 + random() * 30 })),
  };
}

// A fall-off with no edge: each stop of a gaussian, so that no ring and no plate shows.
function gaussianStops(width, opacity = 1) {
  return Array.from({ length: 13 }, (_, k) => {
    const at = k / 12;
    const alpha = k === 12 ? 0 : opacity * Math.exp(-((at / width) ** 2));
    return `<stop offset="${at.toFixed(3)}" stop-color="#fff" stop-opacity="${alpha.toFixed(3)}"/>`;
  }).join("");
}

// Gas rather than a flat tint: torn noise in the hue, brighter filaments through it, thinning out
// with no edge, a brighter heart (none: 0).
export function gasSvg(hue, seed, saturation = 95, heart = 0.6) {
  const [r, g, b] = hslToRgb(hue, saturation, 55);
  const [r1, g1, b1] = hslToRgb(hue + 20, saturation * 0.95, 78);
  const [r2, g2, b2] = hslToRgb(hue + 25, 80, 85).map((channel) => Math.round(channel * 255));
  return `<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"><defs>
<filter id="n" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.009" numOctaves="5" seed="${seed}"/><feColorMatrix type="matrix" values="0 0 0 0 ${r}  0 0 0 0 ${g}  0 0 0 0 ${b}  2.6 0 0 0 -1.05"/></filter>
<filter id="f" x="0" y="0" width="100%" height="100%"><feTurbulence type="turbulence" baseFrequency="0.014" numOctaves="4" seed="${seed + 7}"/><feColorMatrix type="matrix" values="0 0 0 0 ${r1}  0 0 0 0 ${g1}  0 0 0 0 ${b1}  0 3.2 0 0 -1.25"/></filter>
<radialGradient id="fall">${gaussianStops(0.42)}</radialGradient>
<radialGradient id="heart">${gaussianStops(0.14, heart).replaceAll("#fff", `rgb(${r2},${g2},${b2})`)}</radialGradient>
<mask id="k"><rect width="512" height="512" fill="url(#fall)"/></mask></defs>
<g mask="url(#k)"><rect width="512" height="512" filter="url(#n)"/><rect width="512" height="512" filter="url(#f)"/><rect width="512" height="512" fill="url(#heart)"/></g></svg>`;
}

// A puff of gas, small and soft, in white: a galaxy's gas is many of them, placed in 3D and each
// tinted with a colour of its nebula. Torn noise, brighter filaments through it, no edge.
export function puffSvg(seed) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256"><defs>
<filter id="n" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.016" numOctaves="4" seed="${seed}"/><feColorMatrix type="matrix" values="0 0 0 0 0.8  0 0 0 0 0.8  0 0 0 0 0.8  2.4 0 0 0 -0.85"/></filter>
<filter id="f" x="0" y="0" width="100%" height="100%"><feTurbulence type="turbulence" baseFrequency="0.024" numOctaves="3" seed="${seed + 7}"/><feColorMatrix type="matrix" values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 2.6 0 0 -0.95"/></filter>
<radialGradient id="fall">${gaussianStops(0.5)}</radialGradient>
<mask id="k"><rect width="256" height="256" fill="url(#fall)"/></mask></defs>
<g mask="url(#k)"><rect width="256" height="256" filter="url(#n)"/><rect width="256" height="256" filter="url(#f)"/></g></svg>`;
}

// The colours of a nebula, as [hue, saturation, lightness]: its heart, its main gas, its edge and
// a rare accent, after photographs of real nebulae. Each project gets one, in turn.
export const NEBULAE = [
  [[28, 95, 72], [345, 80, 62], [262, 70, 62], [175, 70, 55]], // rose and violet, an orange heart
  [[42, 90, 70], [178, 70, 50], [20, 75, 52], [200, 80, 62]], // teal and rust, a golden heart
  [[195, 90, 72], [225, 85, 62], [305, 70, 60], [170, 80, 60]], // blue and magenta, a cyan heart
  [[18, 95, 70], [330, 75, 62], [235, 75, 64], [40, 90, 65]], // magenta and blue, a salmon heart
  [[45, 95, 68], [355, 72, 55], [185, 70, 52], [25, 90, 62]], // crimson and cyan, an amber heart
  [[8, 90, 66], [182, 75, 52], [228, 75, 58], [300, 70, 62]], // cyan and deep blue, a red heart
  [[30, 95, 66], [265, 70, 64], [160, 65, 50], [345, 80, 62]], // violet and green, an orange heart
  [[40, 95, 76], [340, 85, 64], [5, 75, 52], [205, 75, 62]], // pink and red, a white-gold heart
];
// The memory, at the middle: warm gold.
export const CORE_NEBULA = [[45, 95, 74], [32, 85, 60], [15, 70, 50], [200, 60, 62]];
// The parts of a nebula a puff takes its colour from.
const HEART = 0;
const MAIN = 1;
const EDGE = 2;
const ACCENT = 3;

// A puff of dark dust, cutting the gas behind it.
export function dustPuffSvg(seed) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256"><defs>
<filter id="d" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.02 0.035" numOctaves="4" seed="${seed}"/><feColorMatrix type="matrix" values="0 0 0 0 0.01  0 0 0 0 0.008  0 0 0 0 0.02  2.6 0 0 0 -1.1"/></filter>
<radialGradient id="fall">${gaussianStops(0.45)}</radialGradient>
<mask id="k"><rect width="256" height="256" fill="url(#fall)"/></mask></defs>
<g mask="url(#k)"><rect width="256" height="256" filter="url(#d)"/></g></svg>`;
}

// How many puffs make a galaxy's gas at least, and a small project's; a galaxy of many systems gets
// this many for each, so that its gas covers all of it (decision 704).
const GALAXY_PUFFS = 64;
const SMALL_PUFFS = 16;
const PUFFS_PER_SYSTEM = 2;

// A project's gas as puffs in its own plane (decision 586): most of a galaxy's around its systems,
// the rest about its middle; a small project's around its sun. One in seven is dark dust. Each
// keeps its place, its size, its turn and its part of the project's nebula (`NEBULAE`);
// `puffPoint` puts it in the sky.
export function gasPuffs(project, random) {
  const homes = project.systems.filter((system) => system.home);
  const reach = Math.max(project.radius, 40);
  const count = homes.length > 0 ? Math.max(GALAXY_PUFFS, homes.length * PUFFS_PER_SYSTEM) : SMALL_PUFFS;
  return Array.from({ length: count }, (_, index) => {
    let place;
    if (homes.length > 0 && random() < 0.75) {
      const system = homes[Math.floor(random() * homes.length)];
      place = {
        angle: system.home.angle + (random() - 0.5) * 0.6,
        radius: Math.max(0, system.home.radius + (random() - 0.5) * 3 * system.radius),
        height: system.home.height * 3 + system.home.thick + (random() - 0.5) * system.radius,
        size: system.radius * (1 + random() * 1.2),
      };
    } else {
      place = {
        angle: random() * TAU,
        radius: Math.sqrt(random()) * reach * (homes.length > 0 ? 0.45 : 0.9),
        height: (random() - 0.5) * reach * 0.25,
        size: reach * (homes.length > 0 ? 0.16 : 0.38) * (0.7 + random() * 0.6),
      };
    }
    // Its colour: the heart near the middle, the edge far out, the main gas between, now and then
    // an accent.
    const out = place.radius / reach;
    const tone = random() < 0.12 ? ACCENT : out < 0.25 ? HEART : out > 0.65 ? EDGE : MAIN;
    return { ...place, variant: index % 4, rot: random() * TAU, dark: index % 7 === 6, tone };
  });
}

// Where a puff is at `clock`: it turns with its galaxy's systems.
export function puffPoint(project, puff, clock) {
  const angle = puff.angle + (project.isCore ? 1 : project.turn) * clock * 0.05;
  const local = tilt(project, { x: Math.cos(angle) * puff.radius, y: puff.height, z: Math.sin(angle) * puff.radius });
  return { x: project.center.x + local.x, y: project.center.y + local.y, z: project.center.z + local.z };
}

export function textureSvg(type, hue) {
  const model = MODELS[type];
  const [kind, frequency, octaves, seed] = model.noise;
  const [r, g, b] = tables(model.stops(hue));
  const clouds = type === "ocean"
    ? `<filter id="c" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.008 0.03" numOctaves="4" seed="4" stitchTiles="stitch"/><feColorMatrix type="matrix" values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 2.6 -1.35"/></filter>`
    : "";
  const cloudLayer = type === "ocean" ? `<rect width="400" height="300" filter="url(#c)" opacity="0.8"/>` : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300"><defs><filter id="f" x="0" y="0" width="100%" height="100%"><feTurbulence type="${kind}" baseFrequency="${frequency}" numOctaves="${octaves}" seed="${seed}" stitchTiles="stitch"/><feColorMatrix type="saturate" values="0"/><feComponentTransfer><feFuncR type="table" tableValues="${r}"/><feFuncG type="table" tableValues="${g}"/><feFuncB type="table" tableValues="${b}"/><feFuncA type="table" tableValues="1 1"/></feComponentTransfer></filter>${clouds}</defs><rect width="400" height="300" filter="url(#f)"/>${cloudLayer}</svg>`;
}

export function lavaGlowSvg() {
  const [kind, frequency, octaves, seed] = MODELS.lava.noise;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300"><defs><filter id="g" x="0" y="0" width="100%" height="100%"><feTurbulence type="${kind}" baseFrequency="${frequency}" numOctaves="${octaves}" seed="${seed}" stitchTiles="stitch"/><feColorMatrix type="matrix" values="0 0 0 0 1  0 0 0 0 0.45  0 0 0 0 0.1  0 0 0 -9 2.4"/><feGaussianBlur stdDeviation="1.2"/></filter></defs><rect width="400" height="300" filter="url(#g)"/></svg>`;
}



// ----- The camera: a target, a distance, a yaw and a pitch; the screen: its width, height and lens -----

export function anglesOf(camera) {
  return { cy: Math.cos(camera.yaw), sy: Math.sin(camera.yaw), cp: Math.cos(camera.pitch), sp: Math.sin(camera.pitch) };
}

// Where `point` falls on the screen, with its depth; null behind the camera.
// The x where the camera looks: the middle of the screen, or of the part a panel leaves free.
function middleOf(screen) {
  return screen.middle ?? screen.width / 2;
}

export function projectPoint(camera, angles, screen, point) {
  const { target, dist } = camera;
  const { cy, sy, cp, sp } = angles;
  const rx = point.x - target.x;
  const ry = point.y - target.y;
  const rz = point.z - target.z;
  const x1 = rx * cy - rz * sy;
  const z1 = rx * sy + rz * cy;
  const y2 = ry * cp + z1 * sp;
  const z2 = -ry * sp + z1 * cp + dist;
  if (z2 < 0.5) return null;
  return { x: middleOf(screen) + (screen.lens * x1) / z2, y: screen.height / 2 - (screen.lens * y2) / z2, z: z2 };
}

// Where a direction of the sky falls on the screen: it turns with the camera, never comes closer.
export function projectDirection(angles, screen, d) {
  const { cy, sy, cp, sp } = angles;
  const x1 = d.x * cy - d.z * sy;
  const z1 = d.x * sy + d.z * cy;
  const y2 = d.y * cp + z1 * sp;
  const z2 = -d.y * sp + z1 * cp;
  if (z2 < 0.05) return null;
  return { x: middleOf(screen) + (screen.lens * x1) / z2, y: screen.height / 2 - (screen.lens * y2) / z2, z: z2 };
}

// The point of the target's level plane under a screen point: zooming keeps it in place.
export function groundUnder(camera, screen, sx, sy) {
  const { yaw, pitch, dist, target } = camera;
  const dx = (sx - middleOf(screen)) / screen.lens;
  const dy = -(sy - screen.height / 2) / screen.lens;
  const cy = Math.cos(yaw);
  const syaw = Math.sin(yaw);
  const cp = Math.cos(pitch);
  const sp = Math.sin(pitch);
  const down = sp - dy * cp;
  const t = down > 0.02 ? Math.min((dist * sp) / down, dist * 4) : dist;
  const x1 = t * dx;
  const y2 = t * dy;
  const zr = -dist + t;
  const ry = y2 * cp - zr * sp;
  const z1 = y2 * sp + zr * cp;
  return { x: target.x + x1 * cy + z1 * syaw, y: target.y + ry, z: target.z - x1 * syaw + z1 * cy };
}

// Galaxies turn as one piece, each its own way; every project turns slowly around the core.
export function moveCenters(scene, clock) {
  const angle = clock * 0.012;
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  for (const project of scene.projects) {
    if (project.isCore) continue;
    project.center = { x: (project.dir.x * c - project.dir.z * s) * project.dist, y: project.dir.y * project.dist, z: (project.dir.x * s + project.dir.z * c) * project.dist };
    for (const system of project.systems) {
      if (!system.home) {
        system.center = project.center;
        continue;
      }
      const a = system.home.angle + project.turn * clock * 0.05;
      const local = tilt(project, { x: Math.cos(a) * system.home.radius, y: system.home.height * 3 + system.home.thick, z: Math.sin(a) * system.home.radius });
      system.center = { x: project.center.x + local.x, y: project.center.y + local.y, z: project.center.z + local.z };
    }
  }
}

// ----- Health (decision 537): what `memory_health` found broken or doubtful -----

const PROBLEM_LABELS = {
  "dead-link": (finding) => `dead link ${finding.reason}`,
  "indexed-missing": (finding) => `INDEX.md names a missing file: ${finding.reason}`,
  "not-indexed": (finding) => finding.reason,
  "supersedes-missing": (finding) => `${finding.reason}: no such file`,
  "job-folder-gone": (finding) => `points into a deleted session folder: ${finding.reason}`,
  "cited-path-gone": (finding) => `cites a path no longer there: ${finding.reason}`,
  "old-status": (finding) => finding.reason,
  "big-note": (finding) => `${finding.reason}: long for an agent to read`,
  "lesson-again": (finding) => `a lesson given again: ${finding.reason}`,
};

// The lessons files holding a lesson given again that is still listed: drawn red, with a pulse.
export function againPaths(findings) {
  return new Set(findings.filter((finding) => finding.kind === "lesson-again").map((finding) => finding.path));
}

// What is wrong, in words: the kind and its reason.
export function problemLabel(finding) {
  return PROBLEM_LABELS[finding.kind]?.(finding) ?? finding.reason;
}

// Note path → its worst level: "broken" over "doubt".
export function healthByPath(findings) {
  const levels = new Map();
  for (const finding of findings) if (levels.get(finding.path) !== "broken") levels.set(finding.path, finding.level);
  return levels;
}

// The worst level among the notes at `paths`, or null when none has a problem.
export function worstOf(levels, paths) {
  let worst = null;
  for (const path of paths) {
    const level = levels.get(path);
    if (level === "broken") return "broken";
    if (level) worst = level;
  }
  return worst;
}

// The notes a sun stands for: its project's status notes and, for a project's main system, its
// INDEX.md, which is drawn nowhere else.
export function sunPaths(system) {
  const paths = (system.status ?? []).map((note) => note.path);
  if (system.main && !system.project.isCore) paths.push(`projets/${system.project.name}/INDEX.md`);
  return paths;
}

// The findings for the list: the broken ones, then the doubtful ones, each kept in the order given.
export function problemGroups(findings) {
  return ["broken", "doubt"].map((level) => ({ level, items: findings.filter((finding) => finding.level === level) })).filter((group) => group.items.length > 0);
}

// Once the problem `acted` was dealt with: the one that took its place in the list (the last one
// when it was at the end), or null when the list is empty. Found by its place, not by the focus.
export function nextProblem(before, after, acted) {
  const order = (findings) => problemGroups(findings).flatMap((group) => group.items);
  const at = order(before).findIndex((finding) => finding.key === acted);
  const left = order(after).filter((finding) => finding.key !== acted);
  if (left.length === 0) return null;
  return left[Math.min(Math.max(at, 0), left.length - 1)];
}

// A note's text as the reader shows it, its header cut, and where line `line` of the file (from 1)
// falls in it: -1 when it is in the header, or when no line is asked.
export function readerText(text, line = null) {
  const header = text.match(/^---\r?\n[\s\S]*?\r?\n---\r?\n/);
  const rest = header ? text.slice(header[0].length) : text;
  const lines = rest.split(/\r?\n/);
  let dropped = 0;
  while (dropped < lines.length && lines[dropped].trim() === "") dropped += 1;
  const shown = lines.slice(dropped);
  while (shown.length > 0 && shown[shown.length - 1].trim() === "") shown.pop();
  const headerLines = header ? header[0].split("\n").length - 1 : 0;
  const at = line === null ? -1 : line - 1 - headerLines - dropped;
  return { lines: shown, at: at >= 0 && at < shown.length ? at : -1 };
}

// ----- The buttons of a problem (decision 540) -----

const STATUS_NOTE = /^projets\/[^/]+\/status\/[^/]+\.md$/;
const ABOUT_STATUS = new Set(["old-status", "job-folder-gone", "cited-path-gone"]);

// What can be done about a finding, in the order shown: put a status note away, unlink or relink a
// dead link, and always set it aside. The rest is for the session that fixes them all.
export function actionsFor(finding) {
  const actions = [];
  if (ABOUT_STATUS.has(finding.kind) && STATUS_NOTE.test(finding.path)) actions.push("archive");
  if (finding.kind === "dead-link" && finding.line) actions.push("relink", "unlink");
  actions.push("dismiss");
  return actions;
}

// The target of a dead link's finding: `[[x]]` → `x`.
export function linkTarget(finding) {
  return finding.reason.replace(/^\[\[/, "").replace(/\]\]$/, "");
}

// What one session is asked to fix them all (decision 596), `root` being the memory's folder: the
// problems, then how to fix each kind, what never to change, and what to say at the end.
export function fixAllPrompt(findings, root) {
  const problems = ordered(findings).map((finding) => `- ${finding.path}${finding.line ? `:${finding.line}` : ""} : ${problemLabel(finding)}`);
  return [
    `The memory of kindric, in ${root}, has ${findings.length} problems found by its health check:`,
    ...problems,
    "",
    "Fix them, note by note:",
    "- a status note left alone, or pointing to paths or session folders that are gone: if its work is over, move it to the status/archive/ folder of its project, take the lines naming it out of the project's INDEX.md and make sure INDEX.md has one line for the archive folder; if the work goes on, bring the note up to date;",
    "- a note too long for an agent, under projets/: split it by subject into smaller notes in the same folder, keep every fact, give each new note its line in the zone's INDEX.md; outside projets/ (a skill, a global note), leave it as it is: a skill only loads its own file;",
    "- a dead link, or a missing file named in INDEX.md: point it to the right note, or turn it into plain text;",
    "- a supersedes naming no file: it is in a decision, leave it;",
    "- a note INDEX.md does not name: add its line to INDEX.md;",
    "- a lesson given again: leave it as it is, it records a mistake made twice.",
    "Never change a decision (decisions/), nor a note written by the user (no header, or author: human). The INDEX.md files are the exception: their lines may always be added, fixed or taken out.",
    "When you are done, tell me what you changed, note by note, and what you left and why.",
  ].join("\n");
}

// ----- Sorting the problems, a note at a time (decision 574) -----

// A short name for each kind of problem, for the filters.
export const KIND_SHORT = {
  "dead-link": "dead link",
  "indexed-missing": "missing file",
  "not-indexed": "not in INDEX.md",
  "supersedes-missing": "missing supersedes",
  "job-folder-gone": "session folder gone",
  "cited-path-gone": "path gone",
  "old-status": "old status",
  "big-note": "long note",
  "lesson-again": "lesson again",
};

// Several problems of a kind in a note, said once.
const MANY = {
  "dead-link": (count) => `${count} dead links`,
  "indexed-missing": (count) => `INDEX.md names ${count} missing files`,
  "supersedes-missing": (count) => `${count} supersedes name no file`,
  "job-folder-gone": (count) => `points into ${count} deleted session folders`,
  "cited-path-gone": (count) => `cites ${count} paths no longer there`,
  "lesson-again": (count) => `${count} lessons given again`,
};

function ordered(findings) {
  return problemGroups(findings).flatMap((group) => group.items);
}

// One card per note, its problems on it: the notes with a broken one first, then in the list's order.
export function triageCards(findings) {
  const cards = new Map();
  for (const finding of ordered(findings)) {
    if (!cards.has(finding.path)) cards.set(finding.path, { path: finding.path, level: finding.level, findings: [] });
    cards.get(finding.path).findings.push(finding);
  }
  return [...cards.values()];
}

// The cards holding a problem of `kind`; all of them when `kind` is null.
export function cardsOfKind(cards, kind) {
  return kind === null ? cards : cards.filter((card) => card.findings.some((finding) => finding.kind === kind));
}

// Each kind of problem with how many there are, in the list's order: the filters.
export function kindCounts(findings) {
  const counts = new Map();
  for (const finding of ordered(findings)) counts.set(finding.kind, (counts.get(finding.kind) ?? 0) + 1);
  return [...counts].map(([kind, count]) => ({ kind, count, level: findings.find((finding) => finding.kind === kind).level }));
}

// Once something was done on the card of `acted`: that card again while it still holds a problem,
// else the one that took its place (the last one when it was at the end), or null when none is left.
export function nextCard(before, after, acted, kind = null) {
  const left = cardsOfKind(triageCards(after), kind);
  if (left.length === 0) return null;
  const same = left.find((card) => card.path === acted);
  if (same) return same;
  const at = cardsOfKind(triageCards(before), kind).findIndex((card) => card.path === acted);
  return left[Math.min(Math.max(at, 0), left.length - 1)];
}

// What is wrong with the note, a line per kind: several of a kind said once.
export function cardProblems(card) {
  const byKind = new Map();
  for (const finding of card.findings) {
    if (!byKind.has(finding.kind)) byKind.set(finding.kind, []);
    byKind.get(finding.kind).push(finding);
  }
  return [...byKind].map(([kind, findings]) => ({
    kind,
    level: findings[0].level,
    text: findings.length > 1 && MANY[kind] ? MANY[kind](findings.length) : problemLabel(findings[0]),
  }));
}

const ACTION_ORDER = ["archive", "relink", "unlink", "dismiss"];
const REPAIRS = ["archive", "relink"];

// What can be done about the whole card, in the order shown; relinking and unlinking go to its
// first dead link, `link`.
export function cardActions(card) {
  const found = new Set(card.findings.flatMap((finding) => actionsFor(finding)));
  const link = card.findings.find((finding) => finding.kind === "dead-link" && finding.line) ?? null;
  return { actions: ACTION_ORDER.filter((action) => found.has(action)), link };
}

// The advice: the first action that repairs, else setting the card aside.
export function mainAction(actions) {
  return REPAIRS.find((action) => actions.includes(action)) ?? "dismiss";
}

// A line of the note cut to `width` characters around what is wrong in it (`marks`, kept whole):
// its parts, marked or not, and whether it was cut before or after. None of the marks in the line:
// its start, `whole` telling the line itself is the problem.
export function excerptOf(line, marks, width = 80) {
  const spans = [];
  for (const mark of new Set(marks.filter(Boolean))) {
    const start = line.indexOf(mark);
    if (start >= 0) spans.push({ start, end: start + mark.length });
  }
  spans.sort((a, b) => a.start - b.start);
  const merged = [];
  for (const span of spans) {
    const last = merged[merged.length - 1];
    if (last && span.start <= last.end) last.end = Math.max(last.end, span.end);
    else merged.push({ ...span });
  }
  if (merged.length === 0) {
    return { parts: [{ text: line.slice(0, width), marked: false }], cutStart: false, cutEnd: line.length > width, whole: true };
  }
  const low = merged[0].start;
  let high = merged[merged.length - 1].end;
  if (high - low > width) high = merged[0].end;
  let start = Math.max(0, low - Math.floor(Math.max(0, width - (high - low)) / 2));
  const end = Math.min(line.length, Math.max(high, start + width));
  start = Math.min(start, Math.max(0, end - width), low);
  const parts = [];
  let at = start;
  for (const span of merged) {
    const from = Math.max(span.start, start);
    const to = Math.min(span.end, end);
    if (from >= to) continue;
    if (from > at) parts.push({ text: line.slice(at, from), marked: false });
    parts.push({ text: line.slice(from, to), marked: true });
    at = to;
  }
  if (at < end) parts.push({ text: line.slice(at, end), marked: false });
  return { parts, cutStart: start > 0, cutEnd: end < line.length, whole: false };
}

// The lines of a note at `numbers` (from 1) as they are in the file; with none, its first `count`
// lines of text once the header and the blank lines are left out: what a card shows.
export function noteLines(text, numbers, count = 4) {
  const lines = text.split(/\r?\n/);
  if (numbers.length > 0) return numbers.filter((number) => number >= 1 && number <= lines.length).map((number) => ({ number, text: lines[number - 1] }));
  const header = text.match(/^---\r?\n[\s\S]*?\r?\n---\r?\n/);
  const first = header ? header[0].split("\n").length - 1 : 0;
  return lines.map((line, index) => ({ number: index + 1, text: line })).slice(first).filter((line) => line.text.trim() !== "").slice(0, count);
}
