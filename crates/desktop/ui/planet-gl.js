// The planets of the memory atlas in real 3D (decisions 705, 713-715), light on the machine. One
// WebGL2 canvas, kept out of the page, paints them in a few draw calls. A far planet is painted once,
// in a batch, copied into a canvas of its own and a few pixels of it into a shared sheet. The near
// ones, LIVE_AT_ONCE at most, are painted again together LIVE_EVERY_MS apart at most, and atlas.js
// draws them straight from the WebGL canvas: reading WebGL back is what costs. Without WebGL2, `ok`
// stays false and the atlas keeps its 2D planets.

import { TYPES } from "./planet-look.js";

// The side of a far planet's image, in pixels.
const SPRITE_SIZE = 64;
// The side of the copy drawn for planets a few pixels wide.
const SMALL_SIZE = 16;
// A near planet's image never grows past this side, in pixels.
const LIVE_MAX = 512;
const LIVE_AT_ONCE = 6;
// A near planet is painted again at most this often: it turns slowly.
const LIVE_EVERY_MS = 66;
const SPRITES_AT_ONCE = 24;
// Far planets wait to be painted together, a few at least, unless one waited this long.
const SPRITES_AT_LEAST = 8;
const SPRITES_WAIT_MS = 250;
// The small copies share sheets of this side, so drawing hundreds of them reads few images.
const SMALL_SHEET = 1024;
// How much of their glow, lightning and aurora the planets keep (decision 714: light to the eye).
const CALM = 0.5;
const SHEET_WIDTH = 1024;
// The WebGL canvas: near planets in a band at the top (two rows of LIVE_MAX), far ones below.
const LIVE_REGION = 1040;
const SPRITE_REGION = 136;
const GAP = 2;
// The sun stands to the right, a little up and toward the viewer: atlas.js turns the image to it.
const LIGHT = (() => {
  const v = [0.85, 0.15, 0.5];
  const l = Math.hypot(...v);
  return v.map((c) => c / l);
})();
const FLOATS_PER_PLANET = 44;

// How far past its radius a planet's image reaches: its ring, or its air.
export function extentOf(look) {
  return look.ring ? look.ring.outer * 1.02 : 1.08;
}

const INSTANCE_INPUTS = `
layout(location = 0) in vec2 a_corner;
layout(location = 1) in vec4 i_center;   // the cell: centre and half size, in clip space
layout(location = 2) in vec4 i_seed;     // seed, type, tilt, spin
layout(location = 3) in vec4 i_c1;       // colour, sea level
layout(location = 4) in vec4 i_c2;       // colour, clouds
layout(location = 5) in vec4 i_c3;       // colour, bands
layout(location = 6) in vec4 i_atm;      // colour, haze
layout(location = 7) in vec4 i_ring;     // inner, outer, density, has ring
layout(location = 8) in vec4 i_ringc;    // colour, phase
layout(location = 9) in vec4 i_c4;       // colour, detail
layout(location = 10) in vec4 i_fx;      // aurora, polar hexagon, two faced, ring style
layout(location = 11) in vec4 i_cell;    // radius in pixels, time, extent
`;

const SPHERE_VERTEX = `#version 300 es
${INSTANCE_INPUTS}
out vec3 v_world;
flat out vec4 v_center, v_seed, v_c1, v_c2, v_c3, v_atm, v_ring, v_ringc, v_c4, v_fx;
flat out float v_px, v_time;
void main() {
  v_world = vec3(a_corner * i_cell.z, 0.0);
  gl_Position = vec4(i_center.xy + a_corner * i_center.zw, 0.0, 1.0);
  v_center = vec4(0.0, 0.0, 0.0, 1.0);
  v_seed = i_seed; v_c1 = i_c1; v_c2 = i_c2; v_c3 = i_c3;
  v_atm = i_atm; v_ring = i_ring; v_ringc = i_ringc; v_c4 = i_c4; v_fx = i_fx;
  v_px = i_cell.x;
  v_time = i_cell.y;
}`;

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

