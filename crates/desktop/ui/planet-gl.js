// The planets of the memory atlas in real 3D (decisions 705, 713, 714 and the one after 715), light on
// the machine. What is costly, a planet's ground, colours, relief and clouds, is worked out once and
// kept as a flat map of the world in two textures; what moves is done cheaply: the planets visible are
// lit by their own sun and turned on their own axis, in one pass, each into a square of a WebGL
// canvas, LIGHT_EVERY_MS apart at most. Their pixels are asked back without waiting for the GPU,
// which may be busy with something else (a model running beside), and copied once ready into a 2D
// canvas that atlas.js draws from: drawing from the WebGL canvas itself would wait for the GPU.
// Without WebGL2, `ok` stays false and the atlas keeps its 2D planets.

import { TYPES } from "./planet-look.js";

// How much of their glow, lightning and aurora the planets keep (decision 714: light to the eye).
const CALM = 0.5;
// The canvas the planets are lit into, each in a square of its own. The page reads it back whole
// after each lighting, so it is only as big as what it holds: a width of SHEET_WIDTHS, a height of a
// power of two from SHEET_LOW to SHEET_HEIGHT, given back after SHRINK_AFTER_MS once too big.
const SHEET_WIDTHS = [512, 1024, 2048];
const SHEET_WIDTH = 2048;
const SHEET_LOW = 64;
const SHEET_HEIGHT = 1024;
const SHRINK_AFTER_MS = 2000;
const CELL_MAX = 1024;
const GAP = 2;
// A map is twice as wide as it is high, and about four texels wide per pixel of radius on screen.
const MAP_MIN = 16;
const MAP_MAX = 2048;
// The texture holding the maps of one width: its size in texels. Each map has a column of the
// other side on each side, so that the seam where longitude starts again never shows.
const MAP_SHEETS = new Map([
  [16, [1024, 512]], [32, [1024, 1024]], [64, [1024, 1024]], [128, [1024, 1024]],
  [256, [2048, 1024]], [512, [1028, 1024]], [1024, [1026, 1024]], [2048, [2050, 1024]],
]);
// Texels of maps worked out per frame at most: a big map is made in bands over several frames.
const BAKE_TEXELS = 2048 * 64;
// The glow kept in a map channel is divided by this, so that the brightest still fits.
const GLOW_SCALE = 6;
const FLOATS_PER_PLANET = 56;
// The planets are lit again this often at most: their light and their turn change slowly, and each
// time the canvas is read again whole by the page. Sooner when one shows up or grows or shrinks a lot.
const LIGHT_EVERY_MS = 66;
const SIDE_KEPT = [0.8, 1.25];

// How far past its radius a planet's image reaches: its ring, or its air.
export function extentOf(look) {
  return look.ring ? look.ring.outer * 1.02 : 1.08;
}

// The width of the map a planet `radius` pixels wide on screen is drawn from.
export function mapWidthFor(radius) {
  const want = 2 ** Math.ceil(Math.log2(Math.max(1, radius * 4)));
  return Math.max(MAP_MIN, Math.min(MAP_MAX, want));
}

const INSTANCE_INPUTS = `
layout(location = 0) in vec2 a_corner;
layout(location = 1) in vec4 i_center;   // the square drawn: centre and half size, in clip space
layout(location = 2) in vec4 i_seed;     // seed, type, east x, spin
layout(location = 3) in vec4 i_c1;       // colour, sea level
layout(location = 4) in vec4 i_c2;       // colour, clouds
layout(location = 5) in vec4 i_c3;       // colour, bands
layout(location = 6) in vec4 i_atm;      // colour, haze
layout(location = 7) in vec4 i_ring;     // inner, outer, density, has ring
layout(location = 8) in vec4 i_ringc;    // colour, phase
layout(location = 9) in vec4 i_c4;       // colour, detail
layout(location = 10) in vec4 i_fx;      // aurora, polar hexagon, two faced, ring style
layout(location = 11) in vec4 i_cell;    // radius in pixels, time, extent
layout(location = 12) in vec4 i_light;   // toward the sun, east y
layout(location = 13) in vec4 i_axis;    // the axis it turns on, east z
layout(location = 14) in vec4 i_map;     // where its map starts in the map sheet, the map's width
`;

const FLATS = `seed, c1, c2, c3, atm, ring, ringc, c4, fx, cell, light, axis, map`;

const SQUARE_VERTEX = `#version 300 es
${INSTANCE_INPUTS}
out vec3 v_world;
flat out vec4 v_seed, v_c1, v_c2, v_c3, v_atm, v_ring, v_ringc, v_c4, v_fx, v_cell, v_light, v_axis, v_map;
void main() {
  v_world = vec3(a_corner * i_cell.z, 0.0);
  gl_Position = vec4(i_center.xy + a_corner * i_center.zw, 0.0, 1.0);
  v_seed = i_seed; v_c1 = i_c1; v_c2 = i_c2; v_c3 = i_c3; v_atm = i_atm; v_ring = i_ring;
  v_ringc = i_ringc; v_c4 = i_c4; v_fx = i_fx; v_cell = i_cell; v_light = i_light; v_axis = i_axis; v_map = i_map;
}`;

const FLAT_INPUTS = `
in vec3 v_world;
flat in vec4 v_seed, v_c1, v_c2, v_c3, v_atm, v_ring, v_ringc, v_c4, v_fx, v_cell, v_light, v_axis, v_map;
`;

const NOISE = `
float hash(vec3 p) {
  p = fract(p * 0.3183099 + 0.1);
  p *= 17.0;
  return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}
float noise(vec3 x) {
  vec3 i = floor(x);
  vec3 f = fract(x);
  f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  return mix(mix(mix(hash(i), hash(i + vec3(1, 0, 0)), f.x),
                 mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), f.x), f.y),
             mix(mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), f.x),
                 mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}
const mat3 TURN = mat3(0.00, 0.80, 0.60, -0.80, 0.36, -0.48, -0.60, -0.48, 0.64);
// Fractal noise in about -1..1, with as many octaves as the planet's size on screen needs.
float fbm(vec3 p, float octaves) {
  float sum = 0.0, amp = 0.5, norm = 0.0;
  for (int i = 0; i < 10; i++) {
    float w = clamp(octaves - float(i), 0.0, 1.0);
    if (w <= 0.0) break;
    sum += amp * w * noise(p);
    norm += amp * w;
    p = TURN * p * 2.03;
    amp *= 0.5;
  }
  return (sum / norm - 0.5) * 2.0;
}
// Distances to the two nearest points of a jittered grid, and the cell of the nearest.
vec2 cells(vec3 p, out vec3 cell) {
  vec3 i = floor(p);
  vec3 f = fract(p);
  float d1 = 9.0, d2 = 9.0;
  cell = i;
  for (int z = -1; z <= 1; z++) for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    vec3 g = vec3(x, y, z);
    vec3 o = vec3(hash(i + g), hash(i + g + 11.1), hash(i + g + 27.3));
    vec3 r = g + o - f;
    float d = dot(r, r);
    if (d < d1) { d2 = d1; d1 = d; cell = i + g; }
    else if (d < d2) { d2 = d; }
  }
  return vec2(sqrt(d1), sqrt(d2));
}
`;

// The colour a planet's glow has: the map keeps how much, not which.
const GLOW_COLOR = `
vec3 glowColor(int type) {
  if (type == 1) return vec3(1.0, 0.72, 0.38);
  if (type == 4) return v_c2.rgb;
  if (type == 8) return vec3(1.0, 0.35, 0.05);
  return v_c4.rgb;
}
float maxOf(vec3 c) { return max(c.r, max(c.g, c.b)); }
`;

