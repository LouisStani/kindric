// What the launch window (screen 3 of the mockups, decision 798-6) says and sends, without the
// page: the summary of a blueprint, the inputs its Start declares, its agent nodes with the account
// each would use, and the request `workflow_launch` takes (crates/desktop/src/flows.rs, ByHand).

import { AGENTS } from "./workflows-graph.js";

const AGENT_NAMES = Object.fromEntries(AGENTS);

function plural(count, one, many) {
  return `${count} ${count === 1 ? one : many}`;
}

// « 7 nodes · 2 agents · 1 API request »: what a run of it will do, in a few words.
export function summary(blueprint) {
  const nodes = blueprint.nodes ?? [];
  const count = (kind) => nodes.filter((node) => node.kind === kind).length;
  const parts = [plural(nodes.length, "node", "nodes")];
  const agents = count("agent");
  const apis = count("api");
  const commands = count("command");
  if (agents) parts.push(plural(agents, "agent", "agents"));
  if (apis) parts.push(plural(apis, "API request", "API requests"));
  if (commands) parts.push(plural(commands, "command", "commands"));
  if (count("git")) parts.push("git");
  return parts.join(" · ");
}

// The inputs the Start node declares, each { name, description }.
export function inputsOf(blueprint) {
  const start = (blueprint.nodes ?? []).find((node) => node.kind === "start");
  return (start?.inputs ?? []).map((input) => ({ name: input.name, description: input.description ?? "" }));
}

// The agent nodes, each { id, title, agent (its name), account (its own, "" for the launch's) }.
export function agentNodes(blueprint) {
  return (blueprint.nodes ?? [])
    .filter((node) => node.kind === "agent")
    .map((node) => ({ id: node.id, title: node.title || node.id, agent: AGENT_NAMES[node.agent] ?? node.agent, account: node.account ?? "" }));
}

// How many agent nodes the window gives another account than the blueprint does.
export function changedCount(blueprint, chosen) {
  return agentNodes(blueprint).filter((node) => chosen[node.id] && chosen[node.id] !== node.account).length;
}

// What the account list of an agent node offers first: what the blueprint gives it.
export function blueprintChoice(node) {
  return node.account ? `${node.account} (the blueprint's)` : "same as launch";
}

// The project the window starts on: the one of the tab in view when it is known, else the first.
export function firstProject(projects, current) {
  if (current && projects.includes(current)) return current;
  return projects[0] ?? "";
}

// The request of `workflow_launch`. `account` "" lets kindric pick the project's account;
// `chosen` maps an agent node to another account than the blueprint gives it ("" or absent: the
// blueprint's, which is the launch's for a node without one); `values` the inputs as typed, those
// of an input the Start does not declare left out.
export function request(blueprint, project, account, chosen, values) {
  const node_accounts = {};
  for (const node of agentNodes(blueprint)) {
    const choice = chosen[node.id];
    if (choice && choice !== node.account) node_accounts[node.id] = choice;
  }
  const given = {};
  for (const input of inputsOf(blueprint)) given[input.name] = values[input.name] ?? "";
  return { blueprint: blueprint.id, project, account: account || null, node_accounts, values: given };
}
