// What the read-only canvas of a run shows (decision 798-11, screen 5 of the mockups): the state of
// each node (done, running, waiting, stopped, branch not taken, not reached), the passes of a node,
// and what its panel says. Pure: the data is `workflow_run`'s view ({ run, order, skipped }).

import { duration, endText, folderName, startedByText, when } from "./workflows-board.js";

const MARKS = { done: "✓", running: "●", waiting: "‖", stopped: "■", skipped: "–", again: "↻" };

// The steps of node `id`, first pass first.
export function stepsOf(run, id) {
  return (run?.steps ?? []).filter((step) => step.node === id).sort((one, other) => one.pass - other.pass || one.seq - other.seq);
}

// The passes node `id` went through, in order.
export function passesOf(run, id) {
  return [...new Set(stepsOf(run, id).map((step) => step.pass))];
}

// The step of one pass of node `id`, or the last one when `pass` is not given.
export function stepOf(run, id, pass) {
  const steps = stepsOf(run, id);
  if (pass === undefined) return steps.at(-1) ?? null;
  return steps.filter((step) => step.pass === pass).at(-1) ?? null;
}

// The state of node `id`: done, running, waiting, stopped, skipped (a condition left it out of
// this pass), again (it ran in a pass an edge back ended, and comes again), or none (not reached
// yet).
export function nodeState(view, id) {
  if ((view?.skipped ?? []).includes(id)) return "skipped";
  if ((view?.again ?? []).includes(id)) return "again";
  return stepOf(view?.run, id)?.state?.state ?? "none";
}

// For the canvas: node → { className, mark, pass, done, idle, branch }. `done` lights the edges out
// of a node, `idle` keeps the edges into it unlit, `branch` lights only the edge a condition took.
export function nodeStates(view) {
  const states = {};
  for (const node of view?.run?.blueprint?.nodes ?? []) {
    const state = nodeState(view, node.id);
    const step = state === "skipped" ? null : stepOf(view.run, node.id);
    states[node.id] = {
      className: `is-${state}`,
      mark: MARKS[state] ?? "",
      pass: step?.pass ?? 0,
      done: state === "done",
      idle: state === "none" || state === "skipped" || state === "again",
      branch: step?.branch ?? null,
    };
  }
  return states;
}

// Whether the run went along `edge`: its start is done, its end was reached in the pass going and,
// out of a condition, it is the branch the condition took.
export function edgePassed(states, edge) {
  const from = states?.[edge.from];
  const to = states?.[edge.to];
  return Boolean(from?.done && to && !to.idle && (!edge.branch || from.branch === edge.branch));
}

// The line under the run's name: project · account · since or when and how long · who started it.
export function runLine(run, states = {}, now = Date.now()) {
  if (!run) return "";
  const nodes = Object.values(states);
  const done = nodes.length ? `${nodes.filter((node) => node.done).length} of ${nodes.length}` : "";
  const where = [folderName(run.project), run.account].filter(Boolean).join(" · ");
  const lasted = run.ended
    ? [endText(run.ended), when(run.started, now), duration(run.ended.at - run.started), where]
    : [`running for ${duration(Math.floor(now / 1000) - run.started)} in ${where}`];
  return [...lasted, done, startedByText(run.started_by)].filter(Boolean).join(" · ");
}

// What a step's state says in the panel; `skipped`: a condition left the node out of this pass.
export function stateText(step, skipped, now = Date.now()) {
  if (!step) return skipped ? "branch not taken: the condition's answer left it out" : "not reached yet";
  const state = step.state;
  switch (state?.state) {
    case "done":
      return `done ${when(state.at, now)} · ${duration(state.at - step.started)}`;
    case "running":
      return `running for ${duration(Math.floor(now / 1000) - step.started)}`;
    case "waiting":
      return `waiting: ${state.why} · resumes ${when(state.until, now)}`;
    case "stopped":
      return "stopped with the run";
    default:
      return "";
  }
}

// Why a pass ran, when it is not the plain flow of the edges.
export function purposeText(step, titleOf = (id) => id) {
  const purpose = step?.purpose;
  switch (purpose?.for) {
    case "answer":
      return `asked again by « ${titleOf(purpose.asker)} », which lacked ${purpose.ask}`;
    case "again":
      return purpose.answered_by ? `run again with ${purpose.ask}, given by « ${titleOf(purpose.answered_by)} »` : `run again: no node before it could give ${purpose.ask}`;
    default:
      return "";
  }
}

// The panel of node `id` at `pass` (its last pass when not given): { node, passes, pass, step,
// state, left (a condition left it out of the pass going, after it ran in an earlier one), again
// (it comes again in the pass going),
// purpose, branch, missing, gives, thread }. `thread`: whether it has an agent's thread.
export function panelOf(view, id, pass, now = Date.now()) {
  const run = view?.run;
  const node = run?.blueprint?.nodes?.find((one) => one.id === id);
  if (!node) return null;
  const passes = passesOf(run, id);
  const chosen = passes.includes(pass) ? pass : (passes.at(-1) ?? null);
  const step = chosen === null ? null : stepOf(run, id, chosen);
  const skipped = (view.skipped ?? []).includes(id);
  const titleOf = (other) => run.blueprint.nodes.find((one) => one.id === other)?.title ?? other;
  return {
    node,
    passes,
    pass: chosen,
    step,
    state: stateText(step, skipped, now),
    left: skipped && Boolean(step) && chosen === passes.at(-1),
    again: (view.again ?? []).includes(id) && chosen === passes.at(-1),
    purpose: purposeText(step, titleOf),
    branch: step?.branch ?? null,
    missing: step?.missing ?? null,
    gives: Object.entries(step?.gives ?? {}),
    thread: node.kind === "agent" && Boolean(step?.session),
  };
}

// Whether the thread of a pass may still change: read again while it runs or waits.
export function threadGoing(step) {
  return ["running", "waiting"].includes(step?.state?.state);
}

// The thread of an agent's pass as the panel lists it, from `workflow_thread`'s steps: the prompt,
// each tool with what it gave back (an error marks it `failed`), and what the agent wrote, the last
// of it as « last reply ».
export function threadLines(steps) {
  const lines = [];
  for (const step of steps ?? []) {
    const last = lines.at(-1);
    if (step.kind === "result" || step.kind === "error") {
      if (last?.kind === "tool" && last.result === undefined) {
        last.result = step.text;
        last.failed = step.kind === "error";
      } else lines.push({ kind: "tool", text: "", result: step.text, failed: step.kind === "error" });
      continue;
    }
    lines.push({ kind: step.kind === "prompt" ? "prompt" : step.kind === "tool" ? "tool" : "reply", text: step.text });
  }
  const reply = lines.findLastIndex((line) => line.kind === "reply");
  if (reply !== -1 && lines.slice(reply + 1).every((line) => line.kind !== "tool")) lines[reply].last = true;
  return lines;
}