// Works out a planet's map, a band of rows at a time: for each texel, the point of the sphere at
// its longitude and latitude, what the validated surface gives there (decision 713), kept in two
// textures: colour and shine; glow, cloud cover and the slope of the ground east and north.
const BAKE_FRAGMENT = `#version 300 es
precision highp float;
${FLAT_INPUTS}
layout(location = 0) out vec4 out0;
layout(location = 1) out vec4 out1;
float u_time;
float v_px;
${NOISE}
${GLOW_COLOR}
float octaves;
vec3 offset;
float sunSide;   // how much this point faces the sun, -1..1, for planets locked to it
float facing;    // how much the sphere faces the viewer here, 0 at the edge
vec3 facetCell;  // crystal: the facet this point is on
float facetSeam; // crystal: distance to the facet's edge

// Square panels on the six faces of a cube wrapped around the sphere: the panel, and where in it.
vec3 panelOf(vec3 l, float count, out vec2 inside) {
  vec3 a = abs(l);
  vec2 uv;
  float face;
  if (a.x >= a.y && a.x >= a.z) { uv = l.yz / a.x; face = sign(l.x); }
  else if (a.y >= a.z) { uv = l.xz / a.y; face = sign(l.y) * 2.0; }
  else { uv = l.xy / a.z; face = sign(l.z) * 3.0; }
  vec2 g = uv * count;
  inside = fract(g);
  return vec3(floor(g), face * 7.0);
}

// Cracked into plates that sit at their own height and slope.
float plates(vec3 l, vec3 q, out float seam) {
  vec3 cell;
  vec2 d = cells(q * v_c4.w, cell);
  seam = d.y - d.x;
  vec3 slope = vec3(hash(cell + 1.3), hash(cell + 7.7), hash(cell + 4.1)) - 0.5;
  return hash(cell) * 0.2 + dot(l, slope) * 0.35;
}

// Bowls with a raised rim, scattered on a grid of cells; density is the share of cells that hold one.
float craters(vec3 p, float density) {
  vec3 i = floor(p);
  vec3 f = fract(p);
  float h = 0.0;
  for (int z = -1; z <= 1; z++) for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    vec3 g = vec3(x, y, z);
    vec3 cell = i + g;
    if (hash(cell + 3.7) > density) continue;
    vec3 o = vec3(hash(cell), hash(cell + 11.1), hash(cell + 27.3));
    float size = 0.18 + 0.27 * hash(cell + 5.9);
    float d = length(g + o - f) / size;
    if (d < 1.0) h += size * (d * d - 1.0) * 0.7;
    h += size * 0.3 * exp(-pow((d - 1.0) * 5.0, 2.0));
  }
  return h;
}

// The relief of the ground, by type; the sea and gas giants have none.
float heightAt(vec3 l, int type) {
  vec3 q = l + offset;
  if (type == 0) {        // rocky
    float h = fbm(q * 2.2, octaves);
    float ridge = 1.0 - abs(fbm(q * 5.0 + 3.1, octaves - 1.0));
    return h + 0.25 * ridge * ridge + craters(q * 4.0, 0.3) * 0.9;
  }
  if (type == 10) {       // cratered, airless
    return fbm(q * 2.0, octaves) * 0.35 + craters(q * 2.5, 0.55) * 1.3 + craters(q * 7.0, 0.5) * 0.7
         + craters(q * 18.0, 0.45) * 0.35;
  }
  if (type == 9) return fbm(q * 2.2, octaves) * 0.8;          // eyeball
  if (type == 8) return fbm(q * 3.0, octaves) * 0.2 + craters(q * 3.5, 0.35) * 0.5;  // sulfur
  if (type == 1) {        // ocean world: land only above the sea
    float h = fbm(q * 1.3, octaves) + 0.35 * fbm(q * 4.0, octaves - 1.0);
    return max(h, v_c1.w);
  }
  if (type == 3) return fbm(q * 2.5, octaves) * 0.6;          // ice
  if (type == 4) return fbm(q * 2.8, octaves);                // lava
  if (type == 5) {        // desert, with dunes
    float h = fbm(q * 1.6, octaves);
    float dunes = sin(dot(l, normalize(vec3(0.7, 0.2, 0.68))) * 90.0 + fbm(q * 3.0, 3.0) * 8.0);
    return h + 0.03 * dunes * smoothstep(0.0, -0.3, h);
  }
  if (type == 12) {       // machine: blocks of four heights, with grooves between them
    vec2 inside;
    vec3 panel = panelOf(l, v_c4.w, inside);
    vec2 e = min(inside, 1.0 - inside);
    float groove = smoothstep(0.0, 0.1, min(e.x, e.y));
    return floor(hash(panel + 0.5) * 4.0) * 0.06 * groove - (1.0 - groove) * 0.05;
  }
  if (type == 14) {       // living: land above the sea, like the ocean world
    float h = fbm(q * 1.5, octaves) + 0.3 * fbm(q * 5.0, octaves - 1.0);
    return max(h, v_c1.w);
  }
  if (type == 16) {       // canyon: terraces cut by deep winding valleys
    float h = fbm(q * 1.8, octaves);
    float valley = 1.0 - abs(fbm(q * 2.6 + 2.0, octaves - 1.0));
    h -= 0.55 * pow(valley, 10.0);
    float steps = h * v_c4.w;
    return (floor(steps) + smoothstep(0.0, 0.2, fract(steps))) / v_c4.w;
  }
  if (type == 17) {       // shattered: tilted plates, deep chasms between
    float seam;
    float h = plates(l, q, seam) + fbm(q * 4.0, octaves) * 0.06;
    float gap = smoothstep(0.03, 0.14, seam);
    return mix(-0.45, h, gap);
  }
  return 0.0;
}

vec3 albedoAt(vec3 l, int type, float h, out float shine, out vec3 glow) {
  vec3 q = l + offset;
  shine = 0.04;
  glow = vec3(0.0);
  if (type == 10) {
    float maria = smoothstep(0.0, -0.25, fbm(q * 0.8 + 3.0, octaves - 2.0));
    vec3 c = mix(v_c1.rgb, v_c2.rgb, smoothstep(-0.3, 0.3, h));
    return mix(c, v_c3.rgb, maria * 0.7);
  }
  if (type == 6) {        // toxic: a lid of swirling cloud, no ground in sight
    vec3 w = vec3(fbm(q * 1.4, 4.0), fbm(q * 1.4 + 5.2, 4.0), fbm(q * 1.4 + 9.1, 4.0));
    float v = fbm(q * 2.0 + w * 1.6 + vec3(0.0, l.y * v_c3.w, 0.0), octaves);
    vec3 c = mix(v_c2.rgb, v_c1.rgb, smoothstep(-0.45, 0.35, v));
    return mix(c, v_c3.rgb, smoothstep(0.2, 0.55, v + 0.3 * w.x));
  }
  if (type == 7) {        // ice giant: soft bands, sometimes a dark spot
    float warp = fbm(vec3(l.x * 2.0, l.y * 6.0, l.z * 2.0) + offset, octaves);
    float t = sin(l.y * v_c3.w + warp * 1.2);
    vec3 c = mix(v_c2.rgb, v_c1.rgb, 0.5 + 0.35 * t);
    vec3 spot = normalize(vec3(cos(offset.y), -0.35, sin(offset.y)));
    float s = smoothstep(0.14, 0.06, length((l - spot) * vec3(1.0, 1.8, 1.0)));
    shine = 0.05;
    return mix(c, v_c3.rgb, s * v_c2.w);
  }
  if (type == 8) {        // sulfur: yellow and orange, black vents ringed with red
    float v = craters(q * 3.5, 0.35);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, smoothstep(-0.25, 0.35, fbm(q * 2.0, octaves)));
    c = mix(c, v_c3.rgb, smoothstep(0.2, 0.45, fbm(q * 3.5 + 6.0, octaves - 1.0)) * 0.8);
    c = mix(c, v_c2.rgb * 0.45, smoothstep(0.005, 0.05, v) * 0.7);
    c = mix(c, vec3(0.02, 0.015, 0.01), smoothstep(-0.02, -0.12, v));
    glow = vec3(1.0, 0.35, 0.05) * smoothstep(-0.14, -0.2, v) * 1.5;
    return c;
  }
  if (type == 9) {        // eyeball: burnt where the sun stands, frozen behind, a band of life between
    float hot = smoothstep(0.35, 0.75, sunSide + h * 0.25);
    float cold = smoothstep(0.1, -0.25, sunSide + h * 0.25);
    vec3 c = mix(v_c3.rgb, v_c1.rgb, hot);
    float band = (1.0 - hot) * (1.0 - cold);
    if (h < 0.0 && band > 0.3) { shine = 1.0; c = v_c2.rgb; }
    return mix(c, vec3(0.86, 0.9, 0.95), cold);
  }
  if (type == 11) {       // crystal: flat facets that change colour with the angle, seams that may glow
    float k = hash(facetCell + 2.2);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, k);
    vec3 film = 0.5 + 0.5 * cos(6.283 * (vec3(0.0, 0.33, 0.67) + k * 0.6 + (1.0 - facing) * 1.4));
    c = mix(c, c * film * 2.2, 0.55);
    float edge = smoothstep(0.045, 0.0, facetSeam);
    c = mix(c, v_c3.rgb, edge * 0.6);
    glow = v_c4.rgb * edge * v_c4.w * 2.5;
    shine = 1.0;
    return c;
  }
  if (type == 12) {       // machine: metal panels, lit seams and windows, a glowing trench round the middle
    vec2 inside;
    vec3 panel = panelOf(l, v_c4.w, inside);
    float k = hash(panel + 3.3);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, k);
    float sharp = clamp(v_px / (v_c4.w * 6.0) - 0.3, 0.0, 1.0);
    vec2 e = min(inside, 1.0 - inside);
    float line = (1.0 - smoothstep(0.0, 0.06, min(e.x, e.y))) * sharp;
    vec2 room = floor(inside * 4.0);
    vec2 r = fract(inside * 4.0);
    float lit = step(0.55, hash(panel * 1.7 + vec3(room, 0.0))) * step(0.45, k);
    float window = lit * step(0.25, r.x) * step(r.x, 0.75) * step(0.25, r.y) * step(r.y, 0.75) * sharp;
    c = mix(c, v_c3.rgb, line);
    float trench = smoothstep(0.045, 0.03, abs(l.y));
    c = mix(c, v_c3.rgb * 0.5, trench);
    glow = v_c4.rgb * (line * 0.9 + window * 0.7 + (1.0 - sharp) * 0.18);
    shine = 0.5;
    return c;
  }
  if (type == 13) {       // marble: colours folded into each other, thin veins, polished
    vec3 w = vec3(fbm(q * 1.2, 5.0), fbm(q * 1.2 + 4.3, 5.0), fbm(q * 1.2 + 8.7, 5.0));
    float v = fbm(q * 1.6 + w * 2.6, octaves);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, smoothstep(-0.5, 0.0, v));
    c = mix(c, v_c3.rgb, smoothstep(0.05, 0.5, v));
    float vein = 1.0 - smoothstep(0.0, 0.04, abs(fbm(q * 2.4 + w * 3.0, octaves)));
    shine = 0.6;
    return mix(c, v_c4.rgb, vein * v_c4.w);
  }
  if (type == 14) {       // living: dark jungle that glows at night along its rivers and in its seas
    float sea = v_c1.w;
    float ground = fbm(q * 1.5, octaves) + 0.3 * fbm(q * 5.0, octaves - 1.0);
    float pulse = 1.0;
    if (ground <= sea) {
      float shore = smoothstep(sea - 0.3, sea, ground);
      float bloom = smoothstep(0.05, 0.45, fbm(q * 3.0 + 2.0, octaves - 1.0));
      glow = v_c4.rgb * bloom * 0.3 * pulse;
      shine = 0.6;
      return v_c1.rgb * mix(0.6, 1.6, shore);
    }
    vec3 c = mix(v_c2.rgb, v_c3.rgb, smoothstep(sea + 0.1, sea + 0.5, ground));
    float vein = 1.0 - smoothstep(0.0, 0.05, abs(fbm(q * 3.5 + 1.0, octaves)));
    glow = v_c4.rgb * (vein * 1.6 + 0.15) * pulse;
    return mix(c, c * 1.6 + v_c4.rgb * 0.1, vein * 0.5);
  }
  if (type == 15) {       // storm: dark bands under thick cloud, lightning flashing here and there
    vec3 w = vec3(fbm(q * 1.5, 4.0), fbm(q * 1.5 + 3.0, 4.0), fbm(q * 1.5 + 6.0, 4.0));
    float warp = fbm(vec3(l.x * 2.0, l.y * 8.0, l.z * 2.0) + w * 0.8 + offset, octaves);
    float band = sin(l.y * v_c3.w * 2.0 + warp * 3.0);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, 0.5 + 0.5 * band);
    float streak = fbm(vec3(l.x * 3.0, l.y * 16.0, l.z * 3.0) + w * 1.5 + offset * 1.3, octaves);
    c = mix(c, v_c3.rgb, smoothstep(0.15, 0.6, streak) * 0.75);
    vec3 cell;
    vec2 d = cells(q * 5.0, cell);
    float clock = u_time * v_c4.w * 3.0 + hash(cell) * 10.0;
    float flash = step(0.8, hash(cell + floor(clock) * 0.37)) * pow(1.0 - fract(clock), 3.0);
    float bolt = 1.0 - smoothstep(0.0, 0.05, abs(fbm(q * 18.0 + floor(clock), 3.0)));
    glow = vec3(0.0 * flash * bolt);
    shine = 0.02;
    return c;
  }
  if (type == 16) {       // canyon: layered rock, pale on the flats, dark down the valleys
    float strata = 0.5 + 0.5 * sin(h * v_c4.w * 18.85 + fbm(q * 6.0, 3.0) * 1.5);
    vec3 c = mix(v_c3.rgb, v_c1.rgb, smoothstep(-0.55, -0.05, h));
    c = mix(c, v_c2.rgb, smoothstep(0.05, 0.45, h));
    c *= 0.8 + 0.4 * strata;
    float flat_ = smoothstep(0.15, 0.4, fract(h * v_c4.w));
    return mix(c, v_c4.rgb, flat_ * 0.25 * smoothstep(-0.2, 0.2, h));
  }
  if (type == 17) {       // shattered: dark crust over a glowing core
    float seam;
    plates(l, q, seam);
    float chasm = smoothstep(0.12, 0.03, seam);
    float crack = (1.0 - smoothstep(0.0, 0.03, abs(fbm(q * 5.0 + 3.0, octaves - 1.0)))) * (1.0 - chasm);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, smoothstep(-0.3, 0.3, fbm(q * 2.5, octaves)));
    glow = v_c4.rgb * (chasm * 3.0 + crack * 0.8);
    return mix(c, v_c3.rgb, chasm);
  }
  if (type == 0) {
    float dark = smoothstep(-0.05, -0.3, fbm(q * 0.9 + 7.0, octaves - 2.0));
    vec3 c = mix(v_c1.rgb, v_c2.rgb, smoothstep(-0.35, 0.45, h));
    return mix(c, v_c3.rgb, dark * 0.8);
  }
  if (type == 1) {
    float sea = v_c1.w;
    float ground = fbm(q * 1.3, octaves) + 0.35 * fbm(q * 4.0, octaves - 1.0);
    if (ground <= sea) {
      shine = 1.0;
      return mix(v_c1.rgb * 0.55, v_c1.rgb * 1.9, smoothstep(sea - 0.25, sea, ground));
    }
    vec3 c = mix(v_c2.rgb, v_c3.rgb, smoothstep(sea + 0.05, sea + 0.45, ground));
    if (v_c3.w > 0.0) {
      float town = smoothstep(0.62, 0.8, noise(q * 70.0)) * smoothstep(0.1, 0.4, fbm(q * 5.0, 4.0));
      glow = vec3(1.0, 0.72, 0.38) * town * v_c3.w * smoothstep(sea, sea + 0.08, ground);
    }
    float cap = smoothstep(0.72, 0.82, abs(l.y) + 0.1 * fbm(q * 3.0, 4.0));
    return mix(c, vec3(0.85, 0.88, 0.92), cap);
  }
  if (type == 2) {
    float lat = l.y;
    float warp = fbm(vec3(l.x * 2.0, l.y * 7.0, l.z * 2.0) + offset, octaves);
    float v = lat * v_c3.w + warp * v_c2.w;
    float t = 0.5 + 0.5 * sin(v);
    float t2 = 0.5 + 0.5 * sin(v * 2.3 + 1.0);
    vec3 c = mix(mix(v_c1.rgb, v_c2.rgb, t), v_c3.rgb, t2 * 0.55);
    c *= 0.92 + 0.16 * fbm(vec3(l.x * 6.0, l.y * 30.0, l.z * 6.0) + offset, octaves - 1.0);
    vec3 storm = normalize(vec3(cos(offset.x), (fract(offset.y) - 0.5) * 0.8, sin(offset.x)));
    vec3 e = (l - storm) * vec3(1.0, 2.2, 1.0);
    float s = smoothstep(0.16, 0.05, length(e) + 0.03 * fbm(q * 9.0, 4.0));
    shine = 0.02;
    return mix(c, mix(v_c2.rgb, v_c3.rgb, 0.3) * 1.15, s * 0.85);
  }
  if (type == 3) {
    float crack = 1.0 - smoothstep(0.0, 0.03, abs(fbm(q * 3.0 + 5.0, octaves - 1.0)));
    crack *= smoothstep(-0.2, 0.3, fbm(q * 1.2, 3.0));
    vec3 c = mix(v_c2.rgb, v_c1.rgb, smoothstep(-0.4, 0.3, h / 0.6));
    shine = 0.35;
    return mix(c, v_c3.rgb, crack * 0.8);
  }
  if (type == 4) {
    float vein = abs(fbm(q * 4.5 + 2.0, octaves));
    float crack = 1.0 - smoothstep(0.0, 0.07, vein);
    float pool = smoothstep(-0.32, -0.38, h);
    glow = v_c2.rgb * (crack * 2.5 + pool * 3.0);
    return mix(v_c1.rgb, v_c3.rgb, smoothstep(-0.2, 0.5, h)) * (1.0 - max(crack, pool));
  }
  float rock = smoothstep(0.15, 0.35, fbm(q * 2.4 + 4.0, octaves - 1.0));
  vec3 c = mix(v_c1.rgb, v_c2.rgb, smoothstep(-0.3, 0.3, h));
  return mix(c, v_c3.rgb, rock * 0.7);
}


void main() {
  vec2 local = gl_FragCoord.xy - v_map.xy;
  float width = v_map.z;
  float lon = (floor(local.x) - 0.5) / width * 6.2831853;
  float lat = ((floor(local.y) + 0.5) / (width * 0.5) - 0.5) * 3.14159265;
  vec3 l = vec3(cos(lat) * cos(lon), sin(lat), cos(lat) * sin(lon));
  u_time = 0.0;
  v_px = v_cell.x;
  int type = int(v_seed.y + 0.5);
  octaves = clamp(2.5 + log2(max(v_px, 1.0) / 6.0), 2.0, 9.0);
  offset = vec3(v_seed.x * 53.1, v_seed.x * 31.7, v_seed.x * 17.3);
  sunSide = 0.0;
  facing = 1.0;

  vec3 nl = l;
  float h0 = heightAt(l, type);
  bool smooth_ = type == 2 || type == 6 || type == 7 || type == 13 || type == 15;
  if (type == 11) {
    vec3 cell;
    vec2 d = cells((l + offset) * 2.4, cell);
    facetCell = cell;
    facetSeam = d.y - d.x;
    vec3 o = vec3(hash(cell), hash(cell + 11.1), hash(cell + 27.3));
    vec3 middle = normalize((cell + o) / 2.4 - offset);
    vec3 lean = vec3(hash(cell + 1.3), hash(cell + 7.7), hash(cell + 4.1)) - 0.5;
    nl = normalize(middle + lean * 0.5);
  } else if (!smooth_) {
    float eps = clamp(1.2 / max(v_px, 1.0), 0.0012, 0.03);
    vec3 t1 = normalize(cross(l, abs(l.y) < 0.95 ? vec3(0, 1, 0) : vec3(1, 0, 0)));
    vec3 t2 = cross(l, t1);
    float h1 = heightAt(normalize(l + t1 * eps), type);
    float h2 = heightAt(normalize(l + t2 * eps), type);
    float bump = type == 1 || type == 14 ? 0.06 : type == 3 || type == 12 ? 0.04
               : type == 10 || type == 16 || type == 17 ? 0.11 : 0.08;
    nl = normalize(l - bump * ((h1 - h0) / eps * t1 + (h2 - h0) / eps * t2));
  }

  float shine;
  vec3 glow;
  vec3 albedo = albedoAt(l, type, h0, shine, glow);
  if (v_fx.y > 0.5 && l.y > 0.0) {
    float side = 1.0472;
    float a = atan(l.z, l.x) + offset.x;
    float wall = 0.3 * cos(side * 0.5) / cos(mod(a, side) - side * 0.5);
    float r = length(l.xz);
    float inside = smoothstep(0.012, -0.012, r - wall);
    albedo = mix(albedo, mix(v_c2.rgb, v_c1.rgb, 0.3 + 0.3 * sin(r * 60.0)), inside * 0.7);
    albedo = mix(albedo, v_c3.rgb, smoothstep(0.015, 0.0, abs(r - wall)) * 0.8);
    albedo = mix(albedo, v_c2.rgb * 0.4, smoothstep(0.05, 0.02, r));
  }
  if (v_fx.z > 0.5) {
    float half_ = smoothstep(-0.12, 0.12, l.x + 0.15 * fbm((l + offset) * 2.0, 4.0));
    albedo = mix(albedo, albedo * 0.16 + v_c3.rgb * 0.04, half_);
  }
  float cover = 0.0;
  if (v_c2.w > 0.0 && !smooth_) {
    vec3 lc = l + offset * 1.7;
    float edgeOf = 0.62 - 0.16 * v_c2.w;
    cover = smoothstep(edgeOf, edgeOf + 0.12, fbm(lc * vec3(2.5, 5.0, 2.5), octaves - 1.0) * 0.5 + 0.5);
  }
  float amount = maxOf(glow) / max(maxOf(glowColor(type)), 1e-3) / ${GLOW_SCALE}.0;
  if (type == 9) amount = h0 * 0.5 + 0.5;
  if (type == 11) shine = hash(facetCell + 2.2);
  vec3 east = normalize(vec3(l.z, 0.0, -l.x) + vec3(1e-6, 0.0, 0.0));
  vec3 north = cross(l, east);
  out0 = vec4(sqrt(clamp(albedo * 0.5, 0.0, 1.0)), shine);
  out1 = vec4(clamp(amount, 0.0, 1.0), cover, dot(nl, east) * 0.5 + 0.5, dot(nl, north) * 0.5 + 0.5);
}`;

