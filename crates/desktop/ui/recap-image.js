// Draws the recap (recap-board.js) on a canvas, to be posted: always in the colors of kindric
// (ink: black and white, red for what stands out), whatever the theme. Square and flat.

import { THEMES } from "./themes.js";

export const WIDTH = 1080;
export const HEIGHT = 1350;

const MARGIN = 64;
const INNER = WIDTH - 2 * MARGIN;
const FONT = '"JetBrains Mono"';
const COLORS = { ...THEMES.ink, night: "#000000", red: "#ff2a2a", bar: "#8a8a8a", empty: "#141414" };
// From a dark grey to white.
const HEAT = [[47, 47, 47], [110, 110, 110], [190, 190, 190], [255, 255, 255]];

const BARS = { top: 444, height: 96 };
const MAP_TOP = 556;
const NUMBERS = { columns: [MARGIN, 316, 554, 792], rows: [1000, 1086, 1172] };
const BAND = { top: 1254, height: 62 };
// The width the big number may take, left of the pace.
const HERO_WIDTH = 690;

function heat(strength) {
  const at = Math.min(strength, 0.9999) * (HEAT.length - 1);
  const step = Math.floor(at);
  const mixed = HEAT[step].map((from, channel) => Math.round(from + (HEAT[step + 1][channel] - from) * (at - step)));
  return `rgb(${mixed.join(" ")})`;
}

function dayText(seconds) {
  return new Date(seconds * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric" });
}

class Painter {
  constructor(context) {
    this.context = context;
  }

  text(words, x, y, { size, color, bold = false, align = "left" }) {
    this.context.font = `${bold ? 700 : 400} ${size}px ${FONT}`;
    this.context.textAlign = align;
    this.context.fillStyle = color;
    this.context.fillText(words, x, y);
  }

  box(x, y, width, height, color) {
    this.context.fillStyle = color;
    this.context.fillRect(x, y, width, height);
  }

  background(recap) {
    this.context.fillStyle = COLORS.night;
    this.context.fillRect(0, 0, WIDTH, HEIGHT);
    this.text("~ $", MARGIN, 78, { size: 30, bold: true, color: COLORS.red });
    this.text("kindric", MARGIN + 72, 78, { size: 30, bold: true, color: COLORS.text });
    this.text(`${dayText(recap.from)} to ${dayText(recap.to)}`, WIDTH - MARGIN, 78, { size: 26, align: "right", color: COLORS.muted });
  }

  // The big number, letter by letter: closer to each other than the font puts them. A red line
  // runs just under it.
  hero(words) {
    let size = 290;
    const advance = () => size * 0.53;
    while (advance() * words.length > HERO_WIDTH) size -= 10;
    [...words].forEach((letter, at) => this.text(letter, MARGIN - 14 + at * advance(), 330, { size, bold: true, color: COLORS["text-strong"] }));
    this.box(MARGIN, 344, advance() * words.length - 14, 4, COLORS.red);
  }

  pace(recap) {
    this.text(recap.perMinute, WIDTH - MARGIN, 240, { size: 74, bold: true, align: "right", color: COLORS["text-strong"] });
    this.text("every minute,", WIDTH - MARGIN, 276, { size: 21, align: "right", color: COLORS.muted });
    this.text("day and night", WIDTH - MARGIN, 304, { size: 21, align: "right", color: COLORS.muted });
  }

  // A column per day, the best one white, its words on the side with room.
  bars(recap, column) {
    const most = Math.max(1, ...recap.perDay);
    recap.perDay.forEach((tokens, day) => {
      if (tokens === 0) return;
      const height = Math.max(3, (tokens / most) * BARS.height);
      const best = day === recap.best?.day;
      this.box(MARGIN + day * column + 2, BARS.top + BARS.height - height, column - 4, height, best ? COLORS["text-strong"] : COLORS.bar);
    });
    if (!recap.best) return;
    const words = `${recap.best.tokens} on the best day`;
    const left = recap.best.day >= recap.perDay.length / 2;
    const x = MARGIN + (recap.best.day + (left ? 0 : 1)) * column + (left ? -8 : 8);
    this.context.font = `400 21px ${FONT}`;
    const width = this.context.measureText(words).width;
    // Over the bars it crosses, its own ground keeps it readable.
    this.box(left ? x - width - 6 : x - 6, BARS.top - 6, width + 12, 28, "rgb(0 0 0 / 80%)");
    this.text(words, x, BARS.top + 15, { size: 21, align: left ? "right" : "left", color: COLORS["text-strong"] });
  }

  // A column per day, a square per two hours.
  map(recap, column) {
    const squares = recap.squares.flatMap((day, x) => day.map((tokens, y) => ({ tokens, x: MARGIN + x * column + 1.5, y: MAP_TOP + y * column + 1.5 })));
    const side = column - 3;
    for (const square of squares) {
      const color = square.tokens > 0 ? heat(Math.sqrt(square.tokens / recap.most)) : COLORS.empty;
      this.box(square.x, square.y, side, side, color);
    }
  }

  numbers(recap) {
    recap.numbers.forEach(({ value, label, hot }, at) => {
      const x = NUMBERS.columns[at % NUMBERS.columns.length];
      const y = NUMBERS.rows[Math.floor(at / NUMBERS.columns.length)];
      this.text(value, x, y, { size: 46, bold: true, color: hot ? COLORS.red : COLORS["text-strong"] });
      this.text(label, x, y + 28, { size: 21, color: COLORS.muted });
    });
  }

  band(words) {
    this.box(MARGIN, BAND.top, INNER, BAND.height, COLORS.red);
    this.text(words, WIDTH / 2, BAND.top + 41, { size: 28, bold: true, align: "center", color: COLORS["on-accent"] });
  }
}

// The fonts must be there before the canvas writes with them.
export async function drawRecap(canvas, recap) {
  await Promise.all([document.fonts.load(`400 21px ${FONT}`), document.fonts.load(`700 46px ${FONT}`)]);
  canvas.width = WIDTH;
  canvas.height = HEIGHT;
  const painter = new Painter(canvas.getContext("2d"));
  const column = INNER / recap.perDay.length;
  painter.background(recap);
  painter.hero(recap.tokens);
  painter.pace(recap);
  painter.text(`tokens in ${recap.perDay.length} days`, MARGIN, 386, { size: 42, bold: true, color: COLORS.text });
  painter.text(`${recap.fresh} new, the rest read again from the cache`, MARGIN, 418, { size: 21, color: COLORS.muted });
  painter.bars(recap, column);
  painter.map(recap, column);
  painter.numbers(recap);
  if (recap.novels) painter.band(recap.novels);
}

// The bytes of the image on `canvas`.
export async function pngOf(canvas) {
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!blob) throw new Error("the image could not be made");
  return new Uint8Array(await blob.arrayBuffer());
}
