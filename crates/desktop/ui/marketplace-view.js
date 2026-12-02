// The view « marketplace » of the page of the groups: the directory of plugins Claude Code keeps,
// to search, sort by what they give (skills, mcp, mods), filter by who reviewed them, and read
// one by one; and add one to a group once a
// session of Claude, without any tool, read it and found nothing wrong (decisions 615, 616).

import { waitingSessions } from "./groups-board.js";
import {
  KINDS,
  REVIEWS,
  contentsChips,
  contentsLines,
  contentsSource,
  counts,
  filtered,
  findingText,
  groupsHolding,
  insideLines,
  kindCounts,
  repoText,
  reviewAccounts,
  reviewOn,
  reviewText,
  reviewedBy,
  updatedText,
} from "./marketplace-board.js";

const { invoke } = window.__TAURI__.core;

// Cards laid at a time: the directory has thousands.
const PAGE = 60;

// How long a plugin with unknown contents stays picked before git fetches it: moving through
// the list with ↑ ↓ fetches nothing.
const READ_DELAY_MS = 700;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export class MarketplaceView {
  // `context()`: the accounts (`{ name, agent }`) and the open sessions of the window.
  constructor(section, { context }) {
    this.context = context;
    this.groups = [];
    this.installed = [];
    this.usages = [];
    // The plugin being added: its group, the account of the review, and how far it went.
    this.adding = null;
    this.section = section;
    this.search = section.querySelector(".market-search");
    this.reviews = section.querySelector(".market-reviews");
    this.kinds = section.querySelector(".market-kinds");
    this.kindsNote = section.querySelector(".market-kinds-note");
    this.kind = "all";
    // Plugins whose contents git fetches: id → "reading" or the error. Each is tried once.
    this.reading = new Map();
    this.readTimer = null;
    this.readId = null;
    this.source = section.querySelector(".market-source");
    this.list = section.querySelector(".market-list");
    this.detail = section.querySelector(".market-detail");
    this.catalog = null;
    this.review = "everyone";
    this.shown = PAGE;
    this.picked = 0;
    this.search.addEventListener("input", () => {
      this.shown = PAGE;
      this.picked = 0;
      this.render();
    });
    section.addEventListener("keydown", (event) => this.onKey(event));
  }

  // Reads the directory once; Claude Code refreshes it, kindric only reads it. The groups, the
  // plugins already added and the use of the accounts are read each time.
  async show() {
    if (!this.catalog) {
      this.list.replaceChildren(element("p", "muted", "reading the plugin directory…"));
      try {
        this.catalog = await invoke("marketplace_catalog");
      } catch (error) {
        this.list.replaceChildren(element("p", "market-error", `${error}`));
        return;
      }
    }
    const names = this.context().accounts.map((account) => account.name);
    const [groups, installed, usages] = await Promise.all([
      invoke("groups_overview").catch(() => []),
      invoke("marketplace_installed").catch(() => []),
      invoke("account_usage", { accounts: names }).catch(() => []),
    ]);
    this.groups = groups;
    this.installed = installed;
    this.usages = usages;
    this.render();
  }

  found() {
    return filtered(this.catalog.plugins, { review: this.review, query: this.search.value, kind: this.kind });
  }

  render() {
    const plugins = this.catalog.plugins;
    const tally = counts(plugins);
    this.reviews.replaceChildren(
      ...REVIEWS.map((review) => {
        const button = element("button", "groups-view market-review", reviewText(review));
        button.type = "button";
        button.setAttribute("aria-selected", String(review === this.review));
        button.append(element("span", "market-count", String(tally[review])));
        button.addEventListener("click", () => {
          this.review = review;
          this.shown = PAGE;
          this.picked = 0;
          this.render();
        });
        return button;
      }),
    );
    const kinds = kindCounts(plugins);
    this.kinds.replaceChildren(
      ...KINDS.map((kind) => {
        const button = element("button", "groups-view", kind);
        button.type = "button";
        button.setAttribute("role", "tab");
        button.setAttribute("aria-selected", String(kind === this.kind));
        button.append(element("span", "market-count", String(kinds[kind])));
        button.addEventListener("click", () => {
          this.kind = kind;
          this.shown = PAGE;
          this.picked = 0;
          this.render();
        });
        return button;
      }),
    );
    this.kindsNote.textContent = this.kind === "all" ? "" : `${kinds.all - kinds.unknown} of ${kinds.all} have known contents: open a plugin in « all » to read its own`;
    this.source.textContent = `claude plugin directory · ${updatedText(this.catalog.fetchedAt)}`;
    if (this.catalog.problem) {
      this.list.replaceChildren(element("p", "muted", this.catalog.problem));
      this.detail.replaceChildren();
      return;
    }
    const found = this.found();
    this.picked = Math.min(this.picked, Math.max(found.length - 1, 0));
    const cards = found.slice(0, this.shown).map((plugin, index) => this.card(plugin, index));
    if (found.length === 0) cards.push(element("p", "muted", "No plugin matches."));
    if (found.length > this.shown) {
      const more = element("button", "market-more", `show ${Math.min(PAGE, found.length - this.shown)} more · ${this.shown} of ${found.length}`);
      more.type = "button";
      more.addEventListener("click", () => {
        this.shown += PAGE;
        this.render();
      });
      cards.push(more);
    } else if (found.length) {
      cards.push(element("p", "muted market-end", `${found.length} of ${plugins.length}`));
    }
    this.list.replaceChildren(...cards);
    this.renderDetail(found[this.picked]);
  }

  card(plugin, index) {
    const card = element("div", index === this.picked ? "market-card selected" : "market-card");
    card.setAttribute("role", "option");
    card.setAttribute("aria-selected", String(index === this.picked));
    const head = element("div", "market-card-head");
    head.append(element("strong", "", plugin.name), element("span", "market-repo", repoText(plugin)), element("span", `market-badge market-badge-${plugin.review}`, reviewText(plugin.review)));
    const chips = element("div", "market-chips");
    for (const text of contentsChips(plugin.contents)) chips.append(element("span", plugin.contents ? "market-chip" : "market-chip market-chip-unknown", text));
    card.append(head, element("p", "market-summary", plugin.summary), chips);
    card.addEventListener("click", () => {
      this.picked = index;
      if (this.adding?.stage !== "running") this.adding = null;
      this.render();
    });
    return card;
  }

  renderDetail(plugin) {
    if (!plugin) {
      this.detail.replaceChildren();
      return;
    }
    const title = element("h2", "", plugin.name);
    if (plugin.version) title.append(element("span", "muted market-version", plugin.version));
    const lines = [title];
    if (plugin.publisher) lines.push(element("p", "muted", `by ${plugin.publisher}`));
    lines.push(element("p", "market-repo", `${repoText(plugin)} · ${reviewedBy(plugin.review)} · commit ${plugin.commit.slice(0, 7)}`));
    lines.push(element("p", "", plugin.summary));
    lines.push(element("p", "muted", plugin.claudeCode ? "made for Claude Code" : "not listed for Claude Code: made for Claude's other apps"));
    if (plugin.documentation) lines.push(element("p", "muted market-repo", `documentation: ${plugin.documentation}`));
    lines.push(this.holds(plugin));
    lines.push(this.addTo(plugin));
    const adding = this.adding?.id === plugin.id ? this.adding : null;
    if (adding?.stage === "confirm") lines.push(this.confirm(plugin, adding));
    if (adding?.stage === "running") lines.push(element("p", "groups-note", `fetching it, then ${reviewOn(adding.account, this.usages)}: a minute or two`));
    if (adding?.stage === "done") lines.push(...this.outcome(adding));
    if (!adding) lines.push(element("p", "groups-note", "Before it goes into a group, a session of Claude with no tool reads every file of it, looking for prompt injection and suspicious code. Nothing is added unless it finds none."));
    this.detail.replaceChildren(...lines);
  }

  // What the plugin holds; unknown, git fetches it once it stays picked a moment.
  holds(plugin) {
    const box = element("div", "market-inside");
    if (plugin.contents) {
      box.append(element("h3", "", plugin.contents.source === "fetched" ? "what kindric found in it" : "what it holds"));
      const lines = contentsLines(plugin.contents);
      for (const line of lines) box.append(element("p", "", `${line.title}: ${line.items.join(" · ")}`));
      if (lines.length === 0) box.append(element("p", "", "nothing listed"));
      box.append(element("p", "muted", contentsSource(plugin.contents)));
      return box;
    }
    const state = this.reading.get(plugin.id);
    box.append(element("h3", "", "what it holds"));
    if (state === undefined) {
      box.append(element("p", "muted", "unknown: git fetches it in a moment, without adding it"));
      this.readSoon(plugin);
    } else if (state === "reading") {
      box.append(element("p", "muted", "reading what it holds…"));
    } else {
      box.append(element("p", "market-error", `cannot read it: ${state}`));
    }
    return box;
  }

  readSoon(plugin) {
    if (this.readId === plugin.id) return;
    clearTimeout(this.readTimer);
    this.readId = plugin.id;
    this.readTimer = setTimeout(() => {
      this.readId = null;
      if (this.found()[this.picked]?.id === plugin.id && !this.section.hidden) this.read(plugin);
    }, READ_DELAY_MS);
  }

  async read(plugin) {
    this.reading.set(plugin.id, "reading");
    this.render();
    try {
      plugin.contents = await invoke("marketplace_contents", { id: plugin.id });
      this.reading.delete(plugin.id);
    } catch (error) {
      this.reading.set(plugin.id, `${error}`);
    }
    this.render();
  }

  // A chip per group: ✓ with × to take it out where it is, a button to add it elsewhere.
  addTo(plugin) {
    const row = element("div", "market-add");
    row.append(element("span", "muted", "add to"));
    const holding = groupsHolding(this.installed, plugin.slug);
    for (const group of this.groups) {
      if (holding.includes(group.name)) {
        const chip = element("span", "market-group market-group-in", `✓ ${group.name}`);
        const out = element("button", "groups-more", "×");
        out.type = "button";
        out.setAttribute("aria-label", `take ${plugin.name} out of ${group.name}`);
        out.addEventListener("click", () => this.takeOut(plugin, group.name));
        chip.append(out);
        row.append(chip);
        continue;
      }
      const button = element("button", "market-group", group.name);
      button.type = "button";
      button.disabled = this.adding?.stage === "running";
      button.addEventListener("click", () => {
        const { accounts } = this.context();
        const closed = this.groups.filter((other) => other.closed).flatMap((other) => other.members.map((member) => member.name));
        this.adding = { id: plugin.id, group: group.name, account: reviewAccounts(accounts, this.usages, closed).pick, stage: "confirm", others: false };
        this.render();
      });
      row.append(button);
    }
    if (this.groups.length === 0) row.append(element("span", "muted", "no group"));
    return row;
  }

  // Which account reviews it, changeable in one click; the accounts of closed groups behind
  // « other accounts… ».
  confirm(plugin, adding) {
    const box = element("div", "market-confirm");
    const { accounts } = this.context();
    const closed = this.groups.filter((group) => group.closed).flatMap((group) => group.members.map((member) => member.name));
    const choice = reviewAccounts(accounts, this.usages, closed);
    if (!adding.account) {
      box.append(element("p", "market-error", "No Claude Code account outside a closed group can review it: add one, or pick an account below."));
    } else {
      box.append(element("p", "", `${reviewOn(adding.account, this.usages)}, then add to ${adding.group}`));
    }
    const chips = element("div", "market-accounts");
    const names = adding.others ? [...choice.open, ...choice.closed] : choice.open;
    for (const name of names) {
      const chip = element("button", "groups-account", name);
      chip.type = "button";
      chip.setAttribute("aria-pressed", String(name === adding.account));
      chip.addEventListener("click", () => {
        adding.account = name;
        this.render();
      });
      chips.append(chip);
    }
    if (!adding.others && choice.closed.length) {
      const more = element("button", "market-more", "other accounts…");
      more.type = "button";
      more.addEventListener("click", () => {
        adding.others = true;
        this.render();
      });
      chips.append(more);
    }
    const actions = element("div", "groups-ghost-actions");
    const go = element("button", "groups-create", `review and add to ${adding.group}`);
    go.type = "button";
    go.disabled = !adding.account;
    go.addEventListener("click", () => this.add(plugin, adding));
    const cancel = element("button", "", "cancel");
    cancel.type = "button";
    cancel.addEventListener("click", () => {
      this.adding = null;
      this.render();
    });
    actions.append(go, cancel);
    box.append(chips, actions);
    return box;
  }

  async add(plugin, adding) {
    adding.stage = "running";
    this.render();
    try {
      adding.result = await invoke("marketplace_add", { account: adding.account, group: adding.group, id: plugin.id });
    } catch (error) {
      adding.error = `${error}`;
    }
    adding.stage = "done";
    this.installed = await invoke("marketplace_installed").catch(() => this.installed);
    this.render();
  }

  async takeOut(plugin, group) {
    try {
      await invoke("marketplace_remove", { group, slug: plugin.slug });
    } catch (error) {
      this.adding = { id: plugin.id, group, stage: "done", error: `${error}` };
    }
    this.installed = await invoke("marketplace_installed").catch(() => this.installed);
    this.render();
  }

  // What adding did: added or not and why, then what kindric found in it itself.
  outcome(adding) {
    if (adding.error) return [element("p", "groups-project-warning", `not added: ${adding.error}`)];
    const { verdict, inside, installed, account, cached, costUsd } = adding.result;
    const blocks = [];
    if (installed) {
      const cost = costUsd ? ` · ${costUsd.toFixed(2)} $` : "";
      blocks.push(element("p", "market-safe", `added to ${adding.group} · reviewed safe on ${account}${cached ? " (reviewed before)" : cost}`));
      const members = this.groups.find((group) => group.name === adding.group)?.members.map((member) => member.name) ?? [];
      const waiting = waitingSessions(members, this.context().sessions);
      if (waiting.length) blocks.push(element("p", "muted", `applies when their sessions start again: ${waiting.map((entry) => `${entry.account} (${entry.count} open)`).join(", ")}`));
    } else {
      blocks.push(element("p", "groups-project-warning", `not added: ${verdict.summary}`));
      for (const finding of verdict.findings) blocks.push(element("p", "market-finding", findingText(finding)));
    }
    if (installed && verdict.summary) blocks.push(element("p", "muted", verdict.summary));
    const lines = insideLines(inside);
    if (lines.length) {
      const box = element("div", "market-inside");
      box.append(element("h3", "", "what kindric found in it"));
      for (const line of lines) box.append(element("p", "", `${line.title}: ${line.items.join(" · ")}`));
      blocks.push(box);
    }
    return blocks;
  }

  // Down and Up move among the cards shown, `/` goes to the search.
  onKey(event) {
    if (this.section.hidden || !this.catalog) return;
    if (event.key === "/" && event.target !== this.search) {
      event.preventDefault();
      this.search.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const count = Math.min(this.found().length, this.shown);
    if (count === 0) return;
    event.preventDefault();
    this.picked = (this.picked + (event.key === "ArrowDown" ? 1 : count - 1)) % count;
    this.render();
    this.list.querySelector(".market-card.selected")?.scrollIntoView({ block: "nearest" });
  }
}