// The frame of a planet as it turns: its axis, and where longitude starts after turning by `turn`.
const TURNING = `
vec3 axisNow;
vec3 xNow;
vec3 zNow;
void turnBy(float turn) {
  axisNow = normalize(v_axis.xyz);
  vec3 east = normalize(vec3(v_seed.z, v_light.w, v_axis.w));
  vec3 north = cross(east, axisNow);
  float c = cos(turn), s = sin(turn);
  xNow = east * c - north * s;
  zNow = cross(xNow, axisNow);
}
vec3 toLocal(vec3 v) { return vec3(dot(v, xNow), dot(v, axisNow), dot(v, zNow)); }
vec3 toFrame(vec3 v) { return xNow * v.x + axisNow * v.y + zNow * v.z; }
`;

// Lights a planet every frame from its map: the sphere seen from the front, its sun where it really
// stands (a crescent before it, full behind it), what moves done here at little cost.
const LIGHT_FRAGMENT = `#version 300 es
precision highp float;
${FLAT_INPUTS}
uniform sampler2D u_map0;
uniform sampler2D u_map1;
uniform vec2 u_sheet;
uniform float u_calm;
out vec4 color;
${NOISE}
${GLOW_COLOR}
${TURNING}
vec2 mapAt(vec3 l, float shift) {
  float lon = fract(atan(l.z, l.x) / 6.2831853 + shift);
  float lat = asin(clamp(l.y, -1.0, 1.0)) / 3.14159265 + 0.5;
  float width = v_map.z;
  float height = width * 0.5;
  return (v_map.xy + vec2(1.0 + lon * width, clamp(lat * height, 0.5, height - 0.5))) / u_sheet;
}
void main() {
  vec3 rd = vec3(0.0, 0.0, -1.0);
  vec3 eye = vec3(v_world.xy, 4.0);
  float b = dot(eye, rd);
  float h = b * b - (dot(eye, eye) - 1.0);
  if (h < 0.0) discard;
  vec3 p = eye + rd * (-b - sqrt(h));
  vec3 n = p;
  gl_FragDepth = 0.5 - 0.2 * p.z;

  int type = int(v_seed.y + 0.5);
  float time = v_cell.y;
  vec3 L = normalize(v_light.xyz);
  turnBy(v_ringc.w + time * v_seed.w);
  vec3 l = toLocal(n);
  vec2 at = mapAt(l, 0.0);
  vec4 m0 = texture(u_map0, at);
  vec4 m1 = texture(u_map1, at);
  vec3 east = normalize(vec3(l.z, 0.0, -l.x) + vec3(1e-6, 0.0, 0.0));
  vec3 north = cross(l, east);
  vec2 slope = m1.zw * 2.0 - 1.0;
  vec3 nl = normalize(slope.x * east + slope.y * north + sqrt(max(0.0, 1.0 - dot(slope, slope))) * l);
  vec3 nb = toFrame(nl);
  vec3 albedo = m0.rgb * m0.rgb * 2.0;
  float shine = m0.a;
  vec3 glow = glowColor(type) * m1.x * ${GLOW_SCALE}.0;
  float soft = dot(n, L);
  vec3 offset = vec3(v_seed.x * 53.1, v_seed.x * 31.7, v_seed.x * 17.3);
  bool smooth_ = type == 2 || type == 6 || type == 7 || type == 13 || type == 15;

  if (type == 9) {        // eyeball: burnt where its sun stands, frozen behind, a band of life between
    float h0 = m1.x * 2.0 - 1.0;
    float hot = smoothstep(0.35, 0.75, soft + h0 * 0.25);
    float cold = smoothstep(0.1, -0.25, soft + h0 * 0.25);
    vec3 c = mix(v_c3.rgb, v_c1.rgb, hot);
    float band = (1.0 - hot) * (1.0 - cold);
    shine = 0.04;
    if (h0 < 0.0 && band > 0.3) { shine = 1.0; c = v_c2.rgb; }
    albedo = mix(c, vec3(0.86, 0.9, 0.95), cold);
    glow = vec3(0.0);
  } else if (type == 11) { // crystal: its facets change colour with the angle it is seen at
    float k = m0.a;
    float edge = clamp(m1.x * ${GLOW_SCALE}.0 / max(v_c4.w * 2.5, 1e-3), 0.0, 1.0);
    vec3 c = mix(v_c1.rgb, v_c2.rgb, k);
    vec3 film = 0.5 + 0.5 * cos(6.283 * (vec3(0.0, 0.33, 0.67) + k * 0.6 + (1.0 - max(nb.z, 0.0)) * 1.4));
    c = mix(c, c * film * 2.2, 0.55);
    albedo = mix(c, v_c3.rgb, edge * 0.6);
    shine = 1.0;
  } else if (type == 12) { // machine: light running along the trench round its middle
    float trench = smoothstep(0.045, 0.03, abs(l.y));
    float run = 0.5 + 0.5 * sin(atan(l.z, l.x) * 40.0 - time * 3.0);
    glow += v_c4.rgb * trench * (0.6 + 1.4 * run);
  } else if (type == 14) { // living: its glow comes and goes in slow waves
    glow *= 0.6 + 0.4 * sin(time * 1.3 + dot(l, vec3(4.0, 6.0, 3.0)));
  } else if (type == 15) { // storm: lightning flashing here and there
    vec3 cell;
    vec2 d = cells((l + offset) * 5.0, cell);
    float clock = time * v_c4.w * 3.0 + hash(cell) * 10.0;
    float flash = step(0.8, hash(cell + floor(clock) * 0.37)) * pow(1.0 - fract(clock), 3.0);
    glow = v_c4.rgb * flash * smoothstep(0.4, 0.0, d.x) * 1.8;
  }

  float lit = dot(nb, L);
  float day = clamp(lit, 0.0, 1.0) * smoothstep(-0.15, 0.1, soft);
  vec3 sun = vec3(1.0, 0.96, 0.9) * 2.4;

  // Shadow of the ring on the ground.
  float shade = 1.0;
  if (v_ring.w > 0.5) {
    float along = dot(L, axisNow);
    if (abs(along) > 1e-3) {
      float s = -dot(p, axisNow) / along;
      if (s > 0.0) {
        float rho = length(p + L * s);
        if (rho > v_ring.x && rho < v_ring.y) shade = 1.0 - v_ring.z * 0.75;
      }
    }
  }

  vec3 col = albedo * (sun * day * shade + vec3(0.012, 0.010, 0.014));
  vec3 halfway = normalize(L - rd);
  float sharpness = type == 11 ? 30.0 : 140.0;
  col += sun * shine * pow(max(dot(nb, halfway), 0.0), sharpness) * day * shade * 0.45;
  float dayGlow = type == 1 ? 0.0 : type == 14 ? 0.04 : type == 12 ? 0.1 : 0.35;
  col += glow * u_calm * (dayGlow + (1.0 - dayGlow) * smoothstep(0.3, -0.2, soft));

  // Aurora round both poles, seen on the night side.
  if (v_fx.x > 0.0 && abs(l.y) > 0.7) {
    float a = atan(l.z, l.x);
    float wave = fbm(vec3(cos(a) * 3.0, sin(a) * 3.0, time * 0.3 + sign(l.y) * 4.0) + offset, 2.0);
    float band = exp(-pow((abs(l.y) - 0.86 - 0.04 * wave) / 0.035, 2.0));
    float curtain = 0.55 + 0.45 * sin(a * 18.0 + wave * 6.0 + time * 0.8);
    vec3 tint = fract(v_seed.x * 13.1) > 0.6 ? vec3(0.85, 0.25, 1.0)
              : fract(v_seed.x * 13.1) > 0.3 ? vec3(1.0, 0.3, 0.35) : vec3(0.15, 1.0, 0.45);
    col += tint * band * curtain * v_fx.x * u_calm * (0.2 + 0.8 * smoothstep(0.2, -0.3, soft));
  }

  // Clouds, drifting a little faster than the ground.
  if (v_c2.w > 0.0 && !smooth_) {
    float cover = texture(u_map1, mapAt(l, time * 0.02 / 6.2831853)).y;
    float cloudLit = smoothstep(-0.1, 0.4, soft) * shade;
    col = mix(col, vec3(0.9) * sun * cloudLit * 0.42 + vec3(0.01), cover * 0.9);
  }

  // Air seen edge on.
  float rim = pow(1.0 - max(n.z, 0.0), 2.6) * v_atm.w;
  col += v_atm.rgb * rim * smoothstep(-0.35, 0.45, soft) * 1.6;

  // A little shadow toward the edge, as on a real sphere: the ground there is seen slanting.
  col *= mix(0.4, 1.0, sqrt(max(n.z, 0.0)));

  col = vec3(1.0) - exp(-col * 1.2);
  color = vec4(pow(col, vec3(1.0 / 2.2)), 1.0);
}`;

