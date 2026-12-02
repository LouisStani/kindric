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