const ROTATIONS = `
mat3 rotY(float a) { float c = cos(a), s = sin(a); return mat3(c, 0, -s, 0, 1, 0, s, 0, c); }
mat3 rotZ(float a) { float c = cos(a), s = sin(a); return mat3(c, s, 0, -s, c, 0, 0, 0, 1); }
mat3 rotX(float a) { float c = cos(a), s = sin(a); return mat3(1, 0, 0, 0, c, s, 0, -s, c); }
// The spin axis leans two ways: sideways by the tilt, toward or away from the viewer by the seed.
float leanOf(float seed) {
  float k = fract(seed * 91.7) * 2.0 - 1.0;
  return sign(k) * (0.3 + 0.35 * abs(k));
}
vec3 axisOf(float tilt, float seed) { return rotZ(tilt) * rotX(leanOf(seed)) * vec3(0, 1, 0); }
`;

const PLANET_FRAGMENT = `#version 300 es
precision highp float;
in vec3 v_world;
flat in vec4 v_center, v_seed, v_c1, v_c2, v_c3, v_atm, v_ring, v_ringc, v_c4, v_fx;
flat in float v_px, v_time;
uniform vec3 u_light;
uniform float u_calm;
out vec4 color;
float u_time;
${NOISE}
${ROTATIONS}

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
    float run = 0.5 + 0.5 * sin(atan(l.z, l.x) * 40.0 - u_time * 3.0);
    glow = v_c4.rgb * (line * 0.9 + window * 0.7 + (1.0 - sharp) * 0.18 + trench * (0.6 + 1.4 * run));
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
    float pulse = 0.6 + 0.4 * sin(u_time * 1.3 + fbm(q * 2.0, 3.0) * 6.0);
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
    glow = v_c4.rgb * flash * (smoothstep(0.4, 0.0, d.x) * 1.8 + bolt * smoothstep(0.35, 0.05, d.x) * 3.0);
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
  vec3 c = v_center.xyz;
  float r = v_center.w;
  u_time = v_time;
  vec3 rd = vec3(0.0, 0.0, -1.0);
  vec3 eye = vec3(v_world.xy, 4.0);
  vec3 oc = eye - c;
  float b = dot(oc, rd);
  float h = b * b - (dot(oc, oc) - r * r);
  if (h < 0.0) discard;
  float t = -b - sqrt(h);
  vec3 p = eye + rd * t;
  vec3 n = (p - c) / r;
  gl_FragDepth = 0.5 - 0.2 * p.z;

  int type = int(v_seed.y + 0.5);
  float tilt = v_seed.z;
  float turn = v_ringc.w + u_time * v_seed.w;
  mat3 toLocal = rotY(-turn) * rotX(-leanOf(v_seed.x)) * rotZ(-tilt);
  mat3 toWorld = transpose(toLocal);
  vec3 l = toLocal * n;
  octaves = clamp(2.5 + log2(max(v_px, 1.0) / 6.0), 2.0, 9.0);
  offset = vec3(v_seed.x * 53.1, v_seed.x * 31.7, v_seed.x * 17.3);

  // Relief: the slope of the ground tilts the normal; a crystal's facets each keep one normal.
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
  vec3 nb = toWorld * nl;

  float shine;
  vec3 glow;
  sunSide = dot(n, u_light);
  facing = max(dot(type == 11 ? nb : n, -rd), 0.0);
  vec3 albedo = albedoAt(l, type, h0, shine, glow);

  // A storm at the north pole, held in a six-sided wall.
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
  // One half coated dark, the other bright.
  if (v_fx.z > 0.5) {
    float half_ = smoothstep(-0.12, 0.12, l.x + 0.15 * fbm((l + offset) * 2.0, 4.0));
    albedo = mix(albedo, albedo * 0.16 + v_c3.rgb * 0.04, half_);
  }

  float lit = dot(nb, u_light);
  float soft = dot(n, u_light);
  float day = clamp(lit, 0.0, 1.0) * smoothstep(-0.15, 0.1, soft);
  vec3 sun = vec3(1.0, 0.96, 0.9) * 2.4;

  // Shadow of the ring on the ground.
  float shade = 1.0;
  if (v_ring.w > 0.5) {
    vec3 axis = axisOf(tilt, v_seed.x);
    float along = dot(u_light, axis);
    if (abs(along) > 1e-3) {
      float s = -dot(p - c, axis) / along;
      if (s > 0.0) {
        float rho = length(p + u_light * s - c) / r;
        if (rho > v_ring.x && rho < v_ring.y) shade = 1.0 - v_ring.z * 0.75;
      }
    }
  }

  vec3 col = albedo * (sun * day * shade + vec3(0.012, 0.010, 0.014));
  vec3 halfway = normalize(u_light - rd);
  float sharpness = type == 11 ? 30.0 : 140.0;
  col += sun * shine * pow(max(dot(nb, halfway), 0.0), sharpness) * day * shade * 0.45;
  float dayGlow = type == 1 ? 0.0 : type == 14 ? 0.04 : type == 12 ? 0.1 : 0.35;
  col += glow * u_calm * (dayGlow + (1.0 - dayGlow) * smoothstep(0.3, -0.2, soft));

  // Aurora round both poles, seen on the night side.
  if (v_fx.x > 0.0) {
    float a = atan(l.z, l.x);
    float wave = fbm(vec3(cos(a) * 3.0, sin(a) * 3.0, u_time * 0.3 + sign(l.y) * 4.0) + offset, 3.0);
    float band = exp(-pow((abs(l.y) - 0.86 - 0.04 * wave) / 0.035, 2.0));
    float curtain = 0.55 + 0.45 * sin(a * 18.0 + wave * 6.0 + u_time * 0.8);
    vec3 tint = fract(v_seed.x * 13.1) > 0.6 ? vec3(0.85, 0.25, 1.0)
              : fract(v_seed.x * 13.1) > 0.3 ? vec3(1.0, 0.3, 0.35) : vec3(0.15, 1.0, 0.45);
    col += tint * band * curtain * v_fx.x * u_calm * (0.2 + 0.8 * smoothstep(0.2, -0.3, soft));
  }

  // Clouds, drifting a little faster than the ground.
  if (v_c2.w > 0.0 && !smooth_) {
    vec3 lc = rotY(-u_time * 0.02) * l + offset * 1.7;
    float edgeOf = 0.62 - 0.16 * v_c2.w;
    float cover = smoothstep(edgeOf, edgeOf + 0.12, fbm(lc * vec3(2.5, 5.0, 2.5), octaves - 1.0) * 0.5 + 0.5);
    float cloudLit = smoothstep(-0.1, 0.4, soft) * shade;
    col = mix(col, vec3(0.9) * sun * cloudLit * 0.42 + vec3(0.01), cover * 0.9);
  }

  // Air seen edge on.
  float edge = 1.0 - max(dot(n, -rd), 0.0);
  float rim = pow(edge, 2.6) * v_atm.w;
  col += v_atm.rgb * rim * smoothstep(-0.35, 0.45, soft) * 1.6;

  col = vec3(1.0) - exp(-col * 1.2);
  color = vec4(pow(col, vec3(1.0 / 2.2)), 1.0);
}`;