const HALO_FRAGMENT = `#version 300 es
precision highp float;
${FLAT_INPUTS}
out vec4 color;
void main() {
  float miss = length(v_world.xy);
  if (miss < 1.0 || v_atm.w <= 0.0) discard;
  float x = (miss - 1.0) / 0.06;
  if (x > 1.0) discard;
  gl_FragDepth = 0.5;
  float lit = smoothstep(-0.45, 0.55, dot(normalize(vec3(v_world.xy, 0.0)), normalize(v_light.xyz)));
  float glow = exp(-x * 4.0) * (1.0 - x) * v_atm.w * lit * 0.55;
  vec3 col = pow(vec3(1.0) - exp(-v_atm.rgb * glow * 1.5), vec3(1.0 / 2.2));
  color = vec4(col, max(col.r, max(col.g, col.b)));
}`;

// The ring lies square to the axis, as the planet really stands: it opens and closes as the camera
// turns, and is seen edge on from the plane of the orbit.
const RING_VERTEX = `#version 300 es
${INSTANCE_INPUTS}
out vec3 v_world;
flat out vec4 v_seed, v_c1, v_c2, v_c3, v_atm, v_ring, v_ringc, v_c4, v_fx, v_cell, v_light, v_axis, v_map;
void main() {
  v_seed = i_seed; v_c1 = i_c1; v_c2 = i_c2; v_c3 = i_c3; v_atm = i_atm; v_ring = i_ring;
  v_ringc = i_ringc; v_c4 = i_c4; v_fx = i_fx; v_cell = i_cell; v_light = i_light; v_axis = i_axis; v_map = i_map;
  if (i_ring.w < 0.5) { gl_Position = vec4(2.0, 2.0, 2.0, 1.0); v_world = vec3(0.0); return; }
  vec3 axis = normalize(i_axis.xyz);
  vec3 u = normalize(cross(axis, abs(axis.z) < 0.999 ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0)));
  vec3 w = cross(axis, u);
  v_world = (u * a_corner.x + w * a_corner.y) * i_ring.y;
  gl_Position = vec4(i_center.xy + v_world.xy / i_cell.z * i_center.zw, -0.4 * v_world.z, 1.0);
}`;

