// What the category « agents » of the settings shows of `agents_list` (Rust, kindric-accounts'
// agents.rs): where each agent goes, what each agent of the sessions gets of it, its role, and
// the checks on what is being written. No browser needed.

// What an agent may do, as a list of Claude Code's tools: the page offers these three.
export const ROLES = [
  { id: "read", label: "reads only", tools: ["Read", "Grep", "Glob"] },
  { id: "edit", label: "edits files", tools: ["Read", "Grep", "Glob", "Edit", "Write"] },
  { id: "run", label: "runs commands", tools: ["Read", "Grep", "Glob", "Edit", "Write", "Bash"] },
];

// The models an agent may be given in Claude Code, by their alias; none is the model of the session.
export const MODELS = ["sonnet", "opus", "haiku", "fable"];

const NAME = /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}$/;
// Below this, a description seldom says when to call the agent.
const SHORT = 30;

// The choices of the menu « model »: the model of the session, the aliases, and the model of the
// file when it is none of them, kept « as written ». Each { value, label }, value null for the session.
export function modelChoices(model) {
  const choices = [{ value: null, label: "same as the session" }, ...MODELS.map((alias) => ({ value: alias, label: alias }))];
  if (model && !MODELS.includes(model)) choices.push({ value: model, label: `${model} (as written)` });
  return choices;
}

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

// What a role adds to the one before it, under its name: « + Edit, Write ».
export function roleAdds(role, custom) {
  if (role === "all") return "and MCP servers";
  if (role === "custom") return custom.join(", ");
  const index = ROLES.findIndex((found) => found.id === role);
  const before = ROLES[index - 1]?.tools ?? [];
  return `${index > 0 ? "+ " : ""}${ROLES[index].tools.filter((tool) => !before.includes(tool)).join(", ")}`;
}

// The tools of a role, or null for every tool.
export function toolsOf(role, custom) {
  if (role === "all") return null;
  if (role === "custom") return custom;
  return ROLES.find((found) => found.id === role)?.tools ?? null;
}

// What each agent of the sessions gets of an agent: "given" or "trust" (Codex, only in a project
// it trusts). Those of every session go to all three.
export function reachOf(agent) {
  if (agent.zone === null) return { claude: "given", codex: "given", opencode: "given" };
  return { claude: "given", codex: "trust", opencode: "given" };
}

// What a session started in `zone` gets of an agent of that place, in words: a line each for
// Claude Code, Codex and OpenCode, with its tone (reachOf).
export function reachLines(zone) {
  if (zone === null) {
    return [
      { tone: "given", agent: "Claude Code", text: "every session" },
      { tone: "given", agent: "Codex", text: "every session" },
      { tone: "given", agent: "OpenCode", text: "every session, but those of an account that shares your own folder of OpenCode agents" },
    ];
  }
  const sessions = `sessions started in a folder of ${zone}`;
  return [
    { tone: "given", agent: "Claude Code", text: sessions },
    { tone: "trust", agent: "Codex", text: `${sessions}, once Codex trusts the folder` },
    { tone: "given", agent: "OpenCode", text: sessions },
  ];
}

// The agents of all sessions that the sessions of the project `zone` get: those its own agents
// do not hide by having the same name.
export function inheritedIn(agents, zone) {
  return agents.filter((agent) => agent.zone === null && !agents.some((own) => own.zone === zone && own.name === agent.name));
}

// The projects that give their own agent in place of `agent`, one of all sessions.
export function givesOwnInstead(agent, agents) {
  if (agent.zone !== null) return [];
  return agents.filter((own) => own.zone !== null && own.name === agent.name).map((own) => own.zone);
}

// Why `agent` cannot go to `zone` (null for all sessions), or null when it can.
export function moveRefusal(agent, zone, agents) {
  if (agent.zone === zone) return `${agent.name} is already in ${placeName(zone)}`;
  if (agents.some((other) => other !== agent && other.zone === zone && other.name === agent.name)) return `${placeName(zone)} already has an agent named ${agent.name}`;
  return null;
}

