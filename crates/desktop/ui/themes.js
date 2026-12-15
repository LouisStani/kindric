// Themes: values for the color and corner variables of style.css, names without "--". Ink, black
// and white with a red accent, is the one style.css starts with; "custom" is ink with the colors
// of theme.json over it.

export const THEMES = {
  ink: {
    background: "#000000",
    surface: "#0a0a0a",
    raised: "#141414",
    line: "#2f2f2f",
    "line-strong": "#4a4a4a",
    text: "#ededed",
    "text-strong": "#ffffff",
    muted: "#bdbdbd",
    faint: "#5c5c5c",
    "faint-text": "#8a8a8a",
    terminal: "#0a0a0a",
    "terminal-text": "#ededed",
    selection: "#3a3a3a",
    active: "#ffffff",
    "on-active": "#000000",
    waiting: "#ff2a2a",
    working: "#ededed",
    done: "#c8c8c8",
    error: "#ff7a7a",
    "on-accent": "#000000",
    radius: "0px",
    "radius-pane": "0px",
  },
  paper: {
    background: "#f7efe4",
    surface: "#f0e5d6",
    raised: "#ece0cf",
    line: "#ddcbb3",
    "line-strong": "#c09a70",
    text: "#2b1a0e",
    "text-strong": "#1a0e06",
    muted: "#5c432c",
    faint: "#7d5c3c",
    "faint-text": "#7d5c3c",
    terminal: "#fbf6ee",
    "terminal-text": "#2b1a0e",
    selection: "#ead2b0",
    active: "#9a5418",
    "on-active": "#fff8ef",
    waiting: "#8f560b",
    working: "#2b1a0e",
    done: "#4f6f22",
    error: "#b03c25",
    "on-accent": "#fff8ef",
    radius: "8px",
    "radius-pane": "10px",
  },
  graphite: {
    background: "#121314",
    surface: "#1a1b1d",
    raised: "#222326",
    line: "#2e3034",
    "line-strong": "#4a4d52",
    text: "#e6e6e6",
    "text-strong": "#ffffff",
    muted: "#b4b7bc",
    faint: "#7c8087",
    "faint-text": "#898c92",
    terminal: "#161719",
    "terminal-text": "#e6e6e6",
    selection: "#3a3d42",
    active: "#3f6fb8",
    "on-active": "#ffffff",
    waiting: "#e5b84b",
    working: "#e6e6e6",
    done: "#8cc06a",
    error: "#e57260",
    "on-accent": "#121314",
    radius: "8px",
    "radius-pane": "10px",
  },
};

const ORDER = ["ink", "paper", "graphite", "custom"];

// Themes that changed name: a settings.json or a project kept from before still finds its theme.
const RENAMED = { ember: "ink" };

// The name of the theme saved as `name`, null for none.
export function themeNamed(name) {
  return name === null || name === undefined ? null : (RENAMED[name] ?? name);
}

// The colors of "custom": ink with those of theme.json over it. A theme.json written before
// faint-text existed keeps its faint for text too.
export function customColorsOf(colors) {
  const faintText = colors.faint && !colors["faint-text"] ? { "faint-text": colors.faint } : {};
  return { ...THEMES.ink, ...faintText, ...colors };
}

// Light themes tell the engine, so form controls and scroll bars follow.
const LIGHT = new Set(["paper"]);

export function applyTheme(name, colors) {
  const root = document.documentElement;
  for (const [color, value] of Object.entries(colors)) root.style.setProperty(`--${color}`, value);
  root.style.colorScheme = LIGHT.has(name) ? "light" : "dark";
}

// The theme after `current`; "custom" only when theme.json exists.
export function nextTheme(current, hasCustom) {
  const names = hasCustom ? ORDER : ORDER.slice(0, -1);
  return names[(names.indexOf(current) + 1) % names.length];
}

// The theme of a project after `current`, null standing for kindric's own, which comes last.
export function nextProjectTheme(current, hasCustom) {
  const names = [...(hasCustom ? ORDER : ORDER.slice(0, -1)), null];
  return names[(names.indexOf(current) + 1) % names.length];
}