const RING_FRAGMENT = `#version 300 es
precision highp float;
${FLAT_INPUTS}
out vec4 color;
${NOISE}
void main() {
  float rho = length(v_world);
  if (rho < v_ring.x || rho > v_ring.y) discard;
  float k = (rho - v_ring.x) / (v_ring.y - v_ring.x);
  float s = v_seed.x * 40.0;
  float bands = noise(vec3(rho * 9.0 + s, 0.0, 0.0)) * 0.6 + noise(vec3(rho * 42.0 + s, 1.0, 0.0)) * 0.3
              + noise(vec3(rho * 160.0 + s, 2.0, 0.0)) * 0.25;
  float gap = smoothstep(0.015, 0.045, abs(k - (0.3 + 0.45 * fract(s * 1.37))));
  if (fract(s * 0.77) > 0.4) gap *= smoothstep(0.004, 0.02, abs(k - fract(s * 2.71)));
  if (fract(s * 0.53) > 0.6) gap *= 0.55 + 0.45 * step(0.5, k);
  int style = int(v_fx.w + 0.5);
  if (style == 3) gap *= smoothstep(0.3, 0.45, fract(rho * 26.0 + s)) * smoothstep(0.95, 0.8, fract(rho * 26.0 + s));
  float alpha = v_ring.z * clamp(bands, 0.0, 1.0) * gap * smoothstep(0.0, 0.06, k) * smoothstep(1.0, 0.9, k);

  // Shadow of the planet on the ring.
  vec3 L = normalize(v_light.xyz);
  float b = dot(v_world, L);
  float h = b * b - (dot(v_world, v_world) - 1.0);
  float shade = (h > 0.0 && -b - sqrt(h) > 0.0) ? 0.08 : 1.0;

  float face = abs(dot(normalize(v_axis.xyz), L));
  vec3 tint = v_ringc.rgb;
  if (style == 1) tint *= 1.6 * (0.5 + 0.5 * cos(6.283 * (vec3(0.0, 0.33, 0.67) + k * 1.2 + v_seed.x)));
  vec3 col = tint * (0.35 + 1.6 * face) * shade * 1.8;
  if (style == 2) col = tint * (1.4 + 0.6 * noise(vec3(rho * 30.0 + s, 5.0, 0.0))) + col * 0.3;
  col = vec3(1.0) - exp(-col * 1.2);
  col = pow(col, vec3(1.0 / 2.2));
  color = vec4(col * alpha, alpha);
}`;

