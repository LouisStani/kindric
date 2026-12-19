// What the blueprint editor (workflows-editor.js) computes on a blueprint, with no DOM: the fields
// each node gives, where each of its needs comes from, what an edge carries, a new node and its
// edges, the frame that shows them all. The rules mirror crates/flows/src/blueprint.rs and
// check.rs; the check itself stays there and comes back with each save.

import { scheduleText } from "./workflows-board.js";

// Fields every command, API request, Git and notification node gives (COMMAND_GIVES, API_GIVES,
// GIT_GIVES, NOTIFY_GIVES).
const FIXED_GIVES = { command: ["exit_code", "output"], api: ["status", "body"], git: ["commit", "branch", "pr_url", "error"], notify: ["error"] };
const SECRET_PREFIX = "secret.";

// The kinds of the « add a node » list, in its order. Start only while there is none.
export const ADDABLE = [
  ["agent", "agent"],
  ["api", "API request"],
  ["command", "command"],
  ["condition", "condition"],
  ["notify", "notify"],
  ["git", "git"],
  ["start", "start"],
];

export const KIND_NAMES = Object.fromEntries(ADDABLE);

export const AGENTS = [
  ["claude_code", "Claude Code"],
  ["codex", "Codex"],
  ["open_code", "OpenCode"],
];

export const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE"];

export const OPS = [
  ["equals", "equals"],
  ["not_equals", "is not"],
  ["contains", "contains"],
  ["empty", "is empty"],
  ["not_empty", "is not empty"],
];

// Ops that compare with a value.
export function opTakesValue(op) {
  return op === "equals" || op === "not_equals" || op === "contains";
}

// Size of a node on the canvas, in canvas pixels.
export const NODE_WIDTH = 210;
export const NODE_HEIGHT = 66;
// The nodes of a blueprint sit on a grid, drawn behind them: two nodes are in line, or a whole step
// apart, never a few pixels off. A node is three steps high.
export const GRID = 22;

export function onGrid(value) {
  return Math.round(value / GRID) * GRID;
}

// The nodes put on the grid, for a blueprint placed before it had one. Nodes less than half a step
// apart were meant to be in line: they go to the same place.
export function onGridAll(nodes) {
  const spots = (axis) => {
    const places = new Map();
    let first = -Infinity;
    for (const value of nodes.map((node) => node[axis]).sort((one, other) => one - other)) {
      if (value - first > GRID / 2) first = value;
      places.set(value, onGrid(first));
    }
    return places;
  };
  const x = spots("x");
  const y = spots("y");
  return nodes.map((node) => ({ ...node, x: x.get(node.x), y: y.get(node.y) }));
}

// The lines that show what `node` is in line with: through the middle of the nodes of its column,
// and of its row.
export function guidesOf(nodes, node) {
  const lines = [];
  const column = nodes.filter((one) => one.x === node.x).map((one) => one.y);
  const row = nodes.filter((one) => one.y === node.y).map((one) => one.x);
  const middle = { x: node.x + NODE_WIDTH / 2, y: node.y + NODE_HEIGHT / 2 };
  if (column.length > 1) lines.push({ x1: middle.x, y1: Math.min(...column) - GRID, x2: middle.x, y2: Math.max(...column) + NODE_HEIGHT + GRID });
  if (row.length > 1) lines.push({ x1: Math.min(...row) - GRID, y1: middle.y, x2: Math.max(...row) + NODE_WIDTH + GRID, y2: middle.y });
  return lines;
}

// The names of the fields `node` gives to the nodes after it.
export function givesOf(node) {
  if (node.kind === "start") return (node.inputs ?? []).map((field) => field.name);
  if (node.kind === "agent") return (node.gives ?? []).map((field) => field.name);
  return FIXED_GIVES[node.kind] ?? [];
}

// Whether the fields `node` gives are its own to write (Start's inputs, an agent's gives).
export function writesItsGives(node) {
  return node.kind === "start" || node.kind === "agent";
}

// Names written `{name}` in `text`, in order, once each (placeholders of blueprint.rs).
export function placeholders(text) {
  const names = [];
  for (const match of String(text ?? "").matchAll(/\{([a-z0-9_.]+)\}/g)) {
    if (!names.includes(match[1])) names.push(match[1]);
  }
  return names;
}

