// What a planet of the memory atlas looks like in 3D (decisions 708-715), drawn from its note's
// path alone: the same note, the same planet at every opening. Pure functions, so `node --test`
// checks them (planet-look.test.js); planet-gl.js paints what they give. Colours are in linear light.

export function hashText(text) {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

export function randomFrom(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const between = (rand, low, high) => low + (high - low) * rand();
const pick = (rand, items) => items[Math.floor(rand() * items.length)];

function pickWeighted(rand, weights) {
  const total = Object.values(weights).reduce((sum, w) => sum + w, 0);
  let roll = rand() * total;
  for (const [key, w] of Object.entries(weights)) {
    roll -= w;
    if (roll <= 0) return key;
  }
  return Object.keys(weights)[0];
}

// A colour given in hue (degrees), saturation and lightness (0..1), returned in linear light.
export function linearColor(hue, sat, light) {
  const k = (n) => (n + hue / 30) % 12;
  const a = sat * Math.min(light, 1 - light);
  const channel = (n) => light - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1));
  return [channel(0), channel(8), channel(4)].map((c) => Math.pow(Math.max(c, 0), 2.2));
}


export const TYPES = ["rocky", "ocean", "gas", "ice", "lava", "desert", "toxic", "ice giant", "sulfur", "eyeball", "cratered",
  "crystal", "machine", "marble", "living", "storm", "canyon", "shattered"];
export const TYPE_WEIGHTS = {
  rocky: 9, ocean: 11, gas: 11, ice: 7, lava: 6, desert: 7,
  toxic: 5, "ice giant": 6, sulfur: 4, eyeball: 4, cratered: 7,
  crystal: 5, machine: 4, marble: 6, living: 6, storm: 5, canyon: 6, shattered: 5,
};
export const GIANTS = new Set(["gas", "ice giant", "storm"]);

// How much bigger than its weight alone a planet of this type is drawn.
export function sizeScale(type) {
  if (type === "gas") return 1.35;
  if (GIANTS.has(type)) return 1.2;
  return 1;
}