function compile(gl, kind, source) {
  const shader = gl.createShader(kind);
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader) || "a planet shader did not compile");
  return shader;
}

function program(gl, vertex, fragment) {
  const p = gl.createProgram();
  gl.attachShader(p, compile(gl, gl.VERTEX_SHADER, vertex));
  gl.attachShader(p, compile(gl, gl.FRAGMENT_SHADER, fragment));
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) || "a planet shader did not link");
  const at = (name) => gl.getUniformLocation(p, name);
  return { p, calm: at("u_calm"), sheet: at("u_sheet"), map0: at("u_map0"), map1: at("u_map1") };
}

// The floats of one planet: `rect` is the square it is drawn in, in clip space; `turn` its light and
// axis (planetFrame in atlas-scene.js); `map` where its map is.
function planetFloats(look, rect, radius, time, turn, map) {
  const ring = look.ring;
  const { light, axis, east } = turn;
  return [
    ...rect,
    look.seed, TYPES.indexOf(look.type), east[0], look.spin,
    ...look.c1, look.sea,
    ...look.c2, look.clouds,
    ...look.c3, look.bands,
    ...look.atmosphere, look.haze,
    ring ? ring.inner : 0, ring ? ring.outer : 0, ring ? ring.density : 0, ring ? 1 : 0,
    ...(ring ? ring.color : [0, 0, 0]), look.phase,
    ...look.c4, look.detail,
    look.aurora, look.hexagon, look.twoFaced, ring ? ring.style : 0,
    radius, time, extentOf(look), 0,
    ...light, east[1],
    ...axis, east[2],
    map.x, map.y, map.width, 0,
  ];
}

// Shelves of squares, the biggest first, in a sheet `width` wide: where each goes, and how high the
// shelves reach.
export function packSquares(sides, width) {
  const order = sides.map((side, index) => ({ side, index })).sort((a, b) => b.side - a.side);
  const cells = new Array(sides.length);
  let x = 0;
  let y = 0;
  let row = 0;
  for (const { side, index } of order) {
    if (x + side > width) {
      x = 0;
      y += row + GAP;
      row = 0;
    }
    cells[index] = { x, y, side };
    x += side + GAP;
    row = Math.max(row, side);
  }
  return { cells, height: y + row };
}

