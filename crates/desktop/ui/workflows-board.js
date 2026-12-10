// What the workflows page computes without the window (decisions 751, 752): where blocks go, which
// links are loops, how a link is drawn, how a block is added, linked, renamed or removed, and how a
// pass looks. The page (workflows-page.js) draws it.

export const NODE = { width: 184, height: 58 };

// The input pill on the left, which the starting blocks read as {{input}}.
export const INPUT = { width: 112, height: 58 };

const GAP_X = 70;
const GAP_Y = 40;
const MARGIN = 24;

export const TOOL_FIELDS = {
  script: [
    { name: "ok", kind: "yes_no", description: "the command exited with 0" },
    { name: "code", kind: "number", description: "its exit code" },
    { name: "output", kind: "text", description: "what it wrote, out then errors" },
  ],
  http: [
    { name: "ok", kind: "yes_no", description: "the status is 2xx" },
    { name: "status", kind: "number", description: "the HTTP status" },
    { name: "body", kind: "text", description: "the body of the answer" },
  ],
  page: [
    { name: "ok", kind: "yes_no", description: "the page was read" },
    { name: "text", kind: "text", description: "the text of the page" },
  ],
};

export const GLYPHS = { agent: "◆", script: "$", http: "⇄", page: "▤" };

// What a block gives back.
export function fieldsOf(block) {
  return block.kind.type === "agent" ? block.kind.output ?? [] : TOOL_FIELDS[block.kind.type] ?? [];
}

// The blocks that start: the first, and every one no other block leads to.
export function startBlocks(workflow) {
  const ledTo = new Set(workflow.links.filter((link) => link.from !== link.to).map((link) => link.to));
  return workflow.blocks.filter((block, at) => at === 0 || !ledTo.has(block.id)).map((block) => block.id);
}

// For each link, in order, whether it goes back: a walk from the starting blocks meets a block it
// is still walking (as the engine finds its loops).
export function loopLinks(workflow) {
  const back = workflow.links.map(() => false);
  const state = new Map();
  const walk = (id) => {
    if (state.has(id)) return;
    state.set(id, "walking");
    workflow.links.forEach((link, at) => {
      if (link.from !== id) return;
      if (state.get(link.to) === "walking") back[at] = true;
      else walk(link.to);
    });
    state.set(id, "done");
  };
  for (const id of startBlocks(workflow)) walk(id);
  return back;
}

// Where each block is drawn: its own place, else a column by how far it is from the start, each
// column centred on the tallest one.
export function placeAll(workflow) {
  const back = loopLinks(workflow);
  const depth = new Map(startBlocks(workflow).map((id) => [id, 0]));
  for (let round = 0; round < workflow.blocks.length; round += 1) {
    workflow.links.forEach((link, at) => {
      if (back[at] || !depth.has(link.from)) return;
      const next = depth.get(link.from) + 1;
      if ((depth.get(link.to) ?? -1) < next) depth.set(link.to, next);
    });
  }
  const columns = new Map();
  for (const block of workflow.blocks) {
    if (Array.isArray(block.position)) continue;
    const column = depth.get(block.id) ?? 0;
    columns.set(column, [...(columns.get(column) ?? []), block.id]);
  }
  const tallest = Math.max(0, ...[...columns.values()].map((ids) => ids.length));
  const places = new Map();
  for (const block of workflow.blocks) {
    if (Array.isArray(block.position)) places.set(block.id, block.position);
  }
  for (const [column, ids] of columns) {
    const top = ((tallest - ids.length) * (NODE.height + GAP_Y)) / 2;
    ids.forEach((id, row) => places.set(id, [MARGIN + INPUT.width + GAP_X + column * (NODE.width + GAP_X), MARGIN + top + row * (NODE.height + GAP_Y)]));
  }
  return places;
}

// Where the input pill goes: left of the blocks that start, level with them.
export function inputPlace(places, workflow) {
  const starts = startBlocks(workflow).map((id) => places.get(id)).filter(Boolean);
  if (!starts.length) return [MARGIN, MARGIN];
  const left = Math.min(...starts.map(([x]) => x));
  const middle = starts.reduce((sum, [, y]) => sum + y, 0) / starts.length;
  return [Math.min(MARGIN, left - INPUT.width - GAP_X), middle];
}

// The box the drawing takes in workflow coordinates: the input pill, the blocks, and the room a
// loop over the top and the labels take around them.
export function contentBox(places, inputAt) {
  const room = 50;
  let [left, top] = inputAt;
  let right = inputAt[0] + INPUT.width;
  let bottom = inputAt[1] + INPUT.height;
  for (const [x, y] of places.values()) {
    left = Math.min(left, x);
    top = Math.min(top, y);
    right = Math.max(right, x + NODE.width);
    bottom = Math.max(bottom, y + NODE.height);
  }
  return { left: left - room, top: top - room, right: right + room, bottom: bottom + room };
}

