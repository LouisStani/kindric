// The page of the groups (F5). Its view « a session »: pick an account and a folder, or an open
// session, and see what kindric gives that session, item by item with where it comes from, and
// what the other agents would get there. Rust works it out (`session_effective`), the same way
// as the launch; groups-board.js turns it into words. Its view « groups » also changes them: move
// an account, add it to another group, make a group of the accounts picked, close or delete a
// group, and undo, under the rules of `kindric-accounts group …` (`groups_change`).

import { DirectoryField } from "./directories.js";
import { MarketplaceView } from "./marketplace-view.js";
import { namesShown, stepAmong } from "./ui-file.js";
import {
  KINDS,
  UndoStack,
  agentLetter,
  changedAccounts,
  consequence,
  describe,
  differences,
  homeShort,
  linkWarning,
  listed,
  originText,
  otherAgents,
  projectBadges,
  reachLetters,
  rows,
  sandboxNote,
  sessionChoice,
  stateText,
  summary,
  waitingSessions,
} from "./groups-board.js";

const { invoke } = window.__TAURI__.core;

const VIEWS = ["groups", "projects", "session", "marketplace"];

const HINTS = {
  groups: "alt + drag also add · z undo · f5 projects · esc close",
  projects: "f5 a session · esc close",
  session: "enter show · tab complete the folder · f5 marketplace · esc close",
  marketplace: "/ search · ↑ ↓ pick · f5 groups · esc close",
};

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function letterOf(agent) {
  const letter = element("span", `groups-letter groups-letter-${agent}`, agentLetter(agent));
  letter.setAttribute("aria-hidden", "true");
  return letter;
}