// The maps of one width, in one pair of textures, the one used longest ago given up when full.
class MapSheet {
  constructor(gl, width) {
    const [w, h] = MAP_SHEETS.get(width);
    this.width = width;
    this.size = [w, h];
    this.columns = Math.floor(w / (width + 2));
    this.rows = Math.floor(h / (width / 2));
    this.holders = new Array(this.columns * this.rows).fill(null);
    const texture = () => {
      const t = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, w, h);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      return t;
    };
    this.map0 = texture();
    this.map1 = texture();
    this.frame = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.frame);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, this.map0, 0);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT1, gl.TEXTURE_2D, this.map1, 0);
    gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error("the planet maps cannot be drawn into");
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  }

  // A place for the map of `entry`: a free one, else the one used longest ago, whose map is lost.
  take(entry) {
    let index = this.holders.indexOf(null);
    if (index < 0) {
      index = 0;
      for (let k = 1; k < this.holders.length; k += 1) if (this.holders[k].used < this.holders[index].used) index = k;
      this.holders[index].maps.delete(this.width);
    }
    this.holders[index] = entry;
    return { x: (index % this.columns) * (this.width + 2), y: Math.floor(index / this.columns) * (this.width / 2), width: this.width, index, rows: 0 };
  }
}

export class PlanetPainter {
  // `still`: the window asks for less motion; the planets then do not turn on themselves.
  constructor({ still = false } = {}) {
    this.still = still;
    this.entries = new Map();
    this.sheets = new Map();
    this.queue = [];
    this.finished = 0;
    this.drawn = new Map();
    this.sides = new Map();
    this.litAt = -Infinity;
    this.ok = false;
    try {
      this.setUp();
      this.ok = true;
    } catch (error) {
      console.warn(`atlas: planets stay in 2D: ${error.message ?? error}`);
    }
  }