// The texts of `node` where `{field}` is replaced by the field's value.
export function templatesOf(node) {
  switch (node.kind) {
    case "agent":
      return [node.prompt];
    case "api":
      return [node.url, node.body, ...(node.headers ?? []).map((header) => header.value)];
    case "command":
      return [node.command];
    case "notify":
      return [node.heading, node.body];
    case "git":
      return [node.commit?.message, node.pull_request?.title, node.pull_request?.body].filter((text) => text !== undefined);
    default:
      return [];
  }
}

// Fields `node` uses (in its texts, or tests in a condition) but does not need yet: one click in
// the panel adds them to its needs.
export function usedNotNeeded(node) {
  const needed = new Set((node.needs ?? []).map((need) => need.name));
  const used = templatesOf(node).flatMap(placeholders).filter((name) => !name.startsWith(SECRET_PREFIX));
  if (node.kind === "condition" && node.test?.field) used.push(node.test.field);
  return [...new Set(used)].filter((name) => !needed.has(name));
}

// Ids of the nodes before `id`: those from which an edge path leads to it, nearest first.
export function before(blueprint, id) {
  const seen = [];
  let front = [id];
  while (front.length) {
    const next = [];
    for (const at of front) {
      for (const edge of blueprint.edges ?? []) {
        if (edge.to === at && edge.from !== id && !seen.includes(edge.from)) {
          seen.push(edge.from);
          next.push(edge.from);
        }
      }
    }
    front = next;
  }
  return seen;
}

function nodeOf(blueprint, id) {
  return (blueprint.nodes ?? []).find((node) => node.id === id) ?? null;
}

// For each need of node `id`: the titles of the nodes before it that give that field, nearest
// first ([] when none does: the check says so).
export function sourcesOf(blueprint, id) {
  const node = nodeOf(blueprint, id);
  const earlier = before(blueprint, id).map((other) => nodeOf(blueprint, other)).filter(Boolean);
  return Object.fromEntries((node?.needs ?? []).map((need) => [need.name, earlier.filter((other) => givesOf(other).includes(need.name)).map((other) => other.title)]));
}

// What an edge carries: the needs of its end given by its start or by a node before its start,
// after « yes » or « no » on the edges of a condition.
export function edgeLabel(blueprint, edge) {
  const to = nodeOf(blueprint, edge.to);
  const givers = [edge.from, ...before(blueprint, edge.from)].map((id) => nodeOf(blueprint, id)).filter(Boolean);
  const given = new Set(givers.flatMap(givesOf));
  const fields = (to?.needs ?? []).map((need) => need.name).filter((name) => given.has(name));
  return [edge.branch, fields.join(", ")].filter(Boolean).join(" · ");
}

// Whether an edge goes back to a node a run meets before its start (a loop): `order` is the
// order of the last check.
export function goesBack(order, edge) {
  const from = order.indexOf(edge.from);
  const to = order.indexOf(edge.to);
  return from !== -1 && to !== -1 && to <= from;
}

// A node id made from `base` that no node of `blueprint` has.
export function freeId(blueprint, base) {
  const ids = new Set((blueprint.nodes ?? []).map((node) => node.id));
  if (!ids.has(base)) return base;
  for (let n = 2; ; n += 1) {
    if (!ids.has(`${base}-${n}`)) return `${base}-${n}`;
  }
}

const TITLES = { start: "Start", agent: "Agent", api: "API request", command: "Command", condition: "Condition", notify: "Notify", git: "Git" };

// A new node of `kind` at (x, y), with an id no other node has and what its kind needs filled.
export function newNode(blueprint, kind, x, y) {
  const base = { id: freeId(blueprint, kind), title: TITLES[kind] ?? kind, kind, needs: [], x: Math.round(x), y: Math.round(y) };
  switch (kind) {
    case "start":
      return { ...base, inputs: [], schedules: [] };
    case "agent":
      return { ...base, agent: "claude_code", account: null, prompt: "", gives: [] };
    case "api":
      return { ...base, method: "GET", url: "", headers: [], body: "" };
    case "command":
      return { ...base, command: "" };
    case "condition":
      return { ...base, test: { field: "", op: "not_empty", value: "" } };
    case "notify":
      return { ...base, heading: "", body: "" };
    case "git":
      return { ...base, commit: { message: "" }, push: true };
    default:
      return base;
  }
}

