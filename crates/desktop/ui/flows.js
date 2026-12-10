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
// they started (decision 761).
export function flowChips(passes, locale = []) {
  const count = new Map();
  for (const pass of passes) count.set(nameOf(pass), (count.get(nameOf(pass)) ?? 0) + 1);
  return passes.map((pass) => {
    const look = flowChip(pass);
    const started = startedOf(pass);
    if (count.get(look.name) > 1 && started !== null) {
      look.name = `${look.name} ${new Date(started).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}`;
    }
    return look;
  });
}

// Marks the sessions a pass started (`keys`, `account/short id`): they show only under their pass
// (decision 762), nowhere among the sessions.
export function markInWorkflow(sessions, keys) {
  for (const session of sessions) session.in_workflow = keys.has(`${session.account}/${session.short_id}`);
}

export function nameOf(pass) {
  return pass.run?.workflow?.name ?? pass.id;
}

// A chip of the bar: its state (`working`, `failed` when a block could not run, `done`), the blocks
// in the workflow's order with their look, how many are done, and the words of its tooltip.
export function flowChip(pass) {
  const look = passLook(pass);
  const blocks = (pass.run?.workflow?.blocks ?? []).map((block) => ({ id: block.id, look: look.blocks.get(block.id)?.look ?? "idle" }));
  const failed = blocks.filter((block) => block.look === "failed").map((block) => block.id);
  const over = look.state === "over";
  const state = failed.length ? "failed" : over ? "done" : "working";
  const done = blocks.filter((block) => block.look === "done" || block.look === "skipped").length;
  const words = [over ? "over" : "running", failed.length ? `${failed.join(", ")} could not run` : ""].filter(Boolean).join(" · ");
  const sessions = Object.entries(pass.sessions ?? {}).map(([block, session]) => ({ block, session }));
  return { id: pass.id, name: nameOf(pass), state, steps: blocks.slice(0, STEPS_SHOWN), more: Math.max(0, blocks.length - STEPS_SHOWN), done, total: blocks.length, words, sessions };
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
  item.append(steps, make("span", "chip-title", look.name), make("span", "pos", `${look.done}/${look.total}`));
  return item;
}