export class GroupsPage {
  // `view()`: the accounts and sessions the window lists, `{ accounts, sessions }`.
  constructor(dialog, { view }) {
    this.dialog = dialog;
    this.view = view;
    this.accountList = dialog.querySelector(".groups-accounts");
    this.form = dialog.querySelector(".groups-pick");
    this.directory = this.form.elements.directory;
    this.folder = new DirectoryField(this.directory, dialog.querySelector(".groups-pick .suggestions"));
    this.fromButton = dialog.querySelector(".groups-from-button");
    this.fromList = dialog.querySelector(".groups-from-list");
    this.openSessions = [];
    this.fromIndex = -1;
    this.summaryLine = dialog.querySelector(".groups-summary");
    this.table = dialog.querySelector(".groups-table");
    this.others = dialog.querySelector(".groups-others");
    this.warnings = dialog.querySelector(".groups-warnings");
    this.hint = dialog.querySelector(".groups-hint");
    this.tabs = [...dialog.querySelectorAll(".groups-view")];
    this.sessionView = dialog.querySelector(".groups-session");
    this.projectsView = dialog.querySelector(".groups-projects");
    this.groupsView = dialog.querySelector(".groups-groups");
    this.marketView = dialog.querySelector(".groups-market");
    this.market = new MarketplaceView(this.marketView, { context: () => ({ accounts: this.accounts, sessions: this.allSessions }) });
    this.groupColumns = dialog.querySelector(".groups-group-columns");
    this.columns = this.projectsView.querySelector(".groups-columns");
    this.legend = dialog.querySelector(".groups-legend");
    this.barAccounts = dialog.querySelector(".groups-bar-accounts");
    this.selection = dialog.querySelector(".groups-selection");
    this.selectionCount = dialog.querySelector(".groups-selection-count");
    this.banner = dialog.querySelector(".groups-banner");
    this.bannerText = dialog.querySelector(".groups-banner-text");
    this.undoButton = dialog.querySelector(".groups-undo");
    // The accounts picked in the bar, the new group being made, the menu open, the groups shown.
    this.picked = new Set();
    this.ghost = null;
    this.menu = null;
    this.groupViews = [];
    this.undo = new UndoStack();
    this.allSessions = [];
    dialog.querySelector(".groups-group-them").addEventListener("click", () => this.openGhost());
    this.undoButton.addEventListener("click", () => this.undoLast());
    dialog.addEventListener("keydown", (event) => this.onGroupsKey(event));
    // Undo lasts as long as the page is open.
    dialog.addEventListener("close", () => {
      this.undo.clear();
      this.picked.clear();
      this.ghost = null;
      this.menu = null;
      this.banner.hidden = true;
    });
    this.viewName = "groups";
    for (const tab of this.tabs) tab.addEventListener("click", () => this.switchTo(tab.dataset.view));
    // F5 opens the page; pressed in it, it shows the next view.
    dialog.addEventListener("keydown", (event) => {
      if (event.key !== "F5") return;
      event.preventDefault();
      this.switchTo(stepAmong(this.shownViews(), this.viewName, 1));
    });
    this.accounts = [];
    this.account = null;
    // One count per view: an answer is shown only if no newer request of its view went out.
    this.requests = { groups: 0, projects: 0, session: 0 };
    this.form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.show();
    });
    this.fromButton.addEventListener("click", () => this.toggleFrom(this.fromList.hidden));
    this.fromButton.addEventListener("keydown", (event) => this.onFromKey(event));
    this.fromButton.addEventListener("blur", () => this.toggleFrom(false));
  }

  // The views whose tab ui.json leaves shown (ui-file.js).
  shownViews() {
    return namesShown(VIEWS, (view) => this.tabs.find((tab) => tab.dataset.view === view));
  }

  // Shows the view `name`: "groups", "projects" or "session".
  switchTo(name) {
    this.viewName = name;
    for (const tab of this.tabs) tab.setAttribute("aria-selected", String(tab.dataset.view === name));
    this.sessionView.hidden = name !== "session";
    this.projectsView.hidden = name !== "projects";
    this.groupsView.hidden = name !== "groups";
    this.marketView.hidden = name !== "marketplace";
    // What had the keys went away with its view: the page takes them, or F5 and the arrows are lost.
    if (document.activeElement?.closest("#groups [hidden]")) this.dialog.focus();
    this.hint.textContent = HINTS[name];
    if (name === "projects") this.showProjects();
    else if (name === "groups") this.showGroups();
    else if (name === "marketplace") this.market.show();
    else {
      this.directory.focus();
      if (this.directory.value.trim()) this.show();
    }
  }

  async showGroups() {
    const request = ++this.requests.groups;
    this.groupColumns.replaceChildren(element("p", "muted", "reading the groups…"));
    let groups;
    try {
      groups = await invoke("groups_overview");
    } catch (error) {
      if (request === this.requests.groups) this.groupColumns.replaceChildren(element("p", "error", `${error}`));
      return;
    }
    if (request !== this.requests.groups) return;
    this.groupViews = groups;
    this.renderGroups();
  }

  renderGroups() {
    this.renderBar();
    const columns = this.groupViews.map((group) => this.groupColumn(group));
    if (this.ghost) columns.push(this.ghostColumn());
    this.groupColumns.replaceChildren(...columns);
  }

  // Every account, to pick the members of a new group (shift + click) or drag onto a group.
  renderBar() {
    this.barAccounts.replaceChildren(
      ...this.accounts.map((account) => {
        const chip = element("button", "groups-member groups-bar-account");
        chip.type = "button";
        chip.setAttribute("aria-pressed", String(this.picked.has(account.name)));
        chip.append(letterOf(account.agent), document.createTextNode(account.name));
        chip.addEventListener("click", (event) => this.pick(account.name, event.shiftKey));
        this.draggable(chip, account.name, null);
        return chip;
      }),
    );
    this.selection.hidden = this.picked.size === 0;
    this.selectionCount.textContent = `${this.picked.size} selected`;
  }

  // Shift adds or takes out one account; a plain click picks that one alone, or none if it was.
  pick(name, adding) {
    if (adding) {
      if (this.picked.has(name)) this.picked.delete(name);
      else this.picked.add(name);
    } else {
      const alone = this.picked.size === 1 && this.picked.has(name);
      this.picked = new Set(alone ? [] : [name]);
    }
    if (this.ghost && this.picked.size === 0) this.ghost = null;
    this.renderGroups();
  }

  draggable(chip, account, from) {
    chip.draggable = true;
    chip.addEventListener("dragstart", (event) => {
      event.dataTransfer.setData("text/plain", JSON.stringify({ account, from }));
      event.dataTransfer.effectAllowed = "copyMove";
    });
  }

  // A drop moves the account out of the group it came from; with Alt, or from the bar, it is
  // added and stays where it was.
  dropTarget(column, group) {
    column.addEventListener("dragover", (event) => {
      event.preventDefault();
      column.classList.add("groups-drop");
    });
    column.addEventListener("dragleave", (event) => {
      if (!column.contains(event.relatedTarget)) column.classList.remove("groups-drop");
    });
    column.addEventListener("drop", (event) => {
      event.preventDefault();
      column.classList.remove("groups-drop");
      let dragged;
      try {
        dragged = JSON.parse(event.dataTransfer.getData("text/plain"));
      } catch {
        return;
      }
      if (!dragged?.account || dragged.from === group) return;
      if (dragged.from && !event.altKey) this.apply({ action: "move", account: dragged.account, from: dragged.from, to: group });
      else this.apply({ action: "also-add", account: dragged.account, to: group });
    });
  }

  groupColumn(group) {
    const column = element("section", "groups-project");
    column.setAttribute("aria-label", `group ${group.name}`);
    this.dropTarget(column, group.name);
    const head = element("div", "groups-project-head");
    const title = element("div", "groups-project-title");
    title.append(element("h2", "", group.name), element("span", group.closed ? "groups-badge groups-badge-reserved" : "groups-badge groups-badge-open", group.closed ? "closed" : "open"));
    title.append(this.menuButton(`actions of the group ${group.name}`, { group: group.name }));
    const members = element("div", "groups-members");
    for (const member of group.members) {
      const chip = element("span", this.picked.has(member.name) ? "groups-member groups-member-picked" : "groups-member");
      chip.append(letterOf(member.agent), document.createTextNode(member.name));
      chip.append(this.menuButton(`actions of ${member.name} in ${group.name}`, { group: group.name, account: member.name }));
      this.draggable(chip, member.name, group.name);
      members.append(chip);
    }
    if (group.members.length === 0) members.append(element("span", "muted", "no account"));
    head.append(title, members);
    if (this.menu?.group === group.name) head.append(this.menuOf(group));
    column.append(head);
    return column;
  }

  menuButton(label, target) {
    const button = element("button", "groups-more", "⋯");
    button.type = "button";
    button.setAttribute("aria-label", label);
    const open = this.menu?.group === target.group && this.menu?.account === target.account;
    button.setAttribute("aria-expanded", String(open));
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      this.menu = open ? null : target;
      this.renderGroups();
      // From the keyboard too: the first choice of the menu takes the focus.
      this.groupColumns.querySelector(".groups-menu-item")?.focus();
    });
    return button;
  }

  // What the menu open in `group` offers: for an account, the same as dragging it; for the group,
  // close or open it, and delete it when empty.
  menuOf(group) {
    const menu = element("div", "groups-menu");
    menu.setAttribute("role", "menu");
    const item = (text, change) => {
      const button = element("button", "groups-menu-item", text);
      button.type = "button";
      button.setAttribute("role", "menuitem");
      button.addEventListener("click", () => this.apply(change));
      menu.append(button);
    };
    const account = this.menu.account;
    menu.append(element("span", "groups-menu-title muted", account ? `${account} in ${group.name}` : `the group ${group.name}`));
    if (account) {
      const others = this.groupViews.filter((other) => other.name !== group.name && !other.members.some((member) => member.name === account));
      for (const other of others) item(`move to ${other.name}`, { action: "move", account, from: group.name, to: other.name });
      for (const other of others) item(`also add to ${other.name}`, { action: "also-add", account, to: other.name });
      item(`remove from ${group.name}`, { action: "remove", account, from: group.name });
    } else {
      item(group.closed ? "open it: its accounts are no longer kept apart" : "close it: its accounts are kept apart from the other accounts", { action: "set-closed", name: group.name, closed: !group.closed });
      if (group.members.length === 0 && group.name !== "all") item("delete it", { action: "delete", name: group.name });
    }
    return menu;
  }

  openGhost() {
    this.ghost = { name: "", closed: false };
    this.menu = null;
    this.renderGroups();
    this.groupColumns.querySelector(".groups-ghost input")?.focus();
  }

  // The new group being made from the accounts picked: its name, open or closed, what that does.
  ghostColumn() {
    const members = [...this.picked];
    const column = element("form", "groups-project groups-ghost");
    column.setAttribute("aria-label", "new group");
    const name = element("input");
    name.placeholder = "name of the new group";
    name.spellcheck = false;
    name.value = this.ghost.name;
    name.addEventListener("input", () => (this.ghost.name = name.value));
    const kinds = element("div", "groups-ghost-kinds");
    const said = element("p", "groups-ghost-consequence", consequence(this.ghost.closed, members));
    for (const closed of [false, true]) {
      const button = element("button", "groups-view", closed ? "closed" : "open");
      button.type = "button";
      button.setAttribute("aria-selected", String(this.ghost.closed === closed));
      button.addEventListener("click", () => {
        this.ghost.closed = closed;
        for (const other of kinds.children) other.setAttribute("aria-selected", String(other === button));
        said.textContent = consequence(closed, members);
      });
      kinds.append(button);
    }
    const chips = element("div", "groups-members");
    for (const member of members) {
      const agent = this.accounts.find((account) => account.name === member)?.agent ?? "claude-code";
      const chip = element("span", "groups-member");
      chip.append(letterOf(agent), document.createTextNode(member));
      chips.append(chip);
    }
    const actions = element("div", "groups-ghost-actions");
    const create = element("button", "groups-create", `create ${this.ghost.name.trim() || "the group"}`);
    create.type = "submit";
    name.addEventListener("input", () => (create.textContent = `create ${name.value.trim() || "the group"}`));
    const cancel = element("button", "", "esc");
    cancel.type = "button";
    cancel.addEventListener("click", () => this.closeGhost());
    actions.append(create, cancel);
    column.append(name, kinds, chips, said, actions);
    column.addEventListener("submit", async (event) => {
      event.preventDefault();
      const made = await this.apply({ action: "create", name: name.value.trim(), closed: this.ghost.closed, members });
      if (!made) return;
      this.picked.clear();
      this.ghost = null;
      this.renderGroups();
    });
    return column;
  }

  closeGhost() {
    this.ghost = null;
    this.renderGroups();
  }

  // Sends `change`; returns whether it was made. A refusal tells why, in the words of
  // kindric-accounts, and changes nothing.
  async apply(change) {
    this.menu = null;
    let result;
    try {
      result = await invoke("groups_change", { change });
    } catch (error) {
      this.tell(`${error}`, true);
      this.renderGroups();
      return false;
    }
    this.undo.push({ change, before: result.before, after: result.after });
    this.changed(describe(change), result);
    return true;
  }

  async undoLast() {
    const entry = this.undo.pop();
    if (!entry) return;
    let result;
    try {
      result = await invoke("groups_undo", { expected: entry.after, previous: entry.before });
    } catch (error) {
      this.undo.restore(entry);
      this.tell(`${error}`, true);
      return;
    }
    this.changed(`undone: ${describe(entry.change)}`, result);
  }

  // Shows the groups after a change, and whose sessions get it only once started again.
  changed(text, result) {
    this.groupViews = result.groups;
    this.renderGroups();
    const accounts = changedAccounts(result.before, result.after);
    const waiting = waitingSessions(accounts, this.allSessions);
    const parts = [text, ...result.notes];
    if (waiting.length) parts.push(`applies when their sessions start again: ${waiting.map((entry) => `${entry.account} (${entry.count} open)`).join(", ")}`);
    else if (accounts.length) parts.push(`applies from the next session of ${listed(accounts)}`);
    this.tell(parts.join(" · "), false);
  }

  tell(text, refused) {
    this.banner.hidden = false;
    this.banner.classList.toggle("groups-banner-refused", refused);
    this.bannerText.textContent = text;
    this.undoButton.disabled = this.undo.size === 0;
  }

  // In the view « groups »: Escape closes the menu, then the new group, then the selection, before
  // the page; z (or ctrl + z) undoes, outside a field.
  onGroupsKey(event) {
    if (this.viewName !== "groups") return;
    if (event.key === "Escape" && (this.menu || this.ghost || this.picked.size)) {
      event.preventDefault();
      event.stopPropagation();
      if (this.menu) this.menu = null;
      else if (this.ghost) this.ghost = null;
      else this.picked.clear();
      this.renderGroups();
      return;
    }
    const inField = event.target instanceof HTMLInputElement;
    if (event.key.toLowerCase() === "z" && !inField && !event.altKey && !event.metaKey && !event.shiftKey) {
      event.preventDefault();
      this.undoLast();
    }
  }

  // The skills, servers and mods of `items`, each with the letters of the agents that get it.
  appendKinds(column, items) {
    for (const kind of KINDS) {
      const found = items.filter((item) => item.kind === kind);
      if (found.length === 0) continue;
      const block = element("div", "groups-project-kind");
      const heading = element("h3", "", kind === "mcp" ? "mcp" : `${kind}s`);
      heading.append(element("span", "muted", String(found.length)));
      block.append(heading);
      for (const item of found) {
        const line = element("div", "groups-project-item");
        line.append(element("span", "groups-project-name", item.name));
        if (item.covers) line.append(element("span", "muted groups-covers", `covers ${item.covers}'s`));
        const letters = element("span", "groups-reach");
        for (const entry of reachLetters(item.reach)) {
          const letter = element("span", `groups-reach-${entry.tone}`, entry.letter);
          letter.title = `${entry.agent}: ${entry.text}`;
          letters.append(letter);
        }
        line.append(letters);
        block.append(line);
      }
      column.append(block);
    }
  }

  async showProjects() {
    const request = ++this.requests.projects;
    this.columns.replaceChildren(element("p", "muted", "reading the projects…"));
    let projects;
    try {
      projects = await invoke("projects_overview");
    } catch (error) {
      if (request === this.requests.projects) this.columns.replaceChildren(element("p", "error", `${error}`));
      return;
    }
    if (request !== this.requests.projects) return;
    if (projects.length === 0) {
      this.columns.replaceChildren(element("p", "muted", "No project yet: a project is a zone of the memory, made from the atlas or by a session."));
      return;
    }
    this.columns.replaceChildren(...projects.map((project) => this.projectColumn(project)));
    this.legend.replaceChildren(
      element("span", "groups-reach-given", "C X O who gets it"),
      element("span", "groups-reach-trust", "X only if the folder is trusted in Codex"),
      element("span", "groups-reach-no", "X not given"),
    );
  }

  projectColumn(project) {
    const empty = project.items.length === 0;
    const column = element("section", empty ? "groups-project groups-project-empty" : "groups-project");
    column.setAttribute("aria-label", `project ${project.zone}`);
    const head = element("div", "groups-project-head");
    const title = element("div", "groups-project-title");
    title.append(element("h2", "", project.zone));
    for (const badge of projectBadges(project)) title.append(element("span", `groups-badge groups-badge-${badge.kind}`, badge.text));
    head.append(title, element("div", "groups-project-folder", project.folders.join(", ") || "no folder"));
    column.append(head, this.projectSandbox(project));
    if (empty) {
      column.append(element("p", "muted groups-project-note", "Gives nothing yet: its sessions get their groups and the memory of the zone."));
    }
    this.appendKinds(column, project.items);
    const warning = linkWarning(project);
    if (warning) column.append(element("p", "groups-project-warning", warning));
    for (const text of project.warnings) column.append(element("p", "groups-project-warning", text));
    return column;
  }

  // The switch of the project's sandbox, with what it does.
  projectSandbox(project) {
    const block = element("div", "groups-sandbox");
    const button = element("button", "groups-sandbox-switch");
    button.type = "button";
    button.setAttribute("role", "switch");
    const note = element("p", "groups-sandbox-note");
    const show = (on) => {
      button.setAttribute("aria-checked", String(on));
      button.textContent = on ? "sandbox on" : "sandbox off";
      note.classList.remove("error");
      note.textContent = sandboxNote(on, navigator.userAgent.includes("Windows"));
    };
    let on = project.sandbox;
    show(on);
    button.addEventListener("click", async () => {
      button.disabled = true;
      try {
        await invoke("set_project_sandbox", { zone: project.zone, on: !on });
        on = !on;
        show(on);
      } catch (error) {
        note.classList.add("error");
        note.textContent = `${error}`;
      }
      button.disabled = false;
      button.focus();
    });
    block.append(button, note);
    return block;
  }

  async open() {
    this.dialog.showModal();
    const shown = this.shownViews();
    this.switchTo(shown.includes(this.viewName) ? this.viewName : shown[0]);
    const { accounts, sessions } = this.view();
    try {
      this.accounts = await invoke("account_agents", { names: accounts });
    } catch (error) {
      this.accounts = accounts.map((name) => ({ name, agent: "claude-code" }));
      this.warnings.textContent = `${error}`;
    }
    if (!this.accounts.some((account) => account.name === this.account)) this.account = this.accounts[0]?.name ?? null;
    this.renderAccounts();
    this.renderSessions(sessions);
    this.allSessions = sessions;
    if (this.viewName === "groups" && this.groupViews.length) this.renderGroups();
    if (this.viewName === "marketplace") this.market.show();
    if (this.viewName !== "session") return;
    this.folder.reset();
    this.directory.focus();
    if (this.directory.value) this.show();
  }

  renderAccounts() {
    this.accountList.replaceChildren(
      ...this.accounts.map((account) => {
        const button = element("button", "groups-account");
        button.type = "button";
        button.setAttribute("aria-pressed", String(account.name === this.account));
        button.append(letterOf(account.agent), document.createTextNode(account.name));
        button.addEventListener("click", () => {
          this.account = account.name;
          this.renderAccounts();
          if (this.directory.value) this.show();
        });
        return button;
      }),
    );
  }

  renderSessions(all) {
    this.openSessions = all.filter((session) => !session.hidden);
    this.fromButton.disabled = this.openSessions.length === 0;
    this.toggleFrom(false);
  }

  // The open sessions under the button, drawn by the page so that they follow the theme.
  toggleFrom(open) {
    this.fromIndex = open ? Math.max(this.fromIndex, 0) : -1;
    this.fromList.hidden = !open || this.openSessions.length === 0;
    this.fromButton.setAttribute("aria-expanded", String(!this.fromList.hidden));
    if (this.fromList.hidden) return;
    this.fromList.replaceChildren(
      ...this.openSessions.map((session, index) => {
        const { title, detail } = sessionChoice(session);
        const entry = element("li", index === this.fromIndex ? "groups-from-item selected" : "groups-from-item");
        entry.setAttribute("role", "option");
        entry.setAttribute("aria-selected", String(index === this.fromIndex));
        entry.append(element("span", "groups-from-title", title), element("span", "groups-from-detail", detail));
        // Keeps the focus on the button, whose blur closes the list.
        entry.addEventListener("mousedown", (event) => event.preventDefault());
        entry.addEventListener("click", () => this.fromSession(index));
        return entry;
      }),
    );
    this.fromList.children[this.fromIndex]?.scrollIntoView({ block: "nearest" });
  }

  // Down and Up open the list and move in it, Enter takes the session, Escape closes the list
  // without closing the page.
  onFromKey(event) {
    const open = !this.fromList.hidden;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const count = this.openSessions.length;
      if (open && count) this.fromIndex = (this.fromIndex + (event.key === "ArrowDown" ? 1 : count - 1)) % count;
      this.toggleFrom(true);
    } else if (event.key === "Enter" && open) {
      event.preventDefault();
      this.fromSession(this.fromIndex);
    } else if (event.key === "Escape" && open) {
      event.preventDefault();
      event.stopPropagation();
      this.toggleFrom(false);
    }
  }

  fromSession(index) {
    const session = this.openSessions[index];
    this.toggleFrom(false);
    if (!session) return;
    this.account = session.account;
    this.directory.value = homeShort(session.directory);
    this.renderAccounts();
    this.show();
  }

  async show() {
    const directory = this.directory.value.trim();
    if (!this.account || !directory) return;
    // The folder is chosen: its suggestions would hide the table.
    this.folder.show([]);
    const request = ++this.requests.session;
    this.warnings.textContent = "";
    this.table.replaceChildren(element("p", "muted", "reading…"));
    this.others.replaceChildren();
    let mine;
    try {
      mine = await invoke("session_effective", { account: this.account, directory });
    } catch (error) {
      if (request === this.requests.session) this.table.replaceChildren(element("p", "error", `${error}`));
      return;
    }
    if (request !== this.requests.session) return;
    this.render(mine, directory);
    this.renderOthers(mine, directory, request);
  }

  render(mine, directory) {
    const { zone, projects } = summary(mine);
    const parts = [`${this.account} in ${directory}`, zone ? `memory zone ${zone}` : "no memory zone"];
    if (projects.length) parts.push(`projects ${projects.join(" then ")}`);
    this.summaryLine.textContent = parts.join(" · ");
    const found = rows(mine);
    if (found.length === 0) {
      this.table.replaceChildren(element("p", "muted", "kindric adds nothing here: the session gets what its account has."));
    } else {
      const head = element("div", "groups-row groups-row-head");
      head.setAttribute("role", "row");
      for (const name of ["kind", "name", "from", "gets it?"]) head.append(element("span", "", name));
      this.table.replaceChildren(
        head,
        ...found.map((item) => {
          const state = stateText(item.state);
          const row = element("div", `groups-row groups-${state.tone}`);
          row.setAttribute("role", "row");
          row.append(element("span", "groups-kind", item.kind), element("span", "groups-name", item.name), element("span", "", originText(item.origin)), element("span", "groups-state", state.text));
          return row;
        }),
      );
    }
    this.warnings.textContent = mine.warnings.join("\n");
  }

  async renderOthers(mine, directory, request) {
    const boxes = [];
    for (const other of otherAgents(this.accounts, mine.agent)) {
      let theirs;
      try {
        theirs = await invoke("session_effective", { account: other.name, directory });
      } catch {
        continue;
      }
      if (request !== this.requests.session) return;
      const { notGiven, missing } = differences(mine, theirs);
      const box = element("div", "groups-other");
      const title = element("div", "groups-other-title");
      title.append(letterOf(other.agent), element("strong", "", other.name));
      box.append(title);
      if (notGiven.length === 0 && missing.length === 0) box.append(element("span", "muted", "the same"));
      if (missing.length) box.append(element("span", "muted", `without ${missing.map((item) => `${item.kind} ${item.name}`).join(", ")}`));
      for (const item of notGiven) box.append(element("span", `groups-${stateText(item.state).tone}`, `${item.name}: ${stateText(item.state).text}`));
      boxes.push(box);
    }
    if (request !== this.requests.session) return;
    if (boxes.length) boxes.unshift(element("h2", "groups-others-title", "same folder, other agents"));
    boxes.push(element("p", "groups-note", "Only what kindric adds is listed: plugins you installed in an account come on top."));
    this.others.replaceChildren(...boxes);
  }
}