const HALO_FRAGMENT = `#version 300 es
precision highp float;
in vec3 v_world;
flat in vec4 v_center, v_seed, v_c1, v_c2, v_c3, v_atm, v_ring, v_ringc;
flat in float v_px;
uniform vec3 u_light;
out vec4 color;
void main() {
  vec3 c = v_center.xyz;
  float r = v_center.w;
  float miss = length(v_world.xy - c.xy);
  if (miss < r || v_atm.w <= 0.0) discard;
  float x = (miss - r) / (r * 0.06);
  if (x > 1.0) discard;
  vec3 near = vec3(v_world.xy, 0.0);
  gl_FragDepth = 0.5;
  float lit = smoothstep(-0.45, 0.55, dot(normalize(near - c), u_light));
  float glow = exp(-x * 4.0) * (1.0 - x) * v_atm.w * lit * 0.55;
  vec3 col = pow(vec3(1.0) - exp(-v_atm.rgb * glow * 1.5), vec3(1.0 / 2.2));
  color = vec4(col, max(col.r, max(col.g, col.b)));
}`;

const RING_VERTEX = `#version 300 es
${INSTANCE_INPUTS}
${ROTATIONS}
out vec3 v_world;
flat out vec4 v_center, v_seed, v_ring, v_ringc, v_fx;
void main() {
  v_center = vec4(0.0, 0.0, 0.0, 1.0); v_seed = i_seed; v_ring = i_ring; v_ringc = i_ringc; v_fx = i_fx;
  if (i_ring.w < 0.5) { gl_Position = vec4(2.0, 2.0, 2.0, 1.0); v_world = vec3(0.0); return; }
  vec3 axis = axisOf(i_seed.z, i_seed.x);
  vec3 u = normalize(cross(axis, vec3(0.0, 0.0, 1.0)));
  vec3 w = cross(axis, u);
  v_world = (u * a_corner.x + w * a_corner.y) * i_ring.y;
  gl_Position = vec4(i_center.xy + v_world.xy / i_cell.z * i_center.zw, -0.4 * v_world.z, 1.0);
}`;

