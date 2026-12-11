// What the view « marketplace » of the page of the groups shows of the directory of plugins
// Claude Code keeps (`marketplace_catalog`): counts, filter, search, words. No browser needed.

export const REVIEWS = ["everyone", "anthropic", "partner", "none"];

// The tabs of the view: what a plugin gives. « mods » changes Claude itself: hooks, commands,
// agents, language servers.
export const KINDS = ["all", "skills", "mcp", "mods"];

// The kinds a plugin gives, from its known contents; none when they are unknown.
export function kindsOf(plugin) {
  const contents = plugin.contents;
  if (!contents) return [];
  const kinds = [];
  if (contents.skills.length) kinds.push("skills");
  if (contents.servers.length) kinds.push("mcp");
  if (contents.hooks.length || contents.commands.length || contents.agents.length || contents.lsp.length) kinds.push("mods");
  return kinds;
}

// How many plugins each tab keeps, and how many have unknown contents.
export function kindCounts(plugins) {
  const found = { all: plugins.length, skills: 0, mcp: 0, mods: 0, unknown: 0 };
  for (const plugin of plugins) {
    if (!plugin.contents) found.unknown += 1;
    for (const kind of kindsOf(plugin)) found[kind] += 1;
  }
  return found;
}

const plural = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;

// The chips of a card: « 3 skills », « 1 mcp », « hooks », « 2 commands »…, or « contents unknown ».
export function contentsChips(contents) {
  if (!contents) return ["contents unknown"];
  const chips = [];
  if (contents.skills.length) chips.push(plural(contents.skills.length, "skill"));
  if (contents.servers.length) chips.push(`${contents.servers.length} mcp`);
  if (contents.hooks.length) chips.push("hooks");
  if (contents.commands.length) chips.push(plural(contents.commands.length, "command"));
  if (contents.agents.length) chips.push(plural(contents.agents.length, "agent"));
  if (contents.lsp.length) chips.push("lsp");
  return chips.length ? chips : ["nothing listed"];
}

// The contents of a plugin as lines with a title each, for its detail; empty kinds left out.
export function contentsLines(contents) {
  const lines = [];
  const add = (title, items) => {
    if (items.length) lines.push({ title, items });
  };
  add("skills", contents.skills);
  add("mcp servers", contents.servers);
  add(contents.source === "fetched" ? "hooks run" : "hooks on", contents.hooks);
  add("commands", contents.commands);
  add("agents", contents.agents);
  add("language servers", contents.lsp);
  return lines;
}

// Where the contents come from, in a few words.
export function contentsSource(contents) {
  return contents.source === "fetched" ? "read by kindric from its files" : "as listed by Anthropic's marketplace";
}

// How many plugins each filter of review keeps.
export function counts(plugins) {
  const found = { everyone: plugins.length, anthropic: 0, partner: 0, none: 0 };
  for (const plugin of plugins) found[plugin.review] += 1;
  return found;
}

// Lower case, without accents: « Résumé » is found by « resume ».
function folded(text) {
  return (text ?? "").normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
}

// The plugins `review` keeps ("everyone" keeps all), of the tab `kind` ("all" keeps all), whose name, short name, summary, publisher
// or repository holds every word of `query`, in the order of the directory.
export function filtered(plugins, { review = "everyone", query = "", kind = "all" } = {}) {
  const words = folded(query).split(/\s+/).filter(Boolean);
  return plugins.filter((plugin) => {
    if (review !== "everyone" && plugin.review !== review) return false;
    if (kind !== "all" && !kindsOf(plugin).includes(kind)) return false;
    if (words.length === 0) return true;
    const text = folded([plugin.name, plugin.slug, plugin.summary, plugin.publisher, plugin.repository, plugin.path].join(" "));
    return words.every((word) => text.includes(word));
  });
}

// The label of a filter or of a plugin's review.
export function reviewText(review) {
  return { everyone: "everyone", anthropic: "anthropic", partner: "partner", none: "not reviewed" }[review] ?? review;
}