  setUp() {
    this.canvas = document.createElement("canvas");
    this.canvas.width = SHEET_WIDTHS[0];
    this.canvas.height = SHEET_LOW;
    this.readBack = 0;
    this.bigSince = null;
    this.pending = null;
    this.image = null;
    this.shown = document.createElement("canvas");
    // Kept between frames: atlas.js copies the planets from it after they are lit.
    const gl = this.canvas.getContext("webgl2", { premultipliedAlpha: true, antialias: false, depth: true, preserveDrawingBuffer: true });
    if (!gl) throw new Error("WebGL2 is not available");
    this.gl = gl;
    this.canvas.addEventListener("webglcontextlost", () => {
      this.ok = false;
    });
    this.bake = program(gl, SQUARE_VERTEX, BAKE_FRAGMENT);
    this.light = program(gl, SQUARE_VERTEX, LIGHT_FRAGMENT);
    this.halo = program(gl, SQUARE_VERTEX, HALO_FRAGMENT);
    this.ring = program(gl, RING_VERTEX, RING_FRAGMENT);
    this.vao = gl.createVertexArray();
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    this.pixelBuffer = gl.createBuffer();
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, this.pixelBuffer);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, SHEET_WIDTH * SHEET_HEIGHT * 4, gl.STREAM_READ);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    this.instances = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    for (let k = 0; k < FLOATS_PER_PLANET / 4; k += 1) {
      gl.enableVertexAttribArray(1 + k);
      gl.vertexAttribPointer(1 + k, 4, gl.FLOAT, false, FLOATS_PER_PLANET * 4, k * 16);
      gl.vertexAttribDivisor(1 + k, 1);
    }
    gl.bindVertexArray(null);
  }

  sheet(width) {
    let sheet = this.sheets.get(width);
    if (!sheet) {
      sheet = new MapSheet(this.gl, width);
      this.sheets.set(width, sheet);
    }
    return sheet;
  }

  // Lights the planets of `planets` for this frame, each `{ key, look, radius }` (`radius` in device
  // pixels; `turnOf(planet)` gives its light and axis, asked only when it is lit again), and gives
  // back where each one is: key → `{ canvas, x, y, side, extent }`. A planet whose map is not made
  // yet is left out, the atlas draws it in 2D meanwhile.
  frame(planets, time, now, turnOf) {
    if (!this.ok) return new Map();
    this.collect();
    this.work();
    if (this.pending) return this.drawn;
    if (!this.still && now - this.litAt < LIGHT_EVERY_MS && this.stillFits(planets)) return this.drawn;
    const ready = [];
    for (const planet of planets) {
      const map = this.mapFor(planet, now);
      if (map) ready.push({ planet, map });
    }
    const wanted = ready.map(({ planet }) => Math.max(3, Math.min(CELL_MAX, Math.ceil(planet.radius * 2 * extentOf(planet.look)))));
    const kept = ready.every(({ planet, map }, index) => {
      const side = this.sides.get(planet.key);
      return side && side.map === map && wanted[index] >= side.wanted * SIDE_KEPT[0] && wanted[index] <= side.wanted * SIDE_KEPT[1];
    });
    const due = !kept || (!this.still && now - this.litAt >= LIGHT_EVERY_MS);
    if (!due) return this.drawn;
    this.litAt = now;
    this.finishedAtLight = this.finished;
    if (ready.length === 0) {
      this.drawn = new Map();
      this.sides = new Map();
      return this.drawn;
    }
    const drawn = new Map();
    const placed = new Map();
    let sides = wanted;
    const area = sides.reduce((sum, side) => sum + (side + GAP) * (side + GAP), 0);
    const biggest = Math.max(...sides);
    const across = SHEET_WIDTHS.find((width) => width >= biggest && width * width >= area * 2) ?? SHEET_WIDTH;
    let packed = packSquares(sides, across);
    for (let tries = 0; packed.height > SHEET_HEIGHT && tries < 4; tries += 1) {
      const k = Math.sqrt(SHEET_HEIGHT / packed.height) * 0.97;
      sides = sides.map((side) => Math.max(3, Math.floor(side * k)));
      packed = packSquares(sides, across);
    }
    this.fit(across, packed.height, now);
    const shown = ready.filter((_, index) => packed.cells[index].y + packed.cells[index].side <= this.canvas.height);
    const cells = packed.cells.filter((cell) => cell.y + cell.side <= this.canvas.height);
    const tall = Math.min(this.canvas.height, packed.height);
    this.paint(shown, cells, tall, this.still ? 0 : time, turnOf);
    shown.forEach(({ planet, map }, index) => {
      drawn.set(planet.key, { canvas: this.shown, ...cells[index], extent: extentOf(planet.look) });
      placed.set(planet.key, { wanted: wanted[ready.indexOf(shown[index])], map });
    });
    this.askBack(this.canvas.width, tall, drawn, placed);
    return this.drawn;
  }

  // Asks the GPU for the `width` × `tall` pixels just lit, into a buffer, with a fence: nothing waits.
  askBack(width, tall, drawn, placed) {
    const gl = this.gl;
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, this.pixelBuffer);
    gl.readPixels(0, 0, width, tall, gl.RGBA, gl.UNSIGNED_BYTE, 0);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    const sync = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    gl.flush();
    this.pending = { sync, width, tall, drawn, placed };
    this.readBack += width * tall * 4;
  }

  // Once the GPU is done with the pixels asked: copies them into the 2D canvas atlas.js draws from,
  // and what was lit takes the place of what was shown.
  collect() {
    const pending = this.pending;
    if (!pending) return;
    const gl = this.gl;
    if (gl.getSyncParameter(pending.sync, gl.SYNC_STATUS) !== gl.SIGNALED) return;
    gl.deleteSync(pending.sync);
    this.pending = null;
    const { width, tall } = pending;
    const length = width * tall * 4;
    if (!this.image || this.image.width !== width || this.image.height !== tall) {
      this.image = new ImageData(new Uint8ClampedArray(length), width, tall);
    }
    const data = this.image.data;
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, this.pixelBuffer);
    gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, data, 0, length);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    // WebGL gives colours multiplied by their alpha; a 2D canvas takes them as they are.
    for (let i = 3; i < length; i += 4) {
      const a = data[i];
      if (a !== 0 && a !== 255) {
        const k = 255 / a;
        data[i - 3] *= k;
        data[i - 2] *= k;
        data[i - 1] *= k;
      }
    }
    if (this.shown.width !== width || this.shown.height !== tall) {
      this.shown.width = width;
      this.shown.height = tall;
    }
    this.shown.getContext("2d").putImageData(this.image, 0, 0);
    this.drawn = pending.drawn;
    this.sides = pending.placed;
  }

  // Whether what was lit last still does for `planets`: each placed, at about the size it needs, and
  // no better map made since.
  stillFits(planets) {
    if (this.finished !== this.finishedAtLight) return false;
    for (const planet of planets) {
      const side = this.sides.get(planet.key);
      if (!side) return false;
      const wanted = planet.radius * 2 * extentOf(planet.look);
      if (wanted < side.wanted * SIDE_KEPT[0] || wanted > side.wanted * SIDE_KEPT[1]) return false;
    }
    return true;
  }

  // Sizes the canvas for `width` × `height` pixels of squares: grown at once, made smaller only once
  // it was too big for SHRINK_AFTER_MS (resizing drops what the canvas holds and costs).
  fit(width, height, now) {
    const tall = Math.max(SHEET_LOW, Math.min(SHEET_HEIGHT, 2 ** Math.ceil(Math.log2(Math.max(1, height)))));
    const canvas = this.canvas;
    const small = width < canvas.width || tall < canvas.height;
    if (width > canvas.width || tall > canvas.height) {
      canvas.width = Math.max(width, canvas.width);
      canvas.height = Math.max(tall, canvas.height);
      this.bigSince = null;
    } else if (small) {
      this.bigSince ??= now;
      if (now - this.bigSince >= SHRINK_AFTER_MS) {
        canvas.width = width;
        canvas.height = tall;
        this.bigSince = null;
      }
    } else {
      this.bigSince = null;
    }
  }

  // The map to light `planet` from now: the one of the width it needs, else the nearest made, while
  // the right one is made. Null before its first map.
  mapFor(planet, now) {
    let entry = this.entries.get(planet.key);
    if (!entry) {
      entry = { key: planet.key, look: planet.look, maps: new Map(), used: now };
      this.entries.set(planet.key, entry);
    }
    entry.used = now;
    const want = mapWidthFor(planet.radius);
    if (entry.want === want && entry.seen === this.finished && entry.chosen && entry.maps.get(entry.chosen.width) === entry.chosen) return entry.chosen;
    entry.want = want;
    entry.seen = this.finished;
    entry.chosen = this.choose(entry, want);
    return entry.chosen;
  }

  choose(entry, want) {
    const made = [...entry.maps.values()].filter((map) => map.rows >= map.width / 2);
    if (!entry.maps.has(want)) this.ask(entry, want);
    if (made.length === 0 && want !== MAP_MIN && !entry.maps.has(MAP_MIN)) this.ask(entry, MAP_MIN, true);
    if (made.length === 0) return null;
    const exact = made.find((map) => map.width === want);
    if (exact) return exact;
    const below = made.filter((map) => map.width < want).sort((a, b) => b.width - a.width)[0];
    return below ?? made.sort((a, b) => a.width - b.width)[0];
  }

  ask(entry, width, first = false) {
    const map = this.sheet(width).take(entry);
    entry.maps.set(width, map);
    const job = { entry, map };
    if (first) this.queue.unshift(job);
    else this.queue.push(job);
  }

  // Works out maps waiting, BAKE_TEXELS at most this frame, a big one in bands of rows.
  work() {
    let budget = BAKE_TEXELS;
    const bands = new Map();
    while (this.queue.length > 0 && budget > 0) {
      const job = this.queue[0];
      const { entry, map } = job;
      const height = map.width / 2;
      if (entry.maps.get(map.width) !== map) {
        this.queue.shift();
        continue;
      }
      const rows = Math.max(1, Math.min(height - map.rows, Math.floor(budget / (map.width + 2))));
      if (rows <= 0) break;
      const list = bands.get(map.width) ?? [];
      list.push({ entry, map, from: map.rows, rows });
      bands.set(map.width, list);
      budget -= rows * (map.width + 2);
      map.rows += rows;
      if (map.rows >= height) {
        this.queue.shift();
        this.finished += 1;
      } else break;
    }
    for (const [width, list] of bands) this.bakeBands(this.sheet(width), list);
  }

  bakeBands(sheet, list) {
    const gl = this.gl;
    const [w, h] = sheet.size;
    const data = new Float32Array(list.length * FLOATS_PER_PLANET);
    const none = { light: [0, 0, 1], axis: [0, 1, 0], east: [1, 0, 0] };
    list.forEach(({ entry, map, from, rows }, index) => {
      const x0 = map.x;
      const y0 = map.y + from;
      const across = map.width + 2;
      const rect = [((x0 + across / 2) / w) * 2 - 1, ((y0 + rows / 2) / h) * 2 - 1, across / w, rows / h];
      data.set(planetFloats(entry.look, rect, map.width / 4, 0, none, map), index * FLOATS_PER_PLANET);
    });
    gl.bindFramebuffer(gl.FRAMEBUFFER, sheet.frame);
    gl.viewport(0, 0, w, h);
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);
    gl.disable(gl.SCISSOR_TEST);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW);
    gl.useProgram(this.bake.p);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, list.length);
    gl.bindVertexArray(null);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  }

  // Lights `shown` into `cells` of the canvas: the planets by width of map, then rings and air.
  paint(shown, cells, tall, time, turnOf) {
    const gl = this.gl;
    const width = this.canvas.width;
    const height = this.canvas.height;
    const order = shown.map((item, index) => ({ ...item, cell: cells[index] })).sort((a, b) => a.map.width - b.map.width);
    const data = new Float32Array(order.length * FLOATS_PER_PLANET);
    order.forEach(({ planet, map, cell }, index) => {
      // Rows counted from the bottom and the square upside down: read back, rows come top down.
      const rect = [((cell.x + cell.side / 2) / width) * 2 - 1, ((cell.y + cell.side / 2) / height) * 2 - 1, cell.side / width, -cell.side / height];
      const radius = cell.side / 2 / extentOf(planet.look);
      data.set(planetFloats(planet.look, rect, radius, time, turnOf(planet), map), index * FLOATS_PER_PLANET);
    });
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, width, height);
    gl.enable(gl.SCISSOR_TEST);
    gl.scissor(0, 0, width, Math.min(height, tall + 1));
    gl.clearColor(0, 0, 0, 0);
    gl.clearDepth(1);
    gl.depthMask(true);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.disable(gl.SCISSOR_TEST);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.disable(gl.BLEND);
    gl.useProgram(this.light.p);
    gl.uniform1f(this.light.calm, CALM);
    gl.uniform1i(this.light.map0, 0);
    gl.uniform1i(this.light.map1, 1);
    let start = 0;
    while (start < order.length) {
      const mapWidth = order[start].map.width;
      let end = start;
      while (end < order.length && order[end].map.width === mapWidth) end += 1;
      const sheet = this.sheet(mapWidth);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, sheet.map0);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, sheet.map1);
      gl.uniform2f(this.light.sheet, sheet.size[0], sheet.size[1]);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, end - start);
      start = end;
      if (start < order.length) {
        // The next width of maps reads further on in the same buffer.
        for (let k = 0; k < FLOATS_PER_PLANET / 4; k += 1) gl.vertexAttribPointer(1 + k, 4, gl.FLOAT, false, FLOATS_PER_PLANET * 4, start * FLOATS_PER_PLANET * 4 + k * 16);
      }
    }
    for (let k = 0; k < FLOATS_PER_PLANET / 4; k += 1) gl.vertexAttribPointer(1 + k, 4, gl.FLOAT, false, FLOATS_PER_PLANET * 4, k * 16);
    gl.depthMask(false);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.useProgram(this.ring.p);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, order.length);
    gl.useProgram(this.halo.p);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, order.length);
    gl.depthMask(true);
    gl.bindVertexArray(null);
  }
}
