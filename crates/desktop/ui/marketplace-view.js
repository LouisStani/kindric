// The view « marketplace » of the page of the groups: the directory of plugins Claude Code keeps,
// to search, sort by what they give (skills, mcp, mods), filter by who reviewed them, and read
// one by one; and add one to a project once a
// session of Claude, without any tool, read it and found nothing wrong (decisions 615, 616).
// Its other source, the official MCP Registry, is searched by name and read (decisions 630, 631).

import {
  KINDS,
  REVIEWS,
  SOURCES,
  addable,
  PACKAGE_NOTE,
  addedAsInstalled,
  answerLines,
  busy,
  changedText,
  needsSignIn,
  commandText,
  namespaceText,
  registryKind,
  registryWay,
  settingLines,
  contentsChips,
  contentsLines,
  contentsSource,
  counts,
  filtered,
  findingText,
  choiceNote,
  matchingChoices,
  patternLines,
  placeName,
  projectChoices,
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

// How long the search of the registry waits after the last key: each search is a request.
const SEARCH_DELAY_MS = 400;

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
    this.projects = [];
    // The list « add to a project… » open for a plugin: its id, the search typed, the line picked.
    this.picking = null;
    this.installed = [];
    // The servers of the registry kindric added, project by project.
    this.added = [];
    this.usages = [];
    // The plugin being added: its project, the account of the review, and how far it went.
    this.adding = null;
    this.section = section;
    this.search = section.querySelector(".market-search");
    this.reviews = section.querySelector(".market-reviews");
    this.kinds = section.querySelector(".market-kinds");
    this.kindsNote = section.querySelector(".market-kinds-note");
    this.kind = "all";
    this.kindsBar = section.querySelector(".market-kinds-bar");
    this.sources = section.querySelector(".market-sources");
    // « plugins » or « mcp registry »; each keeps its own search.
    this.from = "plugins";
    this.typed = { plugins: "", "mcp registry": "" };
    // The search of the registry: what was asked, the servers found, the cursor of the next
    // page, the server picked, and `asked` to drop the answers of older searches.
    this.registry = { query: "", servers: [], next: null, state: "idle", error: "", picked: 0, asked: 0, timer: null };
    this.catalogError = null;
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
      if (this.from === "mcp registry") {
        this.typeRegistry(this.search.value);
        return;
      }
      this.shown = PAGE;
      this.picked = 0;
      this.render();
    });
    section.addEventListener("keydown", (event) => this.onKey(event));
  }

  // Reads the directory once; Claude Code refreshes it, kindric only reads it. The projects, the
  // groups (whose closed ones keep their accounts out of the review), the plugins already added
  // and the use of the accounts are read each time.
  async show() {
    if (!this.catalog && this.from === "plugins") {
      this.renderSources();
      this.list.replaceChildren(element("p", "muted", "reading the plugin directory…"));
    }
    if (!this.catalog) {
      try {
        this.catalog = await invoke("marketplace_catalog");
        this.catalogError = null;
      } catch (error) {
        this.catalogError = `${error}`;
      }
    }
    const names = this.context().accounts.map((account) => account.name);
    const [projects, groups, installed, usages, added] = await Promise.all([
      invoke("projects_overview").catch(() => []),
      invoke("groups_overview").catch(() => []),
      invoke("marketplace_installed").catch(() => []),
      invoke("account_usage", { accounts: names }).catch(() => []),
      invoke("registry_added").catch(() => []),
    ]);
    this.projects = projects;
    this.groups = groups;
    this.installed = installed;
    this.added = added;
    this.usages = usages;
    this.render();
  }

  found() {
    return filtered(this.catalog.plugins, { review: this.review, query: this.search.value, kind: this.kind });
  }

  // The choice of source, above the tabs.
  renderSources() {
    this.sources.replaceChildren(
      ...SOURCES.map((from) => {
        const button = element("button", "groups-view", from);
        button.type = "button";
        button.setAttribute("role", "tab");
        button.setAttribute("aria-selected", String(from === this.from));
        button.addEventListener("click", () => this.switchTo(from));
        return button;
      }),
    );
  }

  switchTo(from) {
    if (from === this.from) return;
    this.typed[this.from] = this.search.value;
    this.from = from;
    this.search.value = this.typed[from];
    this.render();
  }

  render() {
    this.renderSources();
    const registry = this.from === "mcp registry";
    this.kindsBar.hidden = registry;
    this.reviews.hidden = registry;
    this.search.placeholder = registry ? "search the MCP Registry by name" : "search the plugins";
    this.search.setAttribute("aria-label", this.search.placeholder);
    if (registry) {
      this.renderRegistry();
      return;
    }
    if (!this.catalog) {
      this.list.replaceChildren(element("p", "market-error", this.catalogError ?? "the plugin directory is not read yet"));
      this.detail.replaceChildren();
      return;
    }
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
      if (!busy(this.adding)) this.adding = null;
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
    lines.push(...this.addingLines(plugin));
    this.detail.replaceChildren(...lines);
  }

  // The projects that hold the plugin or the server, the button that adds it, and how far adding
  // it went.
  addingLines(item) {
    const lines = [this.addTo(item)];
    const adding = this.adding?.id === item.id ? this.adding : null;
    const reading = item.server ? (item.server.kind === "remote" ? "reading what it answers" : "installing and checking it") : "fetching it";
    if (adding?.stage === "confirm") lines.push(this.confirm(item, adding));
    if (adding?.stage === "running") lines.push(element("p", "groups-note", `${reading}, then ${reviewOn(adding.account, this.usages)}: a minute or two`));
    if (adding?.stage === "signing") lines.push(element("p", "groups-note", "finish signing in on the page your browser opened: kindric waits ten minutes, then reads it again and has it reviewed"));
    if (adding?.stage === "done") lines.push(...this.outcome(adding, item));
    if (!adding && item.server && item.server.kind !== "remote") lines.push(element("p", "groups-note", PACKAGE_NOTE));
    if (!adding && item.server?.kind === "remote") lines.push(element("p", "groups-note", "Before it goes into a project, kindric asks it for its tools, prompts and resources without calling any, and a session of Claude with no tool reads them with its entry in the registry, looking for prompt injection and tools that do not match what it says it does. Nothing is added unless it finds none. At each start of a session kindric asks it again and holds it back if its answer changed. A server can still show kindric one answer and a session another, or change during a session."));
    if (!adding && !item.server) lines.push(element("p", "groups-note", "Before it is added, a session of Claude with no tool reads every file of it, looking for prompt injection and suspicious code. Nothing is added unless it finds none."));
    return lines;
  }

  // A server of the registry as the list of projects and the review take a plugin.
  serverItem(server) {
    return { id: `registry:${server.name}@${server.version}`, slug: server.name, name: server.title ?? server.name, server };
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

  // The projects that hold it, ✓ with × to take it out, and the button that opens the list of
  // places to add it to: every session and the projects. Only Claude Code
  // sessions get the mods of a project or of every session.
  addTo(plugin) {
    const box = element("div", "market-add");
    const row = element("div", "market-add-row");
    const choices = this.choices(plugin);
    const held = new Set(addedAsInstalled(plugin.server ? this.added : []).filter((entry) => entry.slug === plugin.slug && entry.changed).map((entry) => entry.zone));
    for (const choice of choices.filter((entry) => entry.holds)) {
      const name = placeName(choice.zone);
      const chip = held.has(choice.zone) ? element("span", "market-group market-group-in market-group-held", `! ${name}`) : element("span", "market-group market-group-in", `✓ ${name}`);
      const out = element("button", "groups-more", "×");
      out.type = "button";
      out.setAttribute("aria-label", `take ${plugin.name} out of ${name}`);
      out.addEventListener("click", () => this.takeOut(plugin, choice.zone));
      chip.append(out);
      row.append(chip);
    }
    const open = this.picking?.id === plugin.id;
    const button = element("button", "groups-from-button market-pick-button", "add to a project…");
    button.type = "button";
    button.disabled = busy(this.adding) || choices.every((choice) => choice.holds);
    button.setAttribute("aria-haspopup", "listbox");
    button.setAttribute("aria-expanded", String(open));
    button.addEventListener("click", () => {
      this.picking = open ? null : { id: plugin.id, query: "", index: 0 };
      this.render();
      this.reveal(".market-pick");
      this.detail.querySelector(".market-pick-search")?.focus({ preventScroll: true });
    });
    row.append(button);
    box.append(row);
    if (plugin.server) box.append(...this.changedLines(plugin, choices));
    if (open) box.append(this.pickList(plugin, choices.filter((choice) => !choice.holds)));
    const note = plugin.server
      ? "Claude Code, Codex and OpenCode sessions get it from their next start: all of them with all sessions, those started in a folder of the project otherwise."
      : "Claude Code sessions get it from their next start: all of them with all sessions, those started in a folder of the project otherwise. Codex and OpenCode get its skills, agents and MCP servers, not its hooks or commands.";
    box.append(element("p", "muted market-add-note", note));
    return box;
  }

  // The projects where a start found the server answering otherwise, each with a button to have it
  // reviewed again on an account.
  changedLines(plugin, choices) {
    const added = addedAsInstalled(this.added).filter((entry) => entry.slug === plugin.slug && entry.changed);
    return added.map((entry) => {
      const line = element("p", "groups-project-warning", `${placeName(entry.zone)}: ${changedText(entry.changed)} `);
      const again = element("button", "groups-create market-again", "review again");
      again.type = "button";
      again.disabled = busy(this.adding);
      const choice = choices.find((found) => found.zone === entry.zone);
      again.addEventListener("click", () => choice && this.choose(plugin, choice));
      line.append(again);
      return line;
    });
  }

  choices(plugin) {
    const installed = plugin.server ? addedAsInstalled(this.added) : this.installed;
    return projectChoices(this.projects, { installed, slug: plugin.slug, sessions: this.context().sessions, global: true });
  }

  // A search and the projects it keeps; ↑ ↓ move, Enter picks, Escape closes the list only.
  pickList(plugin, choices) {
    const pick = element("div", "market-pick");
    const search = element("input", "market-pick-search");
    search.type = "search";
    search.placeholder = "search the projects";
    search.spellcheck = false;
    search.autocomplete = "off";
    search.setAttribute("aria-label", "search the projects");
    search.value = this.picking.query;
    const list = element("ol", "groups-from-list market-pick-list");
    list.setAttribute("role", "listbox");
    list.setAttribute("aria-label", "projects");
    const kept = () => matchingChoices(choices, this.picking.query);
    const draw = () => {
      const found = kept();
      this.picking.index = Math.min(this.picking.index, Math.max(found.length - 1, 0));
      list.replaceChildren(
        ...found.map((choice, index) => {
          const usable = choice.global || choice.folders.length > 0;
          const classes = ["groups-from-item", index === this.picking.index ? "selected" : "", usable ? "" : "market-pick-idle"].filter(Boolean).join(" ");
          const entry = element("li", classes);
          entry.setAttribute("role", "option");
          entry.setAttribute("aria-selected", String(index === this.picking.index));
          entry.append(element("span", "groups-from-title", placeName(choice.zone)), element("span", "groups-from-detail", choiceNote(choice, { server: Boolean(plugin.server) })));
          entry.addEventListener("mousedown", (event) => event.preventDefault());
          entry.addEventListener("click", () => this.choose(plugin, choice));
          return entry;
        }),
      );
      if (found.length === 0) list.append(element("li", "groups-from-item muted", "no project matches"));
      list.children[this.picking.index]?.scrollIntoView({ block: "nearest" });
    };
    search.addEventListener("input", () => {
      this.picking.query = search.value;
      this.picking.index = 0;
      draw();
    });
    search.addEventListener("keydown", (event) => {
      const found = kept();
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (found.length) this.picking.index = (this.picking.index + (event.key === "ArrowDown" ? 1 : found.length - 1)) % found.length;
        draw();
      } else if (event.key === "Enter") {
        event.preventDefault();
        if (found[this.picking.index]) this.choose(plugin, found[this.picking.index]);
      } else if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        this.picking = null;
        this.render();
      }
    });
    draw();
    pick.append(search, list);
    return pick;
  }

  choose(plugin, choice) {
    const { accounts } = this.context();
    this.picking = null;
    this.adding = { id: plugin.id, zone: choice.zone, account: reviewAccounts(accounts, this.usages, this.closedAccounts()).pick, stage: "confirm", others: false };
    this.render();
    this.reveal(".market-confirm");
  }

  // Scrolls the panel to `selector`, below the contents of a long plugin.
  reveal(selector) {
    this.detail.querySelector(selector)?.scrollIntoView({ block: "nearest" });
  }

  closedAccounts() {
    return this.groups.filter((group) => group.closed).flatMap((group) => group.members.map((member) => member.name));
  }

  // Which account reviews it, changeable in one click; the accounts of closed groups behind
  // « other accounts… ».
  confirm(plugin, adding) {
    const box = element("div", "market-confirm");
    const { accounts } = this.context();
    const choice = reviewAccounts(accounts, this.usages, this.closedAccounts());
    if (!adding.account) {
      box.append(element("p", "market-error", "No Claude Code account outside a closed group can review it: add one, or pick an account below."));
    } else {
      box.append(element("p", "", `${reviewOn(adding.account, this.usages)}, then add to ${placeName(adding.zone)}`));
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
    const go = element("button", "groups-create", `review and add to ${placeName(adding.zone)}`);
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
    adding.error = null;
    adding.result = null;
    this.render();
    try {
      adding.result = plugin.server
        ? await invoke("registry_add", { account: adding.account, zone: adding.zone, name: plugin.server.name, version: plugin.server.version })
        : await invoke("marketplace_add", { account: adding.account, zone: adding.zone, id: plugin.id });
    } catch (error) {
      adding.error = `${error}`;
    }
    adding.stage = "done";
    await this.reloadAdded();
    this.render();
  }

  // The server wants an account: kindric signs in to it in the browser, then adds it again.
  async signIn(plugin, adding) {
    adding.stage = "signing";
    this.render();
    try {
      await invoke("registry_sign_in", { zone: adding.zone, name: plugin.server.name, version: plugin.server.version });
    } catch (error) {
      adding.error = `the sign-in did not finish: ${error}`;
      adding.stage = "done";
      this.render();
      return;
    }
    await this.add(plugin, adding);
  }

  async takeOut(plugin, zone) {
    try {
      if (plugin.server) {
        const entry = addedAsInstalled(this.added).find((added) => added.slug === plugin.slug && added.zone === zone);
        await invoke("registry_remove", { zone, name: entry?.name ?? "" });
      } else {
        await invoke("marketplace_remove", { zone, slug: plugin.slug });
      }
    } catch (error) {
      this.adding = { id: plugin.id, zone, stage: "done", error: `${error}` };
    }
    await this.reloadAdded();
    this.render();
  }

  // What kindric added, plugins and servers, read again after a change.
  async reloadAdded() {
    [this.installed, this.added] = await Promise.all([invoke("marketplace_installed").catch(() => this.installed), invoke("registry_added").catch(() => this.added)]);
  }

  // What adding did: added or not and why, then what kindric found in it itself.
  outcome(adding, item) {
    if (adding.error) {
      const line = element("p", "groups-project-warning", `not added: ${adding.error} `);
      if (item?.server && needsSignIn(adding.error)) {
        const go = element("button", "groups-create market-again", "sign in");
        go.type = "button";
        go.addEventListener("click", () => this.signIn(item, adding));
        line.append(go);
        return [line, element("p", "muted", "kindric opens its sign-in page in your browser and keeps the sign-in in the keychain of the system. Only Claude Code sessions get it: Codex and OpenCode do not, for now.")];
      }
      return [line];
    }
    const { verdict, inside, installed, account, cached, costUsd, signedIn } = adding.result;
    const blocks = [];
    if (installed) {
      const cost = costUsd ? ` · ${costUsd.toFixed(2)} $` : "";
      blocks.push(element("p", "market-safe", `added to ${placeName(adding.zone)} · reviewed safe on ${account}${cached ? " (reviewed before)" : cost}`));
      if (signedIn) blocks.push(element("p", "muted", "signed in: Claude Code sessions get it, Codex and OpenCode do not for now"));
      const open = projectChoices(this.projects, { installed: [], slug: "", sessions: this.context().sessions, global: true }).find((choice) => choice.zone === adding.zone)?.open ?? 0;
      if (open) blocks.push(element("p", "muted", `applies when its ${open} open session${open === 1 ? "" : "s"} start again`));
    } else {
      blocks.push(element("p", "groups-project-warning", `not added: ${verdict.summary}`));
      for (const finding of verdict.findings) blocks.push(element("p", "market-finding", findingText(finding)));
    }
    if (installed && verdict.summary) blocks.push(element("p", "muted", verdict.summary));
    const patterns = patternLines(adding.result.patterns);
    if (patterns.length) {
      const box = element("div", "market-inside");
      box.append(element("h3", "", "kindric's pattern reader"));
      for (const line of patterns) box.append(element("p", line.blocking ? "market-error" : "", line.text));
      blocks.push(box);
    }
    const lines = inside ? insideLines(inside) : answerLines(adding.result);
    if (lines.length) {
      const box = element("div", "market-inside");
      box.append(element("h3", "", inside ? "what kindric found in it" : "what it answered"));
      for (const line of lines) box.append(element("p", "", `${line.title}: ${line.items.join(" · ")}`));
      blocks.push(box);
    }
    return blocks;
  }

  // A key typed in the search of the registry: the search leaves SEARCH_DELAY_MS after the last
  // one; an empty search forgets the servers found.
  typeRegistry(query) {
    const registry = this.registry;
    clearTimeout(registry.timer);
    registry.query = query;
    if (!query.trim()) {
      registry.asked += 1;
      Object.assign(registry, { servers: [], next: null, state: "idle", error: "", picked: 0 });
      this.render();
      return;
    }
    registry.timer = setTimeout(() => this.searchRegistry(null), SEARCH_DELAY_MS);
  }

  // Asks the registry for the first page of the search, or the page after `cursor`.
  async searchRegistry(cursor) {
    const registry = this.registry;
    registry.asked += 1;
    const asked = registry.asked;
    registry.state = "searching";
    this.render();
    try {
      const page = await invoke("registry_search", { query: registry.query, cursor });
      if (asked !== registry.asked) return;
      registry.servers = cursor ? [...registry.servers, ...page.servers] : page.servers;
      registry.next = page.next;
      if (!cursor) registry.picked = 0;
      registry.state = "idle";
    } catch (error) {
      if (asked !== registry.asked) return;
      registry.state = "error";
      registry.error = `${error}`;
    }
    this.render();
  }

  renderRegistry() {
    const registry = this.registry;
    this.source.textContent = "official MCP Registry · searches names only";
    if (!registry.query.trim()) {
      this.list.replaceChildren(element("p", "muted", "type to search the MCP Registry (names only)"));
      this.detail.replaceChildren();
      return;
    }
    const cards = registry.servers.map((server, index) => this.serverCard(server, index));
    if (registry.state === "error") cards.push(element("p", "market-error", registry.error));
    else if (registry.state === "searching") cards.push(element("p", "muted", "searching the registry…"));
    else if (registry.servers.length === 0) cards.push(element("p", "muted", "No server of the registry has this in its name."));
    else if (registry.next) {
      const more = element("button", "market-more", `show more · ${registry.servers.length} shown`);
      more.type = "button";
      more.addEventListener("click", () => this.searchRegistry(registry.next));
      cards.push(more);
    } else {
      cards.push(element("p", "muted market-end", `${registry.servers.length} found`));
    }
    this.list.replaceChildren(...cards);
    this.renderServer(registry.servers[registry.picked]);
  }

  serverCard(server, index) {
    const picked = index === this.registry.picked;
    const card = element("div", picked ? "market-card selected" : "market-card");
    card.setAttribute("role", "option");
    card.setAttribute("aria-selected", String(picked));
    const head = element("div", "market-card-head");
    head.append(element("strong", "", server.title ?? server.name));
    if (server.title) head.append(element("span", "market-repo", server.name));
    head.append(element("span", "market-badge", registryKind(server)));
    const chips = element("div", "market-chips");
    chips.append(element("span", "market-chip", server.version), element("span", "market-chip", server.namespace === "github" ? "github account" : "domain"));
    card.append(head, element("p", "market-summary", server.description), chips);
    card.addEventListener("click", () => {
      this.registry.picked = index;
      if (!busy(this.adding)) this.adding = null;
      this.render();
    });
    return card;
  }

  // What the registry says of a server: its owner, what it would run, what it asks for, and
  // why kindric cannot add it when it cannot.
  renderServer(server) {
    if (!server) {
      this.detail.replaceChildren();
      return;
    }
    const title = element("h2", "", server.title ?? server.name);
    title.append(element("span", "muted market-version", server.version));
    const lines = [title, element("p", "market-repo", `${server.title ? `${server.name} · ` : ""}name checked: ${namespaceText(server)}`), element("p", "", server.description)];
    for (const link of [server.website, server.repository]) if (link) lines.push(element("p", "muted market-repo", link));
    const way = registryWay(server);
    if (way) {
      const box = element("div", "market-inside");
      box.append(element("h3", "", way.remote ? `address · ${way.remote.transport}` : `${way.package.registry} package · ${way.package.transport}`));
      box.append(element("p", "market-command", commandText(server)));
      if (way.remote) box.append(element("p", "muted", "remote: can change after review"));
      else if (server.kind !== "other") box.append(element("p", "muted", "package: this version only, installed and kept as it was read"));
      lines.push(box);
      const asked = way.remote
        ? [["headers", way.remote.headers], ["parts of the address", way.remote.variables]]
        : [["environment variables", way.package.env]];
      for (const [heading, settings] of asked) {
        if (!settings.length) continue;
        const box = element("div", "market-inside");
        box.append(element("h3", "", heading));
        for (const line of settingLines(settings)) box.append(element("p", line.secret ? "market-secret" : "", line.text));
        lines.push(box);
      }
    }
    const ways = server.remotes.length + server.packages.length;
    if (ways > 1) lines.push(element("p", "muted", `${ways - 1} other way${ways === 2 ? "" : "s"} to run it listed`));
    const verdict = addable(server);
    if (!verdict.ok) lines.push(element("p", "groups-project-warning", `cannot be added: ${verdict.why}`));
    else lines.push(...this.addingLines(this.serverItem(server)));
    this.detail.replaceChildren(...lines);
  }

  // Down and Up move among the cards shown, `/` goes to the search.
  onKey(event) {
    if (this.section.hidden || event.target.closest?.(".market-pick")) return;
    if (this.from === "mcp registry") {
      this.onRegistryKey(event);
      return;
    }
    if (!this.catalog) return;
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

  onRegistryKey(event) {
    if (event.key === "/" && event.target !== this.search) {
      event.preventDefault();
      this.search.focus();
      return;
    }
    const count = this.registry.servers.length;
    if ((event.key !== "ArrowDown" && event.key !== "ArrowUp") || count === 0) return;
    event.preventDefault();
    this.registry.picked = (this.registry.picked + (event.key === "ArrowDown" ? 1 : count - 1)) % count;
    this.render();
    this.list.querySelector(".market-card.selected")?.scrollIntoView({ block: "nearest" });
  }
}
