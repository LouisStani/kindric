// What the category « agents » of the settings shows of `agents_list` (Rust, kindric-accounts'
// agents.rs): where each agent goes, what each agent of the sessions gets of it, its role, and
// the checks on what is being written. No browser needed.

// What an agent may do, as a list of Claude Code's tools: the page offers these three.
export const ROLES = [
  { id: "read", label: "reads only", tools: ["Read", "Grep", "Glob"] },
  { id: "edit", label: "edits files", tools: ["Read", "Grep", "Glob", "Edit", "Write"] },
  { id: "run", label: "runs commands", tools: ["Read", "Grep", "Glob", "Edit", "Write", "Bash"] },
];

const NAME = /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}$/;
// Below this, a description seldom says when to call the agent.
const SHORT = 30;

// "all sessions", or the project.
export function placeName(zone) {
  return zone ?? "all sessions";
}

// The role whose tools are exactly `tools`; "all" without a list, "custom" for any other list.
export function roleOf(tools) {
  if (!tools) return "all";
  const sorted = (list) => [...list].sort().join(",");
  return ROLES.find((role) => sorted(role.tools) === sorted(tools))?.id ?? "custom";
}

// The tools of a role, or null for every tool.
export function toolsOf(role, custom) {
  if (role === "all") return null;
  if (role === "custom") return custom;
  return ROLES.find((found) => found.id === role)?.tools ?? null;
}

// What each agent of the sessions gets of an agent: "given", "trust" (Codex, only in a project
// it trusts) or "none". Those of every session go to Claude Code only.
export function reachOf(agent) {
  if (agent.zone === null) return { claude: "given", codex: "none", opencode: "none" };
  return { claude: "given", codex: "trust", opencode: "given" };
}

// The checks on `draft` ({ name, zone, description, tools, others }) among `agents`, the agent
// being changed being `previous` ({ zone, file }) or null: each { tone: "good" | "bad" | "note",
// text }. A "bad" one stops the saving, as Rust would refuse it.
export function checks(draft, agents, previous) {
  const found = [];
  const name = draft.name.trim();
  const others = agents.filter((agent) => !(previous && agent.file === previous.file && agent.zone === previous.zone));
  if (!NAME.test(name)) {
    found.push({ tone: "bad", text: "a name of letters, digits, - _ and . only" });
  } else if (others.some((agent) => agent.name === name && agent.zone === draft.zone)) {
    found.push({ tone: "bad", text: `${placeName(draft.zone)} already has an agent named ${name}` });
  } else if (draft.zone !== null && others.some((agent) => agent.name === name && agent.zone === null)) {
    found.push({ tone: "note", text: `all sessions have an agent named ${name}: in ${draft.zone}, this one is given instead` });
  } else if (draft.zone === null && others.some((agent) => agent.name === name)) {
    const where = others.filter((agent) => agent.name === name).map((agent) => agent.zone);
    found.push({ tone: "note", text: `${where.join(", ")} ${where.length === 1 ? "has" : "have"} its own ${name}, given there instead` });
  } else {
    found.push({ tone: "good", text: `name free in ${placeName(draft.zone)}` });
  }
  const description = draft.description.trim();
  if (!description) found.push({ tone: "bad", text: "no description: a session cannot tell when to call it" });
  else if (description.length < SHORT) found.push({ tone: "note", text: "description short: say what it does and when to call it" });
  else found.push({ tone: "good", text: "description says what it does" });
  if (draft.zone === null) {
    found.push({ tone: "note", text: "Codex and OpenCode do not get the agents of all sessions" });
  } else {
    found.push({ tone: "note", text: "Codex reads it only in a project you trust" });
    if (draft.tools) found.push({ tone: "note", text: "Codex: its tools are not limited (Codex has no such field)" });
  }
  if (draft.others?.length) found.push({ tone: "note", text: `${draft.others.join(", ")}: kept, for Claude Code only` });
  return found;
}

// Whether `found` lets the draft be saved.
export function savable(found) {
  return found.every((check) => check.tone !== "bad");
}

// Whether `draft` differs from `agent`, the one it was read from (null for a new one).
export function changed(draft, agent) {
  const base = agent ?? { name: "", zone: draft.zone, description: "", tools: draft.tools, instructions: "" };
  return draft.name !== base.name || draft.zone !== base.zone || draft.description !== base.description || draft.instructions !== base.instructions || JSON.stringify(draft.tools) !== JSON.stringify(base.tools);
}

// The words the search of the settings finds an agent by.
export function searchText(agent) {
  return `agents subagents ${agent.name} ${placeName(agent.zone)} ${agent.description}`.toLowerCase();
}