// Whether Codex runs an agent with `tools` read-only, as Rust writes it: a list with no tool that
// writes and no Bash (`Bash(git:*)` is Bash).
export function codexReadOnly(tools) {
  if (!tools) return false;
  const bare = tools.map((tool) => tool.split("(")[0].trim());
  return !bare.some((tool) => ["Write", "Edit", "MultiEdit", "NotebookEdit", "Bash"].includes(tool));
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
  if (draft.zone !== null) found.push({ tone: "note", text: "Codex reads it only in a project you trust" });
  if (draft.tools) found.push({ tone: "note", text: codexReadOnly(draft.tools) ? "Codex: read-only, its sandbox (not tool by tool)" : "Codex: its tools are not limited (Codex has no such field)" });
  if (draft.model) found.push({ tone: "note", text: `model ${draft.model}: Claude Code only, Codex and OpenCode keep their own` });
  if (draft.others?.length) found.push({ tone: "note", text: `${draft.others.join(", ")}: kept, for Claude Code only` });
  return found;
}

// Whether `found` lets the draft be saved.
export function savable(found) {
  return found.every((check) => check.tone !== "bad");
}

// Whether `draft` differs from `agent`, the one it was read from (null for a new one).
export function changed(draft, agent) {
  const base = agent ?? { name: "", zone: draft.zone, description: "", tools: draft.tools, model: null, instructions: "" };
  return draft.name !== base.name || draft.zone !== base.zone || draft.description !== base.description || draft.instructions !== base.instructions || JSON.stringify(draft.tools) !== JSON.stringify(base.tools) || (draft.model ?? null) !== (base.model ?? null);
}

// The lines of a try (`agent_try`): each request with the agent chosen, « good » when it is the
// agent being written, « bad » when another one or none would get it.
export function tryLines(result) {
  return result.choices.map((choice) => {
    const chosen = choice.agent ?? "none: the session does it itself";
    const good = choice.agent === result.expected;
    return { tone: good ? "good" : "bad", text: `« ${choice.request} » → ${chosen}${good ? "" : " · say it in the description"}` };
  });
}

// « 2 requests · haiku on louis · 0.0098 $ · a signal, not a proof ».
export function tryNote(result) {
  const count = result.choices.length;
  const cost = result.costUsd === null || result.costUsd === undefined ? "" : ` · ${result.costUsd.toFixed(4)} $`;
  return `${count} request${count === 1 ? "" : "s"} · haiku on ${result.account}${cost} · a signal, not a proof`;
}

// The account a try runs on: a Claude Code account outside every closed group (`isolated`), the
// one that used the least of its five hours, as the review of the marketplace.
export function tryAccount(accounts, usages) {
  const used = (name) => usages.find((usage) => usage.name === name)?.five_hour ?? Number.POSITIVE_INFINITY;
  const open = accounts.filter((account) => (account.agent ?? "claude-code") === "claude-code" && !account.isolated);
  return [...open].sort((a, b) => used(a.name) - used(b.name))[0]?.name ?? null;
}

// The words the search of the settings finds an agent by.
export function searchText(agent) {
  return `agents subagents ${agent.name} ${placeName(agent.zone)} ${agent.description}`.toLowerCase();
}

// Whether `agent` has every word of `search`, the words typed in the search of the page.
export function matchesSearch(agent, search) {
  const text = searchText(agent);
  return search.trim().toLowerCase().split(/\s+/).filter(Boolean).every((word) => text.includes(word));
}

// The agents put in a folder of the project `zone` (agents_found), which only the tool reading
// that folder gets.
export function folderAgentsIn(found, zone) {
  return found.filter((agent) => agent.zone === zone && agent.source.folder);
}

// The agents the mods of `zone` give it, null for those of all sessions.
export function modAgentsIn(found, zone) {
  return found.filter((agent) => agent.zone === zone && agent.source.mod);
}

const TOOL_NAMES = { claude: "Claude Code", codex: "Codex", opencode: "OpenCode" };

// Where an agent in a folder is, `~/Pro/.claude/agents`, and who gets it.
export function folderLine(agent, short = (path) => path) {
  const folder = agent.path.replace(/[/\\][^/\\]*$/, "");
  return `${short(folder)} · only ${TOOL_NAMES[agent.source.folder.tool] ?? agent.source.folder.tool} gets it`;
}

// The line of a place on its mods' agents: `also from mods: linter (lint), helper (kit)`.
export function modsLine(agents) {
  return agents.length ? `also from mods: ${agents.map((agent) => `${agent.name} (${agent.source.mod.name})`).join(", ")}` : "";
}