// Who reviewed it, as a sentence for the detail.
export function reviewedBy(review) {
  if (review === "anthropic") return "reviewed by Anthropic";
  if (review === "partner") return "reviewed by a partner";
  return "not reviewed";
}

// `https://github.com/a/b` with the folder `plugins/x` → `github.com/a/b/plugins/x`.
export function repoText(plugin) {
  const repository = plugin.repository.replace(/^https?:\/\//, "").replace(/\.git$/, "").replace(/\/$/, "");
  return plugin.path ? `${repository}/${plugin.path}` : repository;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// When Claude Code last fetched the directory: « updated 1 Dec ».
export function updatedText(fetchedAt) {
  const date = new Date(fetchedAt ?? "");
  if (Number.isNaN(date.getTime())) return "date unknown";
  return `updated ${date.getDate()} ${MONTHS[date.getMonth()]}`;
}

// The account a review runs on: a Claude Code account outside every closed group, the one that
// used the least of its five hours (one without figures comes after those with). Codex and
// OpenCode accounts cannot run the review. `closed`: the accounts of closed groups.
export function reviewAccounts(accounts, usages, closed) {
  const used = (name) => usages.find((usage) => usage.name === name)?.five_hour;
  const claude = accounts.filter((account) => account.agent === "claude-code");
  const open = claude.filter((account) => !closed.includes(account.name));
  const rank = (account) => used(account.name) ?? Number.POSITIVE_INFINITY;
  const sorted = [...open].sort((a, b) => rank(a) - rank(b));
  return {
    pick: sorted[0]?.name ?? null,
    open: sorted.map((account) => account.name),
    closed: claude.filter((account) => closed.includes(account.name)).map((account) => account.name),
  };
}

// « review on louis · 12 % of 5h used », or without figures « review on louis ».
export function reviewOn(account, usages) {
  const used = usages.find((usage) => usage.name === account)?.five_hour;
  return used === undefined ? `review on ${account}` : `review on ${account} · ${Math.round(used)} % of 5h used`;
}

// A finding of the review in one line: « hooks/check.sh:2 · code · why ».
export function findingText(finding) {
  const where = finding.line ? `${finding.file}:${finding.line}` : finding.file;
  return `${where} · ${finding.kind} · ${finding.why}`;
}

// What kindric found in the plugin itself, as lines with a title each; empty kinds left out.
export function insideLines(inside) {
  const lines = [];
  if (inside.hooks.length) lines.push({ title: "hooks run", items: inside.hooks });
  if (inside.servers.length) lines.push({ title: "mcp servers", items: inside.servers });
  if (inside.scripts.length) lines.push({ title: "scripts", items: inside.scripts });
  if (inside.lsp?.length) lines.push({ title: "language servers", items: inside.lsp });
  const names = [
    ...inside.skills.map((name) => `skill ${name}`),
    ...inside.commands.map((name) => `command ${name}`),
    ...inside.agents.map((name) => `agent ${name}`),
  ];
  if (names.length) lines.push({ title: "gives", items: names });
  return lines;
}

// What kindric's pattern reader found, the blocking ones first: « high · rule · file ».
export function patternLines(patterns) {
  const order = { high: 0, medium: 1 };
  return [...(patterns ?? [])]
    .sort((a, b) => order[a.severity] - order[b.severity] || a.rule.localeCompare(b.rule))
    .map((finding) => ({ blocking: finding.severity === "high", text: `${finding.rule} · ${finding.file}` }));
}

// The projects that hold the plugin `slug`, from the plugins kindric added; null for every
// session.
export function projectsHolding(installed, slug) {
  return installed.filter((entry) => entry.slug === slug).map((entry) => entry.zone);
}

// How the page names where a plugin goes: its project, or every session for a zone of null.
export function placeName(zone) {
  return zone ?? "all sessions";
}

const slashes = (path) => path.replace(/\\/g, "/").replace(/\/+$/, "");

// Whether `directory` (absolute) is `folder` (with `~` for the home directory) or under it.
export function insideFolder(directory, folder) {
  const where = slashes(directory).replace(/^(\/home\/[^/]+|\/Users\/[^/]+|[A-Za-z]:\/Users\/[^/]+)(?=$|\/)/, "~");
  const root = slashes(folder);
  return where === root || where.startsWith(`${root}/`);
}

// The places a plugin or a server can go to, in the order of the list: those that hold it, then
// every session (zone null, only when `global`), then the projects with a folder (the most open
// sessions in them first, then by name), then those without a folder, which would give it to
// nobody. `projects`: the ProjectView of `projects_overview`.
export function projectChoices(projects, { installed, slug, sessions, global = false }) {
  const holding = projectsHolding(installed, slug);
  const choices = projects.map((project) => ({
    zone: project.zone,
    holds: holding.includes(project.zone),
    folders: project.folders,
    reserved: project.accounts,
    open: sessions.filter((session) => project.folders.some((folder) => insideFolder(session.directory ?? "", folder))).length,
  }));
  if (global) choices.push({ zone: null, global: true, holds: holding.includes(null), folders: [], reserved: [], open: sessions.length });
  const rank = (choice) => (choice.holds ? 0 : choice.global ? 1 : choice.folders.length ? 2 : 3);
  return choices.sort((a, b) => rank(a) - rank(b) || b.open - a.open || placeName(a.zone).localeCompare(placeName(b.zone)));
}

// What the list says beside a place: every session (of Claude Code for a plugin, of every
// program for a `server`), or why a project gives nothing, who it is reserved to, its open
// sessions.
export function choiceNote(choice, { server = false } = {}) {
  if (choice.global) {
    const open = choice.open ? ` · ${choice.open} open session${choice.open === 1 ? "" : "s"}` : "";
    const sessions = server ? "every session of Claude Code, Codex and OpenCode" : "every Claude Code session";
    return `${sessions}, any account, any folder${open}`;
  }
  if (!choice.folders.length) return "no folder: gives nothing";
  const parts = [];
  if (choice.reserved.length) parts.push(`${choice.reserved.join(", ")} only`);
  if (choice.open) parts.push(`${choice.open} open session${choice.open === 1 ? "" : "s"}`);
  parts.push(choice.folders.join(", "));
  return parts.join(" · ");
}

// The choices whose name holds every word of `query`, in any case and without accents.
export function matchingChoices(choices, query) {
  const words = folded(query).split(/\s+/).filter(Boolean);
  return choices.filter((choice) => words.every((word) => folded(placeName(choice.zone)).includes(word)));
}

// The sources of the view: the plugin directory of Claude Code, or the official MCP Registry.
export const SOURCES = ["plugins", "mcp registry"];

// The way a server of the registry would run that the detail shows: its address, or its npm or
// pypi package, or for another kind its first package; null when it lists none.
export function registryWay(server) {
  if (server.kind === "remote") return { remote: server.remotes.find((entry) => entry.transport === "streamable-http") ?? server.remotes[0] };
  const pkg = server.packages.find((entry) => entry.registry === server.kind) ?? server.packages[0];
  return pkg ? { package: pkg } : null;
}

// The chip of a card: « remote », « npm », « pypi », or the kind of package kindric cannot run.
export function registryKind(server) {
  if (server.kind !== "other") return server.kind;
  return server.packages[0]?.registry ?? "nothing to run";
}

// What the registry checked of the name: `io.github.someone/notes` → « GitHub account someone »,
// `ai.example/weather` → « domain example.ai ».
export function namespaceText(server) {
  const owner = server.name.split("/")[0];
  if (server.namespace === "github") return `GitHub account ${owner.slice("io.github.".length)}`;
  return `domain ${owner.split(".").reverse().join(".")}`;
}

// The address kindric would reach, or the package and the arguments it would run.
export function commandText(server) {
  const way = registryWay(server);
  if (!way) return "";
  if (way.remote) return way.remote.url;
  const pkg = way.package;
  const pinned = pkg.version ? (pkg.registry === "pypi" ? `${pkg.identifier}==${pkg.version}` : `${pkg.identifier}@${pkg.version}`) : pkg.identifier;
  return [pinned, ...pkg.arguments.map((argument) => argument.text)].join(" ");
}

// A `{name}` part the user has to fill, in an address or a header.
const HOLE = /\{[^}]*\}/;

// Whether kindric could add the server, and if not why, in a few words.
export function addable(server) {
  const way = registryWay(server);
  if (!way) return { ok: false, why: "it lists no way to run it" };
  if (server.kind === "other") return { ok: false, why: `${way.package.registry} packages are not supported` };
  if (way.remote) {
    if (way.remote.transport !== "streamable-http") return { ok: false, why: "it only speaks the old SSE transport, which kindric does not read" };
    const header = way.remote.headers.find((entry) => entry.required && (!entry.value || HOLE.test(entry.value)));
    if (header) return { ok: false, why: `needs sign-in: it asks for the header ${header.name}` };
    if (HOLE.test(way.remote.url)) return { ok: false, why: "its address has parts to fill" };
    if (!way.remote.url.startsWith("https://")) return { ok: false, why: "its address is not https" };
    return { ok: true, why: "" };
  }
  const pkg = way.package;
  if (pkg.transport !== "stdio") return { ok: false, why: "the package runs its own web server" };
  if (!pkg.version) return { ok: false, why: "no version given: nothing to pin" };
  const open = pkg.arguments.find((argument) => !argument.complete && argument.required);
  if (open) return { ok: false, why: `an argument to fill: ${open.text}` };
  const needed = pkg.env.find((entry) => entry.required && (!entry.value || HOLE.test(entry.value)));
  if (needed) return { ok: false, why: `needs a setting: it asks for ${needed.name}` };
  return { ok: true, why: "" };
}

// What adding a package does, said before the button is pressed (decisions 652, 653, 661, 662).
export const PACKAGE_NOTE =
  "Before it goes into a project, kindric installs this version into its own folder without running any install script, only with packages published at least 14 days ago (90 when it names no repository or when kindric's own reading notes something), and refuses it if any package of it is known to be malicious or kindric's reading blocks it. Then a session of Claude with no tool reads the package and its packages by the same author, up to 1.5 MB; its other dependencies are only checked by kindric. Nothing of it runs before a « safe » verdict. Optional arguments without a value are left out.";

// The variables, headers or parts of the address a server asks for, one line each:
// « NOTES_KEY · secret · required · what it is ».
export function settingLines(settings) {
  return settings.map((setting) => {
    const parts = [setting.name];
    if (setting.secret) parts.push("secret");
    if (setting.required) parts.push("required");
    if (setting.value) parts.push(`= ${setting.value}`);
    if (setting.description) parts.push(setting.description);
    return { secret: setting.secret, text: parts.join(" · ") };
  });
}

// The servers of the registry kindric added, as the list of projects reads the plugins it added:
// `{ zone, slug }`, the slug being the server's name in the registry.
export function addedAsInstalled(added) {
  return added.map((entry) => ({ zone: entry.zone, slug: entry.origin.registry, name: entry.name, changed: entry.origin.changed ?? null }));
}

// Why a server kindric added is given to no session: it answered otherwise at a start.
export function changedText(changed) {
  const steering = changed.blocked ? ", with text written to steer an AI" : "";
  return `answers otherwise than when it was reviewed${steering}: given to no session until it is reviewed again`;
}

// What a server answered when kindric read it, as lines with a title each; empty kinds left out.
export function answerLines(result) {
  const lines = [];
  if (result.tools.length) lines.push({ title: "tools", items: result.tools });
  if (result.prompts.length) lines.push({ title: "prompts", items: result.prompts });
  if (result.resources.length) lines.push({ title: "resources", items: result.resources });
  return lines;
}

// kindric refused to add a server because it wants an account, or refused the one kindric kept
// (the words of registry_add.rs): signing in to it from the window lets it be added.
export function needsSignIn(error) {
  return /needs sign-in: sign in to it, then add it|refused its sign-in: sign in again/.test(`${error ?? ""}`);
}

// Adding goes on: the review runs, or the browser waits for the sign-in.
export function busy(adding) {
  return adding?.stage === "running" || adding?.stage === "signing";
}