const RING_FRAGMENT = `#version 300 es
precision highp float;
in vec3 v_world;
flat in vec4 v_center, v_seed, v_ring, v_ringc, v_fx;
uniform vec3 u_light;
out vec4 color;
${NOISE}
${ROTATIONS}
void main() {
  vec3 c = v_center.xyz;
  float r = v_center.w;
  float rho = length(v_world - c) / r;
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
  vec3 oc = v_world - c;
  float b = dot(oc, u_light);
  float h = b * b - (dot(oc, oc) - r * r);
  float shade = (h > 0.0 && -b - sqrt(h) > 0.0) ? 0.08 : 1.0;

  vec3 axis = axisOf(v_seed.z, v_seed.x);
  float face = abs(dot(axis, u_light));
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
  return { p, light: gl.getUniformLocation(p, "u_light"), calm: gl.getUniformLocation(p, "u_calm") };
}

// The floats of one planet painted into a cell (x, y, side, in pixels of a sheet of width × height).
function planetFloats(look, cell, width, height, time) {
  const ring = look.ring;
  const extent = extentOf(look);
  return [
    ((cell.x + cell.side / 2) / width) * 2 - 1, 1 - ((cell.y + cell.side / 2) / height) * 2, cell.side / width, cell.side / height,
    look.seed, TYPES.indexOf(look.type), look.tilt, look.spin,
    ...look.c1, look.sea,
    ...look.c2, look.clouds,
    ...look.c3, look.bands,
    ...look.atmosphere, look.haze,
    ring ? ring.inner : 0, ring ? ring.outer : 0, ring ? ring.density : 0, ring ? 1 : 0,
    ...(ring ? ring.color : [0, 0, 0]), look.phase,
    ...look.c4, look.detail,
    look.aurora, look.hexagon, look.twoFaced, ring ? ring.style : 0,
    cell.side / 2 / extent, time, extent, 0,
  ];
}

// Shelves of cells, the biggest first, in a sheet SHEET_WIDTH wide.
function packCells(sides) {
  const order = sides.map((side, index) => ({ side, index })).sort((a, b) => b.side - a.side);
  const cells = new Array(sides.length);
  let x = 0;
  let y = 0;
  let row = 0;
  for (const { side, index } of order) {
    if (x + side > SHEET_WIDTH) {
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

export class PlanetPainter {
  // `still`: the window asks for less motion; near planets then do not turn.
  constructor({ still = false } = {}) {
    this.still = still;
    this.sprites = new Map();
    this.live = new Map();
    this.askedLive = new Map();
    this.liveKeys = "";
    this.liveAt = 0;
    this.askedSprites = new Map();
    this.spritesWaitSince = 0;
    this.smallSheets = [];
    this.smallCount = 0;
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
    this.canvas.width = SHEET_WIDTH;
    this.canvas.height = LIVE_REGION + SPRITE_REGION;
    // Kept between frames: atlas.js draws the near planets from it until they are painted again.
    const gl = this.canvas.getContext("webgl2", { premultipliedAlpha: true, antialias: false, depth: true, preserveDrawingBuffer: true });
    if (!gl) throw new Error("WebGL2 is not available");
    this.gl = gl;
    this.canvas.addEventListener("webglcontextlost", () => {
      this.ok = false;
    });
    this.planet = program(gl, SPHERE_VERTEX, PLANET_FRAGMENT);
    this.halo = program(gl, SPHERE_VERTEX, HALO_FRAGMENT);
    this.ring = program(gl, RING_VERTEX, RING_FRAGMENT);
    this.vao = gl.createVertexArray();
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    this.instances = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    for (let k = 0; k < FLOATS_PER_PLANET / 4; k += 1) {
      gl.enableVertexAttribArray(1 + k);
      gl.vertexAttribPointer(1 + k, 4, gl.FLOAT, false, FLOATS_PER_PLANET * 4, k * 16);
      gl.vertexAttribDivisor(1 + k, 1);
    }
    gl.bindVertexArray(null);
  }

  // The image of `planet` to draw now, or null while it is not painted yet: `{ canvas, x, y, side,
  // extent, small }`, the square of `canvas` at (x, y) holding it; `small`, the same for a copy of a
  // few pixels in a shared sheet. `pixels`: its radius on screen in device pixels; `live`: near
  // enough to be seen turning.
  image(planet, pixels, live, now) {
    if (!this.ok) return null;
    const key = planet.note.path;
    const look = planet.look3d;
    const sprite = this.sprites.get(key) ?? null;
    if (!live) {
      if (!sprite && !this.askedSprites.has(key)) {
        if (this.askedSprites.size === 0) this.spritesWaitSince = now;
        this.askedSprites.set(key, { key, look, live: false, side: SPRITE_SIZE });
      }
      return sprite;
    }
    const side = Math.max(SPRITE_SIZE, Math.min(LIVE_MAX, Math.ceil((pixels * 2 * extentOf(look)) / 32) * 32));
    this.askedLive.set(key, { key, look, live: true, side });
    if (!sprite && !this.askedSprites.has(key)) {
      if (this.askedSprites.size === 0) this.spritesWaitSince = now;
      this.askedSprites.set(key, { key, look, live: false, side: SPRITE_SIZE });
    }
    return this.live.get(key) ?? sprite;
  }

  // Paints what was asked during the frame, for the next one. Near planets are painted again
  // together, LIVE_EVERY_MS apart at most, straight into the top of the WebGL canvas that atlas.js
  // draws from: no copy. Far planets wait for a batch, painted below and copied once.
  flush(clock, now) {
    if (!this.ok) return;
    const asked = [...this.askedLive.values()].sort((a, b) => b.side - a.side).slice(0, LIVE_AT_ONCE);
    this.askedLive.clear();
    const keys = asked.map((job) => job.key).join("|");
    const changed = keys !== this.liveKeys || asked.some((job) => this.live.get(job.key)?.side !== job.side);
    if (asked.length === 0) {
      this.live.clear();
      this.liveKeys = "";
    } else if (changed || (!this.still && now - this.liveAt >= LIVE_EVERY_MS)) {
      const { cells } = packCells(asked.map((job) => job.side));
      this.paint(asked, cells, 0, LIVE_REGION, this.still ? 0 : clock);
      this.live = new Map(asked.map((job, index) => [job.key, { canvas: this.canvas, ...cells[index], extent: extentOf(job.look) }]));
      this.liveKeys = keys;
      this.liveAt = now;
    }
    const due = this.askedSprites.size >= SPRITES_AT_LEAST || (this.askedSprites.size > 0 && now - this.spritesWaitSince >= SPRITES_WAIT_MS);
    if (!due) return;
    const sprites = [...this.askedSprites.values()].slice(0, SPRITES_AT_ONCE);
    for (const job of sprites) this.askedSprites.delete(job.key);
    this.spritesWaitSince = now;
    const { cells, height } = packCells(sprites.map((job) => job.side));
    this.paint(sprites, cells, LIVE_REGION, SPRITE_REGION, 0);
    const copy = this.readBack(LIVE_REGION, height);
    sprites.forEach((job, index) => this.keep(job, cells[index], copy));
  }

  // Paints `jobs` into `cells`, in the band of the canvas from `top`, `tall` pixels high, and clears
  // that band only: the other one keeps what it holds.
  paint(jobs, cells, top, tall, clock) {
    const gl = this.gl;
    const width = this.canvas.width;
    const sheet = this.canvas.height;
    const placed = cells.map((cell) => ({ ...cell, y: cell.y + top }));
    const data = new Float32Array(jobs.length * FLOATS_PER_PLANET);
    jobs.forEach((job, index) => data.set(planetFloats(job.look, placed[index], width, sheet, job.live ? clock : 0), index * FLOATS_PER_PLANET));
    gl.viewport(0, 0, width, sheet);
    gl.enable(gl.SCISSOR_TEST);
    gl.scissor(0, sheet - top - tall, width, tall);
    gl.clearColor(0, 0, 0, 0);
    gl.clearDepth(1);
    gl.depthMask(true);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.disable(gl.BLEND);
    this.use(this.planet);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, jobs.length);
    gl.depthMask(false);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.use(this.ring);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, jobs.length);
    this.use(this.halo);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, jobs.length);
    gl.depthMask(true);
    gl.disable(gl.SCISSOR_TEST);
    gl.bindVertexArray(null);
  }

  // `height` pixels of the canvas from `top`, as a 2D canvas: reading WebGL back is what costs, so
  // once per batch.
  readBack(top, height) {
    if (!this.copy) this.copy = document.createElement("canvas");
    if (this.copy.width !== SHEET_WIDTH || this.copy.height < height) {
      this.copy.width = SHEET_WIDTH;
      this.copy.height = SPRITE_REGION;
    }
    const context = this.copy.getContext("2d");
    context.clearRect(0, 0, SHEET_WIDTH, height);
    context.drawImage(this.canvas, 0, top, SHEET_WIDTH, height, 0, 0, SHEET_WIDTH, height);
    return this.copy;
  }

  // Copies a painted far planet into a canvas of its own, and a few pixels of it into a small sheet.
  keep(job, cell, copy) {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = job.side;
    canvas.getContext("2d").drawImage(copy, cell.x, cell.y, cell.side, cell.side, 0, 0, job.side, job.side);
    const small = this.smallCell();
    small.canvas.getContext("2d").drawImage(canvas, small.x, small.y, small.side, small.side);
    this.sprites.set(job.key, { canvas, x: 0, y: 0, side: job.side, extent: extentOf(job.look), small });
  }

  use(prog) {
    const gl = this.gl;
    gl.useProgram(prog.p);
    if (prog.light) gl.uniform3fv(prog.light, LIGHT);
    if (prog.calm) gl.uniform1f(prog.calm, CALM);
  }

  // The next free cell of the small sheets, a new sheet once the last one is full.
  smallCell() {
    const perRow = SMALL_SHEET / SMALL_SIZE;
    const perSheet = perRow * perRow;
    const index = this.smallCount % perSheet;
    if (index === 0) {
      const sheet = document.createElement("canvas");
      sheet.width = sheet.height = SMALL_SHEET;
      this.smallSheets.push(sheet);
    }
    this.smallCount += 1;
    const canvas = this.smallSheets[this.smallSheets.length - 1];
    return { canvas, x: (index % perRow) * SMALL_SIZE, y: Math.floor(index / perRow) * SMALL_SIZE, side: SMALL_SIZE };
  }
}