// The edge from `from` to `to`, or why it cannot be drawn: { edge } or { refused }. From a
// condition, the edge takes the branch it does not have yet, « yes » first.
export function connect(blueprint, from, to) {
  const start = nodeOf(blueprint, from);
  const end = nodeOf(blueprint, to);
  if (!start || !end) return { refused: "That node is gone." };
  if (from === to) return { refused: "An edge cannot go from a node back to itself." };
  if (end.kind === "start") return { refused: "A run only begins at Start: no edge goes to it." };
  const out = (blueprint.edges ?? []).filter((edge) => edge.from === from);
  if (start.kind !== "condition") {
    if (out.some((edge) => edge.to === to)) return { refused: "This edge is already drawn." };
    return { edge: { from, to } };
  }
  const branch = ["yes", "no"].find((name) => !out.some((edge) => edge.branch === name));
  if (!branch) return { refused: "This condition has its « yes » and its « no » edges already." };
  return { edge: { from, to, branch } };
}

// `blueprint` without node `id` and its edges.
export function withoutNode(blueprint, id) {
  return { ...blueprint, nodes: blueprint.nodes.filter((node) => node.id !== id), edges: (blueprint.edges ?? []).filter((edge) => edge.from !== id && edge.to !== id) };
}

// The problems of the last check, by node id ("" for those about the whole blueprint).
export function problemsByNode(problems) {
  const by = new Map();
  for (const problem of problems ?? []) {
    const key = problem.node ?? "";
    by.set(key, [...(by.get(key) ?? []), problem.message]);
  }
  return by;
}

const AGENT_NAMES = Object.fromEntries(AGENTS);
const OP_SIGNS = { equals: "==", not_equals: "!=", contains: "contains", empty: "is empty", not_empty: "is not empty" };

