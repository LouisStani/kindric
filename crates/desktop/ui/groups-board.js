// What the page of the groups shows of `effective` (Rust, kindric-accounts): what kindric adds to a
// session of an account in a folder, item by item with where it comes from. No browser needed.

export const KINDS = ["skill", "mcp", "mod"];

const LETTERS = { "claude-code": "C", codex: "X", opencode: "O" };

export function agentLetter(agent) {
  return LETTERS[agent] ?? "?";
}

// `{ group: "all" }` → "group all"; a server another account shares → "shared by <account>".
export function originText(origin) {
  const [kind, name] = Object.entries(origin)[0] ?? ["", ""];
  if (kind === "neighbor") return `shared by ${name}`;
  return `${kind} ${name}`;
}

// The words of a state, and its tone: given, covered, trust or blocked.
export function stateText(state) {
  if (state === "given") return { text: "yes", tone: "given" };
  if (state === "needs-trust") return { text: "only if the folder is trusted in Codex", tone: "trust" };
  if (state.shadowed) return { text: `covered by ${originText(state.shadowed)}`, tone: "covered" };
  if (state.blocked !== undefined) return { text: `no: ${state.blocked}`, tone: "blocked" };
  return { text: "?", tone: "blocked" };
}

// The items, skills first, then servers, then mods, each kind in the order kindric gives them.
export function rows(effective) {
  return KINDS.flatMap((kind) => effective.items.filter((item) => item.kind === kind));
}

function namesOf(effective, kind) {
  const names = [];
  for (const item of effective.items) {
    const name = item.origin[kind];
    if (name !== undefined && !names.includes(name)) names.push(name);
  }
  return names;
}

// The zone of the session, its projects the deepest first, and the groups that give something.
export function summary(effective) {
  return { zone: effective.zone, projects: namesOf(effective, "project"), groups: namesOf(effective, "group") };
}

// What `other`, a session of another agent in the same folder, does not get as `mine` does: its
// items not given, and those `mine` gets that it does not have at all (the memory's skills and
// the mods, for Codex and OpenCode).
export function differences(mine, other) {
  const notGiven = other.items.filter((item) => item.state !== "given" && !item.state.shadowed);
  const has = (item) => other.items.some((theirs) => theirs.kind === item.kind && theirs.name === item.name);
  const missing = mine.items.filter((item) => item.state === "given" && !has(item));
  return { notGiven, missing };
}

// The first account of each agent but `agent`, in the order of `accounts` ({ name, agent }).
export function otherAgents(accounts, agent) {
  const seen = new Set([agent]);
  const found = [];
  for (const account of accounts) {
    if (seen.has(account.agent)) continue;
    seen.add(account.agent);
    found.push(account);
  }
  return found;
}

const AGENTS = [["claude", "claude-code"], ["codex", "codex"], ["opencode", "opencode"]];

// The letters of the agents that have an account, each with what it gets of a project's item:
// given, trust (Codex reads it only in a trusted folder) or no, with the reason.
export function reachLetters(reach) {
  return AGENTS.filter(([key]) => reach[key] !== null && reach[key] !== undefined).map(([key, agent]) => {
    const state = reach[key];
    const tone = state === "given" ? "given" : state === "needs-trust" ? "trust" : "no";
    return { letter: agentLetter(agent), agent, tone, text: stateText(state).text };
  });
}

// What a project tells under its name: the project it is in, and whom it is reserved to.
export function projectBadges(project) {
  const badges = [];
  if (project.parent) badges.push({ kind: "parent", text: `+ ${project.parent}` });
  if (project.accounts.length) badges.push({ kind: "reserved", text: `${project.accounts.join(", ")} only` });
  return badges;
}

// Why Codex and OpenCode get nothing of a project although it gives something, if that is so:
// the reason of the first item every one of them is refused.
export function linkWarning(project) {
  for (const item of project.items) {
    for (const key of ["codex", "opencode"]) {
      const state = item.reach[key];
      if (state && state.blocked && state.blocked.startsWith("the zone is not for")) return `Not linked for Codex and OpenCode: ${state.blocked}.`;
    }
  }
  return null;
}
