// What the view « marketplace » of the page of the groups shows of the directory of plugins
// Claude Code keeps (`marketplace_catalog`): counts, filter, search, words. No browser needed.

export const REVIEWS = ["everyone", "anthropic", "partner", "none"];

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

// The plugins `review` keeps ("everyone" keeps all) whose name, short name, summary, publisher
// or repository holds every word of `query`, in the order of the directory.
export function filtered(plugins, { review = "everyone", query = "" } = {}) {
  const words = folded(query).split(/\s+/).filter(Boolean);
  return plugins.filter((plugin) => {
    if (review !== "everyone" && plugin.review !== review) return false;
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
  const names = [
    ...inside.skills.map((name) => `skill ${name}`),
    ...inside.commands.map((name) => `command ${name}`),
    ...inside.agents.map((name) => `agent ${name}`),
  ];
  if (names.length) lines.push({ title: "gives", items: names });
  return lines;
}

// The groups that hold the plugin `slug`, from the plugins kindric added.
export function groupsHolding(installed, slug) {
  return installed.filter((entry) => entry.slug === slug).map((entry) => entry.group);
}