function hostOf(url) {
  const match = String(url ?? "").match(/^[a-z]+:\/\/([^/?#]+)/i);
  return match ? match[1] : url;
}

// The grey line under a node's title on the canvas.
export function nodeLine(node) {
  switch (node.kind) {
    case "start": {
      const starts = [...(node.schedules ?? []).map(scheduleText), ...(node.events ?? []).map((listen) => (listen.on === "pr_opened" ? "on PR opened" : "on a session's turn"))];
      return starts.length ? starts.join(" · ") : "by hand";
    }
    case "agent":
      return `${AGENT_NAMES[node.agent] ?? node.agent} · ${node.account ? `account ${node.account}` : "same as launch"}`;
    case "api":
      return `${node.method} ${hostOf(node.url) || "no url yet"}`;
    case "command":
      return node.command || "no command yet";
    case "condition": {
      const test = node.test ?? {};
      if (!test.field) return "no field tested yet";
      return opTakesValue(test.op) ? `${test.field} ${OP_SIGNS[test.op]} ${test.value}` : `${test.field} ${OP_SIGNS[test.op]}`;
    }
    case "notify":
      return node.heading || "no heading yet";
    case "git":
      return [node.commit && "commit", node.push && "push", node.pull_request && "pull request"].filter(Boolean).join(" · ") || "does nothing yet";
    default:
      return "";
  }
}

// Scale and offset that show every node in a `width` × `height` view, never above 100 %.
// `room`: what is kept free on each side of the canvas, for what floats over it (the problems at
// the top, the list to add a node on the right) and for the edges that loop back on the left.
export function fit(nodes, width, height, room = {}) {
  const { top: roomTop = 40, right: roomRight = 40, bottom: roomBottom = 40, left: roomLeft = 40 } = room;
  if (!nodes.length) return { scale: 1, x: roomLeft, y: roomTop };
  const left = Math.min(...nodes.map((node) => node.x));
  const top = Math.min(...nodes.map((node) => node.y));
  const right = Math.max(...nodes.map((node) => node.x + NODE_WIDTH));
  const bottom = Math.max(...nodes.map((node) => node.y + NODE_HEIGHT));
  const freeWidth = Math.max(1, width - roomLeft - roomRight);
  const freeHeight = Math.max(1, height - roomTop - roomBottom);
  const scale = Math.max(0.3, Math.min(1, freeWidth / (right - left), freeHeight / (bottom - top)));
  return { scale, x: roomLeft + (freeWidth - (right - left) * scale) / 2 - left * scale, y: roomTop + Math.max(0, (freeHeight - (bottom - top) * scale) / 2) - top * scale };
}

// The place of the grid nearest to `at` (a node's top left corner) where a new node covers none:
// tried by rings of a node's size around it.
export function freeSpot(nodes, asked) {
  const at = { x: onGrid(asked.x), y: onGrid(asked.y) };
  const covers = (x, y) => nodes.some((node) => Math.abs(node.x - x) < NODE_WIDTH + 20 && Math.abs(node.y - y) < NODE_HEIGHT + 20);
  const stepX = 11 * GRID;
  const stepY = 4 * GRID;
  for (let ring = 0; ring <= 8; ring += 1) {
    const spots = [];
    for (let dx = -ring; dx <= ring; dx += 1) {
      for (let dy = -ring; dy <= ring; dy += 1) {
        if (Math.max(Math.abs(dx), Math.abs(dy)) === ring) spots.push({ x: at.x + dx * stepX, y: at.y + dy * stepY });
      }
    }
    spots.sort((one, other) => Math.hypot(one.x - at.x, one.y - at.y) - Math.hypot(other.x - at.x, other.y - at.y));
    const free = spots.find((spot) => !covers(spot.x, spot.y));
    if (free) return free;
  }
  return { x: at.x, y: onGrid(Math.max(...nodes.map((node) => node.y))) + stepY };
}

// Whether the nodes have no place of their own: all on the same spot, as when a blueprint was
// written without positions (by hand, or by an agent).
export function stacked(nodes) {
  return nodes.length > 1 && nodes.every((node) => node.x === nodes[0].x && node.y === nodes[0].y);
}

// A place for each node, by rows in run order: a node goes one row under the lowest node that
// leads to it (the edges that go back are left out), side by side with the others of its row.
export function arranged(blueprint, order) {
  const rank = (id) => {
    const at = order.indexOf(id);
    return at === -1 ? order.length : at;
  };
  const nodes = [...blueprint.nodes].sort((one, other) => rank(one.id) - rank(other.id));
  const row = new Map();
  for (const node of nodes) {
    const into = (blueprint.edges ?? []).filter((edge) => edge.to === node.id && row.has(edge.from) && !goesBack(order, edge));
    row.set(node.id, into.length ? Math.max(...into.map((edge) => row.get(edge.from))) + 1 : 0);
  }
  const taken = new Map();
  const places = new Map();
  for (const node of nodes) {
    const at = row.get(node.id);
    const column = taken.get(at) ?? 0;
    taken.set(at, column + 1);
    places.set(node.id, { x: (2 + column * 12) * GRID, y: (2 + at * 6) * GRID });
  }
  return blueprint.nodes.map((node) => ({ ...node, ...places.get(node.id) }));
}

// The SVG path of an edge between two nodes: down from the bottom of the first to the top of the
// second, or round by the left side when it goes back up.
export function edgePath(from, to, back) {
  if (back) {
    const x1 = from.x;
    const y1 = from.y + NODE_HEIGHT / 2;
    const x2 = to.x;
    const y2 = to.y + NODE_HEIGHT / 2;
    return { d: `M${x1} ${y1} C${x1 - 95} ${y1},${x2 - 95} ${y2},${x2} ${y2}`, label: { x: Math.min(x1, x2) - 72, y: (y1 + y2) / 2 }, end: { x: x2, y: y2 } };
  }
  if (to.y < from.y + NODE_HEIGHT) {
    // From the side that faces the other node.
    const rightwards = to.x >= from.x;
    const x1 = rightwards ? from.x + NODE_WIDTH : from.x;
    const y1 = from.y + NODE_HEIGHT / 2;
    const x2 = rightwards ? to.x : to.x + NODE_WIDTH;
    const y2 = to.y + NODE_HEIGHT / 2;
    const bend = rightwards ? 60 : -60;
    return { d: `M${x1} ${y1} C${x1 + bend} ${y1},${x2 - bend} ${y2},${x2} ${y2}`, label: { x: (x1 + x2) / 2, y: (y1 + y2) / 2 }, end: { x: x2, y: y2 } };
  }
  const x1 = from.x + NODE_WIDTH / 2;
  const y1 = from.y + NODE_HEIGHT;
  const x2 = to.x + NODE_WIDTH / 2;
  const y2 = to.y;
  return { d: `M${x1} ${y1} C${x1} ${y1 + 28},${x2} ${y2 - 28},${x2} ${y2}`, label: { x: (x1 + x2) / 2, y: (y1 + y2) / 2 }, end: { x: x2, y: y2 } };
}

// A blueprint with only its Start, for « new blueprint ».
export function emptyBlueprint(name) {
  return { id: "", name, description: "", nodes: [newNode({ nodes: [] }, "start", 2 * GRID, 2 * GRID)], edges: [] };
}