// The smallest a drawing is shrunk to fit its view; past it, the canvas scrolls.
export const MIN_SCALE = 0.7;

// How the drawing sits in a view of `view` ({ width, height }): its scale, the shift from workflow
// to canvas coordinates (before the scale), and the canvas size (before the scale). A drawing
// larger than the view shrinks to fit it, down to MIN_SCALE. The `previous` frame stays while the
// drawing still fits the view with it (a moved block does not make the rest jump); else the
// drawing is centred, or starts at the left or top edge when it is still larger than the view.
export function frame(box, view, previous) {
  const fits = (at) => box.left + at.dx >= 0 && box.top + at.dy >= 0 && (box.right + at.dx) * at.scale <= view.width && (box.bottom + at.dy) * at.scale <= view.height;
  const sized = (at) => ({ ...at, width: Math.max(view.width / at.scale, box.right + at.dx), height: Math.max(view.height / at.scale, box.bottom + at.dy) });
  if (previous && fits(previous)) return sized({ dx: previous.dx, dy: previous.dy, scale: previous.scale });
  const wide = box.right - box.left;
  const tall = box.bottom - box.top;
  const scale = Math.max(MIN_SCALE, Math.min(1, view.width / wide, view.height / tall));
  const axis = (low, size, room) => (size * scale <= room ? Math.round((room / scale - size) / 2 - low) : Math.round(-low));
  return sized({ dx: axis(box.left, wide, view.width), dy: axis(box.top, tall, view.height), scale });
}

// The SVG path of a link from the box `from` to the box `to` ({ x, y, width, height }), where its
// label goes and on which side of it (`center`, `left`, `right`). A block below or above is
// reached straight down or up, at 30 % of the width; a loop takes the 70 % line beside it, so that
// the two never cross; a loop to a block on the same row goes over the top.
export function linkPath(from, to, loop) {
  const below = to.y >= from.y + from.height;
  const above = to.y + to.height <= from.y;
  if (loop || to.x + 10 < from.x + from.width) {
    const share = loop ? 0.7 : 0.3;
    const side = loop ? "right" : "left";
    if (below || above) {
      const x1 = from.x + from.width * share;
      const x2 = to.x + to.width * share;
      const y1 = below ? from.y + from.height : from.y;
      const y2 = below ? to.y : to.y + to.height;
      const d = (y2 - y1) / 2;
      return { d: `M${x1},${y1} C${x1},${y1 + d} ${x2},${y2 - d} ${x2},${y2}`, label: [(x1 + x2) / 2, (y1 + y2) / 2], side };
    }
    const x1 = from.x + from.width / 2;
    const x2 = to.x + to.width / 2;
    const top = Math.min(from.y, to.y) - 46;
    return { d: `M${x1},${from.y} C${x1},${top} ${x2},${top} ${x2},${to.y}`, label: [(x1 + x2) / 2, top + 10], side: "center" };
  }
  const x1 = from.x + from.width;
  const y1 = from.y + from.height / 2;
  const x2 = to.x;
  const y2 = to.y + to.height / 2;
  const bend = Math.max(40, Math.abs(x2 - x1) / 2);
  return { d: `M${x1},${y1} C${x1 + bend},${y1} ${x2 - bend},${y2} ${x2},${y2}`, label: [(x1 + x2) / 2, (y1 + y2) / 2], side: "center" };
}

// What a link's condition says, short: « if ok », « if not ok », « if score is 3 ».
export function conditionText(link, fromBlock) {
  const condition = link.condition;
  if (!condition) return "";
  const field = fromBlock ? fieldsOf(fromBlock).find((known) => known.name === condition.field) : null;
  if (field?.kind === "yes_no" && condition.op !== "contains") {
    const yes = (condition.value.trim() === "true") === (condition.op === "is");
    return yes ? `if ${condition.field}` : `if not ${condition.field}`;
  }
  const op = { is: "is", is_not: "is not", contains: "has" }[condition.op] ?? condition.op;
  return `if ${condition.field} ${op} ${condition.value}`;
}

// The events that start a workflow on their own (decision 766), as the page offers them.
export const EVENTS = [
  ["when a session here finishes a turn", "session_done"],
  ["when a PR opens", "pr_opened"],
];

// The choice of the « starts on its own » menu for `schedule`: "" (only by run), the minutes, or
// `on:<event>`.
export function scheduleChoice(schedule) {
  if (!schedule) return "";
  if (schedule.on) return `on:${schedule.on}`;
  return `${schedule.every_minutes}`;
}

// The schedule of the menu's `choice`; an interval keeps the input of `previous`.
export function scheduleFrom(choice, previous) {
  if (!choice) return undefined;
  if (choice.startsWith("on:")) return { on: choice.slice(3) };
  return { every_minutes: Number(choice), input: previous?.input ?? "" };
}

