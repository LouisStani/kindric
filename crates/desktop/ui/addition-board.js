// What kindric's window « a session wants to add » shows, without the page (decisions 700, 722,
// 726): the facts of the server or the plugin, the place offered first, and the outcome given
// back to the session.

import { commandText, contentsChips, insideFolder, namespaceText, placeName, reviewedBy } from "./marketplace-board.js";

const GENERIC = ["mcp", "mcp-server", "server"];

// The name sessions call a server by, as kindric writes it (`server_key` in registry_add.rs): the
// last part of its name in the registry, or who publishes it when that part says nothing, in lower
// case, with « - » for anything but letters, digits, « - » and « _ ». `ai.example/Weather.Now` →
// `weather-now`, `com.example.mcp/mcp` → `example`.
export function serverKey(name) {
  const parts = name.toLowerCase().split("/");
  const last = parts.pop();
  const told = (part) => part && !GENERIC.includes(part);
  const part = told(last) ? last : (parts.join("/").split(".").reverse().find(told) ?? last);
  return part.replace(/[^a-z0-9_-]/g, "-");
}

// The facts of what the session asks for, label and value, as the marketplace shows them.
export function facts(request) {
  if (request.kind === "server") {
    const server = request.entry;
    const kind = server.kind === "remote" ? "MCP server, remote" : `MCP server, ${server.kind} package`;
    return [
      { label: "kind", value: kind },
      { label: "from", value: "official MCP Registry" },
      { label: "name", value: `${server.name} → ${serverKey(server.name)} in sessions` },
      { label: server.kind === "remote" ? "address" : "runs", value: commandText(server) },
      { label: "checked", value: namespaceText(server) },
    ];
  }
  const plugin = request.entry;
  return [
    { label: "kind", value: "plugin" },
    { label: "from", value: `marketplace · ${reviewedBy(plugin.review)}` },
    { label: "name", value: plugin.slug },
    { label: "holds", value: contentsChips(plugin.contents).join(" · ") },
  ];
}

// `~/Dev/Proj/kindric` for a folder under the home directory.
export function homeShort(directory) {
  return directory.replace(/^(\/home\/[^/]+|\/Users\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=$|[/\\])/, "~");
}

// The line above the title: the session (its short id when known), its account and its folder.
export function whoLine(request, sessions) {
  const session = sessions.find((row) => row.session_id === request.session_id);
  const id = session?.short_id ?? request.session_id.slice(0, 8);
  return `session ${id} · ${request.account} · ${homeShort(request.cwd)}`;
}

// Whether the sessions of `account` get what a place holds, as kindric gives a project at launch:
// every session always, a reserved project when it names the account, another one unless the
// account is in a closed group (`closed`, the accounts of those).
export function receives(choice, account, closed) {
  if (choice.global) return true;
  return choice.reserved.length ? choice.reserved.includes(account) : !closed.includes(account);
}

// The places in the order of the window: the projects whose folder holds the session's, the
// closest first, then every session, then the other projects as the marketplace ranks them.
export function ordered(choices, cwd) {
  const depth = (choice) => Math.max(-1, ...choice.folders.filter((folder) => insideFolder(cwd, folder)).map((folder) => folder.length));
  const mine = choices.filter((choice) => !choice.global && depth(choice) >= 0).sort((a, b) => depth(b) - depth(a));
  const everywhere = choices.filter((choice) => choice.global);
  return [...mine, ...everywhere, ...choices.filter((choice) => !mine.includes(choice) && !choice.global)];
}

// The place offered first: the closest project holding the session's folder, else every session.
export function firstChoice(choices, cwd) {
  return ordered(choices, cwd)[0] ?? null;
}

// The steps of the review, as the marketplace runs them for this kind.
export function reviewSteps(request, account) {
  const reader = `sonnet reads it, on ${account}`;
  if (request.kind === "plugin") return ["git fetches it at its listed commit", "pattern reader", reader];
  if (request.entry.kind === "remote") return ["asks the server what it offers", "pattern reader", reader];
  return ["installs the package without running it", "checks it against known malicious packages", "pattern reader", reader];
}

// What the session is told once the review is over, from what adding answered.
export function outcomeOf(result, zone) {
  if (result.installed) return { kind: "added", place: placeName(zone) };
  return { kind: "flagged", summary: result.verdict.summary };
}

// Who gets it from now on, for the window « added ».
export function addedNote(request, zone, signedIn = false) {
  const who = request.kind === "server" && !signedIn ? "Claude Code, Codex and OpenCode sessions" : "Claude Code sessions";
  return zone ? `${who} started in a folder of ${zone} get it from their next start.` : `${who} get it from their next start, any account, any folder.`;
}
