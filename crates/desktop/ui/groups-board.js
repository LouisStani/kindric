// What the page of the groups shows of `effective` (Rust, kindric-accounts): what kindric adds to a
// session of an account in a folder, item by item with where it comes from. No browser needed.

export const KINDS = ["skill", "mcp", "agent", "mod"];

const LETTERS = { "claude-code": "C", codex: "X", opencode: "O" };

export function agentLetter(agent) {
  return LETTERS[agent] ?? "?";
}

// `{ project: "game" }` → "project game"; "global", what every session gets → "all sessions".
export function originText(origin) {
  if (origin === "global") return "all sessions";
  const [kind, name] = Object.entries(origin)[0] ?? ["", ""];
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

// The items, skills first, then servers, agents and mods, each kind in the order kindric gives them.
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

// The zone of the session, and its projects the deepest first.
export function summary(effective) {
  return { zone: effective.zone, projects: namesOf(effective, "project") };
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

// What the sandbox of a project does to its sessions, under its switch. `windows`: what is not held
// there is said too.
export function sandboxNote(on, windows) {
  if (!on) return "kindric does not limit where its sessions write.";
  if (windows) {
    return "Its sessions of Claude Code change files only in the project, from the next new session. On Windows, shell commands are not held, nor are Codex and OpenCode.";
  }
  return "Its sessions write only in the project: from the next new session for Claude Code and Codex, at once for OpenCode. When something is refused, the session gives you the command to run.";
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

// "a", "a and b", "a, b and c".
export function listed(names) {
  if (names.length < 2) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

// What a new group made of `names` would do to them, said before it is made.
export function consequence(closed, names) {
  const who = listed(names);
  if (closed) return `closed: ${who} would leave every other group, all included, and be kept apart from the other accounts.`;
  return `open: ${who} would keep the groups they are in.`;
}

// The groups of each account, closed ones marked, as one text per account.
function membership(groups) {
  const of = new Map();
  for (const group of groups.groups) {
    for (const member of group.members) of.set(member, [...(of.get(member) ?? []), `${group.name}${group.closed ? " (closed)" : ""}`]);
  }
  return new Map([...of].map(([account, names]) => [account, names.sort().join(", ")]));
}

// The accounts whose groups are not the same in `after` as in `before`: their sessions get the
// change only once started again.
export function changedAccounts(before, after) {
  const was = membership(before);
  const is = membership(after);
  const accounts = new Set([...was.keys(), ...is.keys()]);
  return [...accounts].filter((account) => was.get(account) !== is.get(account)).sort();
}

// Of `accounts`, those with open sessions, and how many, in the order of `accounts`.
export function waitingSessions(accounts, sessions) {
  return accounts
    .map((account) => ({ account, count: sessions.filter((session) => session.account === account).length }))
    .filter((entry) => entry.count > 0);
}

// A change of the page (the `Change` of groups.rs) in words.
export function describe(change) {
  switch (change.action) {
    case "move": return `${change.account} moved from ${change.from} to ${change.to}`;
    case "also-add": return `${change.account} also added to ${change.to}`;
    case "remove": return `${change.account} taken out of ${change.from}`;
    case "create": return `group ${change.name} created, ${change.closed ? "closed" : "open"}, with ${listed(change.members) || "no account"}`;
    case "set-closed": return `group ${change.name} ${change.closed ? "closed" : "opened"}`;
    case "delete": return `group ${change.name} deleted`;
    default: return "groups changed";
  }
}

// The changes the page can still undo, the last on top: what each change left (`after`) and what
// was there before it (`before`).
export class UndoStack {
  constructor(limit = 50) {
    this.limit = limit;
    this.entries = [];
  }

  push(entry) {
    this.entries.push(entry);
    if (this.entries.length > this.limit) this.entries.shift();
  }

  pop() {
    return this.entries.pop() ?? null;
  }

  // Back on top, when undoing it was refused.
  restore(entry) {
    this.entries.push(entry);
  }

  get size() {
    return this.entries.length;
  }

  clear() {
    this.entries = [];
  }
}

// A home folder written `~`, as the folders are elsewhere in the page: `/home/<user>`,
// `/Users/<user>` (macOS) or `C:\Users\<user>` (Windows).
export function homeShort(directory) {
  return directory.replace(/^(\/home\/[^/]+|\/Users\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=$|[/\\])/, "~");
}

// An open session as the page lists it: its title, then its account and folder.
export function sessionChoice(session) {
  return { title: session.title, detail: `${session.account} · ${homeShort(session.directory)}` };
}