// A new block works in `folder`, the workflow's project (decision 763).
const DEFAULTS = {
  agent: (folder) => ({ type: "agent", directory: folder, prompt: "", output: [{ name: "done", kind: "yes_no", description: "" }] }),
  script: (folder) => ({ type: "script", command: "", directory: folder }),
  http: () => ({ type: "http", method: "GET", url: "", body: "" }),
  page: () => ({ type: "page", url: "" }),
};

// An id not taken yet: `name`, then `name-2`…
export function freeId(workflow, name) {
  const taken = new Set(workflow.blocks.map((block) => block.id));
  if (!taken.has(name)) return name;
  for (let n = 2; ; n += 1) if (!taken.has(`${name}-${n}`)) return `${name}-${n}`;
}

// The workflow with a new block of `type` (an agent may come with the agent it hands its task to),
// drawn at `at`, in the workflow's folder, else home.
export function addBlock(workflow, type, at, agent) {
  const kind = DEFAULTS[type](workflow.folder || "~");
  if (agent) kind.agent = agent;
  const id = freeId(workflow, agent ?? type);
  const block = { id, title: "", kind, max_runs: 5, position: at };
  return { workflow: { ...workflow, blocks: [...workflow.blocks, block] }, id };
}

// The workflow with a link from `from` to `to`; null when there is one already.
export function connect(workflow, from, to) {
  if (workflow.links.some((link) => link.from === from && link.to === to)) return null;
  return { ...workflow, links: [...workflow.links, { from, to }] };
}

export function removeBlock(workflow, id) {
  return { ...workflow, blocks: workflow.blocks.filter((block) => block.id !== id), links: workflow.links.filter((link) => link.from !== id && link.to !== id) };
}

export function removeLink(workflow, at) {
  return { ...workflow, links: workflow.links.filter((_, index) => index !== at) };
}

export function validId(id) {
  return /^[A-Za-z0-9_-]+$/.test(id) && id !== "input";
}

// The workflow with block `from` named `to`: its links and the {{from.…}} of every text follow.
// Null when `to` is not a valid id or is taken.
export function renameBlock(workflow, from, to) {
  if (from === to) return workflow;
  if (!validId(to) || workflow.blocks.some((block) => block.id === to)) return null;
  const refs = (text) => text.replace(/\{\{\s*([A-Za-z0-9_-]+)\.([A-Za-z0-9_-]+)\s*\}\}/g, (whole, block, field) => (block === from ? `{{${to}.${field}}}` : whole));
  const kindWith = (kind) => {
    const next = { ...kind };
    for (const key of ["prompt", "url", "body"]) if (typeof next[key] === "string") next[key] = refs(next[key]);
    return next;
  };
  return {
    ...workflow,
    blocks: workflow.blocks.map((block) => ({ ...block, id: block.id === from ? to : block.id, kind: kindWith(block.kind) })),
    links: workflow.links.map((link) => ({ ...link, from: link.from === from ? to : link.from, to: link.to === from ? to : link.to })),
  };
}

// Whether some links, loops included, go from `from` to `to`.
export function leadsTo(workflow, from, to) {
  const seen = new Set([from]);
  const todo = [from];
  while (todo.length) {
    const id = todo.pop();
    if (id === to) return true;
    for (const link of workflow.links) {
      if (link.from === id && !seen.has(link.to)) {
        seen.add(link.to);
        todo.push(link.to);
      }
    }
  }
  return false;
}

// What block `id` may read: `{{input}}` and the fields of the blocks that lead to it, its own too.
// A script reads them from its environment instead.
export function readable(workflow, id) {
  const block = workflow.blocks.find((known) => known.id === id);
  const names = ["input"];
  for (const other of workflow.blocks) {
    if (other.id === id || leadsTo(workflow, other.id, id)) for (const field of fieldsOf(other)) names.push(`${other.id}.${field.name}`);
  }
  if (block?.kind.type === "script") return names.map((name) => `$KINDRIC_${name.toUpperCase().replace(/[^A-Z0-9]/g, "_")}`);
  return names.map((name) => `{{${name}}}`);
}

// The problems that name block `id`, for its panel.
export function problemsOf(problems, id) {
  return problems.filter((problem) => problem.includes(`« ${id} »`));
}

// How a pass shows each block: `done`, `running`, `failed`, `skipped` or `idle`, with how many
// times it ran and, for one that failed, why. A pass never waits for the user (decision 754).
export function passLook(pass) {
  const blocks = new Map();
  for (const [id, run] of Object.entries(pass?.run?.blocks ?? {})) {
    const state = run.status?.state ?? "pending";
    const look = { done: "done", running: "running", skipped: "skipped", failed: "failed" }[state] ?? "idle";
    blocks.set(id, { look, runs: run.runs ?? 0, reason: run.status?.reason ?? "" });
  }
  return { blocks, state: pass?.state ?? "working" };
}
