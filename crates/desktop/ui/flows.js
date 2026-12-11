// What the bar shows of a workflow's pass, beside the sessions: the workflow's name and its blocks
// in a row, each one by how it is doing, so that it reads as a workflow and not as one more
// session. Pure but flowNode, so that node tests it; app.js puts the chips in the bar.

import { passLook } from "./workflows-board.js";

// How long a pass that is over stays in the bar.
export const OVER_STAYS = 600;

// The most blocks a chip draws; the others are counted.
export const STEPS_SHOWN = 8;

// The passes the bar shows: those still going, and those over for less than OVER_STAYS seconds;
// the ones going first, then by name.
export function shownPasses(passes) {
  const rank = (pass) => (pass.state === "over" ? 1 : 0);
  return passes
    .filter((pass) => pass.state !== "over" || (pass.age ?? 0) < OVER_STAYS)
    .sort((a, b) => rank(a) - rank(b) || nameOf(a).localeCompare(nameOf(b)));
}

// The passes of a place (decision 761): in a tab, those whose blocks work in its project (`tabs`,
// given by Rust); in the overview, those still going.
export function passesOf(passes, tabId, overview) {
  if (overview) return passes.filter((pass) => pass.state !== "over");
  return passes.filter((pass) => (pass.tabs ?? []).includes(tabId));
}

// When the pass started, in milliseconds, read from its id `<slug>-<milliseconds>`; null if not.
export function startedOf(pass) {
  const millis = Number(/-(\d+)$/.exec(pass.id ?? "")?.[1]);
  return Number.isFinite(millis) && millis > 0 ? millis : null;
}

// The chips of `passes` (flowChip): two passes of the same workflow are told apart by the hour
// they started (decision 761). `asking`: the keys `account/short id` of the sessions that wait
// for the user (askingKeys).
export function flowChips(passes, locale = [], asking = new Set()) {
  const count = new Map();
  for (const pass of passes) count.set(nameOf(pass), (count.get(nameOf(pass)) ?? 0) + 1);
  return passes.map((pass) => {
    const look = flowChip(pass, asking);
    const started = startedOf(pass);
    if (count.get(look.name) > 1 && started !== null) {
      look.name = `${look.name} ${new Date(started).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}`;
    }
    return look;
  });
}

// The keys `account/short id` of the sessions of `sessions` that wait for an answer of the user.
export function askingKeys(sessions) {
  return new Set(sessions.filter((session) => session.asks && session.short_id).map((session) => `${session.account}/${session.short_id}`));
}

// The blocks of `pass` that wait for the user (decision 784): still running, and their session
// asks (`asking`, askingKeys). The pass waits for them: nothing else tells the user, whose
// sessions under a pass show nowhere else (decision 762).
export function askingBlocks(pass, asking) {
  if (pass.state === "over") return [];
  return Object.entries(pass.sessions ?? {})
    .filter(([block, key]) => asking.has(key) && pass.run?.blocks?.[block]?.status?.state === "running")
    .map(([block]) => block);
}

// Marks the sessions a pass started (`keys`, `account/short id`): they show only under their pass
// (decision 762), nowhere among the sessions, but while they ask (inBar, decision 784).
export function markInWorkflow(sessions, keys) {
  for (const session of sessions) session.in_workflow = keys.has(`${session.account}/${session.short_id}`);
}

export function nameOf(pass) {
  return pass.run?.workflow?.name ?? pass.id;
}

// The passes that run, for « running » at the top of the workflows page (decision 787): those
// that wait for the user first, then the newest; each its chip (flowChips), the name of its
// workflow (`workflow`) and when it started (`started`, milliseconds, null if unknown).
export function runningPasses(passes, locale = [], asking = new Set()) {
  const going = passes.filter((pass) => pass.state !== "over");
  return flowChips(going, locale, asking)
    .map((look, at) => ({ ...look, workflow: nameOf(going[at]), started: startedOf(going[at]) }))
    .sort((a, b) => (b.state === "asking") - (a.state === "asking") || (b.started ?? 0) - (a.started ?? 0));
}

// A chip of the bar: its state (`asking` when a block waits for the user, before `failed` when a
// block could not run, `done`, `working`), the blocks in the workflow's order with their look, how
// many are done, the words of its tooltip, and the sessions that ask (`asks`, block and key).
export function flowChip(pass, asking = new Set()) {
  const look = passLook(pass);
  const waiting = askingBlocks(pass, asking);
  const lookOf = (id) => (waiting.includes(id) ? "asking" : (look.blocks.get(id)?.look ?? "idle"));
  const blocks = (pass.run?.workflow?.blocks ?? []).map((block) => ({ id: block.id, look: lookOf(block.id) }));
  const failed = blocks.filter((block) => block.look === "failed").map((block) => block.id);
  const over = look.state === "over";
  const state = waiting.length ? "asking" : failed.length ? "failed" : over ? "done" : "working";
  const done = blocks.filter((block) => block.look === "done" || block.look === "skipped").length;
  const words = [
    waiting.length ? `${waiting.join(", ")} ${waiting.length > 1 ? "wait" : "waits"} for your answer` : over ? "over" : "running",
    failed.length ? `${failed.join(", ")} could not run` : "",
  ].filter(Boolean).join(" · ");
  const sessions = Object.entries(pass.sessions ?? {}).map(([block, session]) => ({ block, session }));
  const asks = sessions.filter((one) => waiting.includes(one.block));
  return { id: pass.id, name: nameOf(pass), state, steps: blocks.slice(0, STEPS_SHOWN), more: Math.max(0, blocks.length - STEPS_SHOWN), done, total: blocks.length, words, sessions, asks };
}

// The chip of `look` (flowChip) in the page: its blocks in a row, its name, how many are done.
export function flowNode(look) {
  const make = (tag, className, text) => {
    const node = document.createElement(tag);
    node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  };
  const item = make("li", `chip flow flow-${look.state}`);
  const steps = make("span", "flow-steps");
  for (const step of look.steps) steps.append(make("span", `flow-step step-${step.look}`));
  if (look.more) steps.append(make("span", "flow-more", `+${look.more}`));
  item.append(steps);
  // The sign of a session that asks (chips.js dotSign), so that it reads the same.
  if (look.state === "asking") item.append(make("span", "flow-ask", "?"));
  item.append(make("span", "chip-title", look.name), make("span", "pos", `${look.done}/${look.total}`));
  return item;
}