// Everything a planet looks like, drawn from its note's path: the same path, the same planet.
export function lookOf(path, forcedType) {
  const rand = randomFrom(hashText(path));
  const drawn = pickWeighted(rand, TYPE_WEIGHTS);
  const type = forcedType || drawn;
  const alien = rand() < 0.18;
  const look = {
    path, type,
    seed: rand(),
    tilt: between(rand, -0.5, 0.5),
    spin: type === "eyeball" ? 0 : between(rand, 0.08, 0.3) * (rand() < 0.2 ? -1 : 1),
    phase: rand() * 6.283,
    c1: [0, 0, 0], c2: [0, 0, 0], c3: [0, 0, 0], c4: [0, 0, 0],
    sea: 0, clouds: 0, bands: 0, detail: 0,
    atmosphere: [0, 0, 0], haze: 0,
    ring: null,
    aurora: 0, hexagon: 0, twoFaced: 0,
    variant: "",
  };
  const hueShift = alien ? between(rand, 90, 270) : 0;
  const hue = (h) => (h + hueShift + 360) % 360;
  if (type === "rocky") {
    const red = rand() < 0.3;
    const h = red ? between(rand, 8, 20) : between(rand, 15, 45);
    const sat = red ? between(rand, 0.4, 0.6) : between(rand, 0.05, 0.25);
    look.variant = red ? "red" : "";
    look.c1 = linearColor(hue(h), sat, between(rand, 0.3, 0.45));
    look.c2 = linearColor(hue(h + 10), sat * 0.9, between(rand, 0.55, 0.7));
    look.c3 = linearColor(hue(h - 5), sat * 0.6, between(rand, 0.15, 0.25));
    look.haze = rand() < 0.35 ? between(rand, 0.2, 0.5) : 0;
    look.atmosphere = linearColor(hue(red ? 20 : h), 0.4, 0.7);
  } else if (type === "cratered") {
    const h = between(rand, 20, 50);
    const sat = between(rand, 0, 0.12);
    look.c1 = linearColor(hue(h), sat, between(rand, 0.42, 0.55));
    look.c2 = linearColor(hue(h), sat, between(rand, 0.62, 0.75));
    look.c3 = linearColor(hue(h), sat, between(rand, 0.18, 0.28));
  } else if (type === "ocean") {
    look.c1 = linearColor(hue(between(rand, 195, 232)), between(rand, 0.55, 0.85), between(rand, 0.16, 0.3));
    const land = pickWeighted(rand, { green: 50, arid: 25, strange: 15, snowy: 10 });
    look.variant = land;
    if (land === "green") {
      look.c2 = linearColor(between(rand, 85, 135), between(rand, 0.3, 0.55), between(rand, 0.22, 0.33));
      look.c3 = linearColor(between(rand, 25, 40), between(rand, 0.2, 0.35), between(rand, 0.45, 0.6));
    } else if (land === "arid") {
      look.c2 = linearColor(between(rand, 20, 40), between(rand, 0.35, 0.55), between(rand, 0.35, 0.45));
      look.c3 = linearColor(between(rand, 15, 30), between(rand, 0.3, 0.45), between(rand, 0.55, 0.68));
    } else if (land === "strange") {
      const h = pick(rand, [0, 290, 320, 45]);
      look.c2 = linearColor(h, between(rand, 0.45, 0.7), between(rand, 0.25, 0.38));
      look.c3 = linearColor((h + 20) % 360, between(rand, 0.3, 0.5), between(rand, 0.45, 0.6));
    } else {
      look.c2 = linearColor(200, 0.1, between(rand, 0.75, 0.85));
      look.c3 = linearColor(30, 0.15, between(rand, 0.35, 0.45));
    }
    look.sea = between(rand, -0.28, 0.3);
    look.clouds = between(rand, 0.15, 0.95);
    look.bands = rand() < 0.35 ? between(rand, 0.6, 1.2) : 0;
    look.atmosphere = linearColor(hue(between(rand, 195, 220)), 0.7, 0.62);
    look.haze = between(rand, 0.5, 1.0);
  } else if (type === "gas") {
    const h = alien ? rand() * 360 : pick(rand, [30, 35, 40, 45, 200, 215, 180, 270, 350, 15]);
    const sat = between(rand, 0.35, 0.7);
    look.c1 = linearColor(h, sat, between(rand, 0.55, 0.72));
    look.c2 = linearColor((h + between(rand, -30, 30) + 360) % 360, Math.min(sat * 1.3, 0.85), between(rand, 0.25, 0.42));
    look.c3 = linearColor((h + between(rand, 10, 50)) % 360, sat * 0.6, between(rand, 0.75, 0.88));
    look.bands = between(rand, 6, 20);
    look.clouds = between(rand, 0.4, 2.2);
    look.atmosphere = linearColor(h, sat * 0.8, 0.7);
    look.haze = between(rand, 0.4, 0.9);
  } else if (type === "ice giant") {
    const h = alien ? rand() * 360 : between(rand, 175, 230);
    const sat = between(rand, 0.35, 0.65);
    look.c1 = linearColor(h, sat, between(rand, 0.55, 0.7));
    look.c2 = linearColor((h + between(rand, -12, 12) + 360) % 360, sat, between(rand, 0.42, 0.52));
    look.c3 = linearColor(h, sat * 0.8, between(rand, 0.2, 0.3));
    look.bands = between(rand, 5, 14);
    look.clouds = rand() < 0.5 ? 1 : 0;
    look.atmosphere = linearColor(h, 0.6, 0.72);
    look.haze = between(rand, 0.8, 1.2);
  } else if (type === "toxic") {
    const h = alien ? rand() * 360 : between(rand, 32, 55);
    look.c1 = linearColor(h, between(rand, 0.35, 0.55), between(rand, 0.68, 0.8));
    look.c2 = linearColor((h - 12 + 360) % 360, between(rand, 0.45, 0.65), between(rand, 0.45, 0.55));
    look.c3 = linearColor((h + 8) % 360, 0.25, between(rand, 0.84, 0.92));
    look.bands = between(rand, 2, 7);
    look.atmosphere = linearColor(h, 0.6, 0.7);
    look.haze = between(rand, 0.9, 1.3);
  } else if (type === "ice") {
    const h = between(rand, 185, 215);
    const lined = rand() < 0.5;
    look.variant = lined ? "lined" : "";
    look.c1 = linearColor(hue(h), between(rand, 0.15, 0.35), between(rand, 0.78, 0.9));
    look.c2 = linearColor(hue(h + 5), between(rand, 0.3, 0.5), between(rand, 0.55, 0.68));
    look.c3 = lined ? linearColor(hue(between(rand, 15, 30)), between(rand, 0.4, 0.6), between(rand, 0.3, 0.42))
                    : linearColor(hue(h - 10), between(rand, 0.2, 0.4), between(rand, 0.35, 0.45));
    look.atmosphere = linearColor(hue(h), 0.5, 0.8);
    look.haze = between(rand, 0.1, 0.5);
  } else if (type === "lava") {
    look.c1 = linearColor(between(rand, 0, 25), 0.25, between(rand, 0.08, 0.14));
    look.c2 = linearColor(hue(between(rand, 10, 40)), 0.95, between(rand, 0.48, 0.6));
    look.c3 = linearColor(between(rand, 10, 25), 0.2, 0.25);
    look.atmosphere = linearColor(hue(20), 0.8, 0.5);
    look.haze = between(rand, 0.2, 0.6);
  } else if (type === "sulfur") {
    look.c1 = linearColor(hue(between(rand, 48, 58)), between(rand, 0.6, 0.8), between(rand, 0.55, 0.65));
    look.c2 = linearColor(hue(between(rand, 12, 28)), between(rand, 0.6, 0.8), between(rand, 0.38, 0.48));
    look.c3 = linearColor(hue(50), 0.2, between(rand, 0.82, 0.9));
  } else if (type === "eyeball") {
    look.c1 = linearColor(hue(between(rand, 22, 40)), between(rand, 0.45, 0.6), between(rand, 0.5, 0.6));
    look.c2 = linearColor(between(rand, 200, 220), 0.6, between(rand, 0.22, 0.32));
    look.c3 = linearColor(hue(between(rand, 85, 125)), between(rand, 0.35, 0.5), between(rand, 0.28, 0.36));
    look.atmosphere = linearColor(205, 0.6, 0.68);
    look.haze = between(rand, 0.4, 0.8);
  } else if (type === "desert") {
    const h = between(rand, 22, 40);
    look.c1 = linearColor(hue(h), between(rand, 0.45, 0.65), between(rand, 0.42, 0.52));
    look.c2 = linearColor(hue(h + 8), between(rand, 0.4, 0.6), between(rand, 0.6, 0.72));
    look.c3 = linearColor(hue(h - 8), between(rand, 0.3, 0.45), between(rand, 0.22, 0.3));
    look.atmosphere = linearColor(hue(h + 5), 0.6, 0.7);
    look.haze = between(rand, 0.2, 0.6);
  } else if (type === "crystal") {
    const h = rand() * 360;
    const lit = rand() < 0.55;
    look.variant = lit ? "glowing" : "";
    look.c1 = linearColor(h, between(rand, 0.35, 0.6), between(rand, 0.5, 0.65));
    look.c2 = linearColor((h + between(rand, 25, 70)) % 360, between(rand, 0.4, 0.65), between(rand, 0.28, 0.4));
    look.c3 = linearColor(h, 0.2, between(rand, 0.85, 0.92));
    look.c4 = linearColor((h + 180) % 360, 0.9, 0.55);
    look.detail = lit ? 1 : 0;
    look.atmosphere = linearColor(h, 0.5, 0.75);
    look.haze = between(rand, 0.1, 0.35);
  } else if (type === "machine") {
    const h = pick(rand, [210, 220, 30, 45, 0]);
    const sat = between(rand, 0.03, 0.12);
    const light = pickWeighted(rand, { amber: 4, cyan: 3, red: 2, white: 2, green: 1 });
    look.variant = light;
    look.c1 = linearColor(h, sat, between(rand, 0.3, 0.4));
    look.c2 = linearColor(h, sat, between(rand, 0.5, 0.62));
    look.c3 = linearColor(h, sat, between(rand, 0.08, 0.14));
    look.c4 = {
      amber: linearColor(36, 0.95, 0.58), cyan: linearColor(186, 0.9, 0.55), red: linearColor(355, 0.9, 0.55),
      white: linearColor(45, 0.3, 0.85), green: linearColor(130, 0.8, 0.5),
    }[light];
    look.detail = Math.round(between(rand, 8, 22));
    look.atmosphere = linearColor(h, 0.2, 0.7);
    look.haze = between(rand, 0.15, 0.4);
  } else if (type === "marble") {
    const scheme = pick(rand, ["candy", "agate", "jade", "opal", "ink", "ember"]);
    const tones = {
      candy: [[330, 0.6, 0.7], [180, 0.5, 0.6], [50, 0.6, 0.8], [290, 0.5, 0.45]],
      agate: [[25, 0.45, 0.4], [35, 0.35, 0.75], [15, 0.55, 0.25], [40, 0.2, 0.9]],
      jade: [[150, 0.4, 0.4], [140, 0.25, 0.75], [165, 0.5, 0.22], [60, 0.2, 0.9]],
      opal: [[200, 0.3, 0.8], [280, 0.35, 0.75], [160, 0.35, 0.75], [40, 0.4, 0.85]],
      ink: [[225, 0.5, 0.18], [215, 0.2, 0.85], [230, 0.6, 0.35], [200, 0.1, 0.95]],
      ember: [[10, 0.7, 0.35], [35, 0.8, 0.55], [355, 0.6, 0.2], [45, 0.9, 0.75]],
    }[scheme];
    const turn = between(rand, -15, 15);
    [look.c1, look.c2, look.c3, look.c4] = tones.map(([h, s, l]) => linearColor((h + turn + 360) % 360, s, l));
    look.variant = scheme;
    look.detail = between(rand, 0.4, 0.9);
    look.atmosphere = linearColor(tones[1][0], 0.4, 0.8);
    look.haze = between(rand, 0.1, 0.4);
  } else if (type === "living") {
    const glowHue = pick(rand, [180, 300, 120, 210, 330]);
    const landHue = pick(rand, [280, 330, 160, 110, 20]);
    look.c1 = linearColor(between(rand, 190, 250), between(rand, 0.4, 0.7), between(rand, 0.08, 0.14));
    look.c2 = linearColor(landHue, between(rand, 0.35, 0.6), between(rand, 0.16, 0.26));
    look.c3 = linearColor((landHue + 30) % 360, between(rand, 0.3, 0.5), between(rand, 0.32, 0.45));
    look.c4 = linearColor(glowHue, 0.95, 0.55);
    look.sea = between(rand, -0.25, 0.15);
    look.clouds = between(rand, 0.1, 0.5);
    look.atmosphere = linearColor(glowHue, 0.7, 0.65);
    look.haze = between(rand, 0.5, 0.9);
  } else if (type === "storm") {
    const h = alien ? rand() * 360 : between(rand, 215, 290);
    look.c1 = linearColor(h, between(rand, 0.3, 0.5), between(rand, 0.12, 0.2));
    look.c2 = linearColor((h + 20) % 360, between(rand, 0.3, 0.5), between(rand, 0.3, 0.4));
    look.c3 = linearColor((h - 15 + 360) % 360, 0.25, between(rand, 0.55, 0.7));
    look.bands = between(rand, 4, 11);
    look.c4 = linearColor(pick(rand, [200, 270, 50]), 0.6, 0.85);
    look.detail = between(rand, 0.8, 2.5);
    look.atmosphere = linearColor(h, 0.5, 0.6);
    look.haze = between(rand, 0.7, 1.1);
  } else if (type === "canyon") {
    const h = between(rand, 0, 30);
    look.c1 = linearColor(hue(h), between(rand, 0.5, 0.7), between(rand, 0.38, 0.48));
    look.c2 = linearColor(hue(h + 18), between(rand, 0.45, 0.6), between(rand, 0.6, 0.7));
    look.c3 = linearColor(hue(h - 5), between(rand, 0.5, 0.7), between(rand, 0.18, 0.26));
    look.c4 = linearColor(hue(h + 25), 0.3, 0.82);
    look.detail = Math.round(between(rand, 5, 11));
    look.atmosphere = linearColor(hue(h + 10), 0.5, 0.7);
    look.haze = between(rand, 0.2, 0.5);
  } else {
    const core = pickWeighted(rand, { molten: 3, cyan: 2, violet: 2, green: 1, white: 1 });
    const h = between(rand, 15, 40);
    look.variant = core;
    look.c1 = linearColor(h, 0.12, between(rand, 0.12, 0.18));
    look.c2 = linearColor(h, 0.15, between(rand, 0.28, 0.36));
    look.c3 = linearColor(h, 0.1, 0.05);
    look.c4 = {
      molten: linearColor(22, 1, 0.52), cyan: linearColor(185, 0.95, 0.55), violet: linearColor(285, 0.9, 0.6),
      green: linearColor(125, 0.9, 0.5), white: linearColor(210, 0.5, 0.8),
    }[core];
    look.detail = between(rand, 1.3, 2.4);
    look.atmosphere = look.c4;
    look.haze = between(rand, 0.25, 0.5);
  }
  const airless = ["lava", "sulfur", "cratered", "machine", "shattered", "crystal", "marble"];
  if (look.haze > 0.3 && !airless.includes(type) && rand() < 0.35) look.aurora = between(rand, 0.6, 1.3);
  if (GIANTS.has(type) && rand() < 0.35) look.hexagon = 1;
  if (["cratered", "ice", "rocky", "sulfur", "desert"].includes(type) && rand() < 0.22) look.twoFaced = 1;
  const ringChance = GIANTS.has(type) ? 0.55 : ["cratered", "rocky", "crystal", "marble"].includes(type) ? 0.14 : 0.07;
  if (rand() < ringChance) {
    const inner = between(rand, 1.2, 1.45);
    const kind = pickWeighted(rand, { dust: 3, ice: 3, gold: 2, dark: 2, rainbow: 1, glowing: 1, ringlets: 2 });
    const color = {
      dust: () => linearColor(between(rand, 25, 40), between(rand, 0.15, 0.35), between(rand, 0.55, 0.7)),
      ice: () => linearColor(between(rand, 190, 215), between(rand, 0.1, 0.25), between(rand, 0.75, 0.88)),
      gold: () => linearColor(between(rand, 38, 50), between(rand, 0.35, 0.55), between(rand, 0.6, 0.72)),
      dark: () => linearColor(between(rand, 15, 30), 0.15, between(rand, 0.25, 0.35)),
      rainbow: () => linearColor(40, 0.1, 0.8),
      glowing: () => linearColor(pick(rand, [186, 300, 30, 130]), 0.9, 0.55),
      ringlets: () => linearColor(between(rand, 20, 210), between(rand, 0.1, 0.3), between(rand, 0.6, 0.8)),
    }[kind]();
    const style = { rainbow: 1, glowing: 2, ringlets: 3 }[kind] || 0;
    look.ring = { inner, outer: inner + between(rand, 0.15, 0.55), density: between(rand, 0.45, 0.95), color, kind, style };
  }
  return look;
}

// The look of a planet whose colour says something: a grey rock for a note its INDEX.md does not
// name ("lost"), a red planet for a lesson given again ("again"). Its relief still comes from its path.
export function markedLook(path, mark) {
  const look = lookOf(path, mark === "lost" ? "cratered" : "rocky");
  Object.assign(look, { mark, ring: null, aurora: 0, hexagon: 0, twoFaced: 0, variant: mark });
  if (mark === "lost") {
    look.c1 = linearColor(30, 0.03, 0.42);
    look.c2 = linearColor(30, 0.03, 0.6);
    look.c3 = linearColor(30, 0.03, 0.2);
    look.haze = 0;
  } else {
    look.c1 = linearColor(4, 0.75, 0.38);
    look.c2 = linearColor(10, 0.7, 0.55);
    look.c3 = linearColor(0, 0.6, 0.18);
    look.atmosphere = linearColor(5, 0.7, 0.6);
    look.haze = 0.4;
  }
  return look;
}
