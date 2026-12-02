// The page of the groups (F5). Its view « a session »: pick an account and a folder, or an open
// session, and see what kindric gives that session, item by item with where it comes from, and
// what the other agents would get there. Rust works it out (`session_effective`), the same way
// as the launch; groups-board.js turns it into words.

import { DirectoryField } from "./directories.js";
import { KINDS, agentLetter, differences, linkWarning, originText, otherAgents, projectBadges, reachLetters, rows, stateText, summary } from "./groups-board.js";

const { invoke } = window.__TAURI__.core;

const VIEWS = ["groups", "projects", "session"];

const HINTS = {
  groups: "f5 projects · esc close",
  projects: "f5 a session · esc close",
  session: "enter show · tab complete the folder · f5 groups · esc close",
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
    this.sessions = dialog.querySelector(".groups-sessions");
    this.summaryLine = dialog.querySelector(".groups-summary");
    this.table = dialog.querySelector(".groups-table");
    this.others = dialog.querySelector(".groups-others");
    this.warnings = dialog.querySelector(".groups-warnings");
    this.hint = dialog.querySelector(".groups-hint");
    this.tabs = [...dialog.querySelectorAll(".groups-view")];
    this.sessionView = dialog.querySelector(".groups-session");
    this.projectsView = dialog.querySelector(".groups-projects");
    this.groupsView = dialog.querySelector(".groups-groups");
    this.groupColumns = dialog.querySelector(".groups-group-columns");
    this.columns = this.projectsView.querySelector(".groups-columns");
    this.legend = dialog.querySelector(".groups-legend");
    this.viewName = "groups";
    for (const tab of this.tabs) tab.addEventListener("click", () => this.switchTo(tab.dataset.view));
    // F5 opens the page; pressed in it, it shows the next view.
    dialog.addEventListener("keydown", (event) => {
      if (event.key !== "F5") return;
      event.preventDefault();
      this.switchTo(VIEWS[(VIEWS.indexOf(this.viewName) + 1) % VIEWS.length]);
    });
    this.accounts = [];
    this.account = null;
    // One count per view: an answer is shown only if no newer request of its view went out.
    this.requests = { groups: 0, projects: 0, session: 0 };
    this.form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.show();
    });
    this.sessions.addEventListener("change", () => this.fromSession());
  }

  // Shows the view `name`: "groups", "projects" or "session".
  switchTo(name) {
    this.viewName = name;
    for (const tab of this.tabs) tab.setAttribute("aria-selected", String(tab.dataset.view === name));
    this.sessionView.hidden = name !== "session";
    this.projectsView.hidden = name !== "projects";
    this.groupsView.hidden = name !== "groups";
    this.hint.textContent = HINTS[name];
    if (name === "projects") this.showProjects();
    else if (name === "groups") this.showGroups();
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
    this.groupColumns.replaceChildren(...groups.map((group) => this.groupColumn(group)));
  }

  groupColumn(group) {
    const column = element("section", "groups-project");
    column.setAttribute("aria-label", `group ${group.name}`);
    const head = element("div", "groups-project-head");
    const title = element("div", "groups-project-title");
    title.append(element("h2", "", group.name), element("span", group.closed ? "groups-badge groups-badge-reserved" : "groups-badge groups-badge-open", group.closed ? "closed" : "open"));
    const members = element("div", "groups-members");
    for (const member of group.members) {
      const chip = element("span", "groups-member");
      chip.append(letterOf(member.agent), document.createTextNode(member.name));
      members.append(chip);
    }
    if (group.members.length === 0) members.append(element("span", "muted", "no account"));
    head.append(title, members);
    column.append(head);
    if (group.items.length === 0) column.append(element("p", "muted groups-project-note", "Shares nothing yet but its accounts' MCP servers."));
    this.appendKinds(column, group.items);
    for (const text of group.warnings) column.append(element("p", "groups-project-warning", text));
    return column;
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
    column.append(head);
    if (empty) {
      column.append(element("p", "muted groups-project-note", "Gives nothing yet: its sessions get their groups and the memory of the zone."));
    }
    this.appendKinds(column, project.items);
    const warning = linkWarning(project);
    if (warning) column.append(element("p", "groups-project-warning", warning));
    for (const text of project.warnings) column.append(element("p", "groups-project-warning", text));
    return column;
  }

  async open() {
    this.dialog.showModal();
    this.switchTo(this.viewName);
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
    const sessions = all.filter((session) => !session.hidden);
    const first = element("option", "", "from an open session…");
    first.value = "";
    this.sessions.replaceChildren(
      first,
      ...sessions.map((session, index) => {
        const option = element("option", "", `${session.title} · ${session.account} · ${session.directory}`);
        option.value = String(index);
        return option;
      }),
    );
    this.openSessions = sessions;
  }

  fromSession() {
    const session = this.openSessions[Number(this.sessions.value)];
    if (!session) return;
    this.account = session.account;
    this.directory.value = session.directory;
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
    const { zone, projects, groups } = summary(mine);
    const parts = [`${this.account} in ${directory}`, zone ? `memory zone ${zone}` : "no memory zone"];
    if (projects.length) parts.push(`projects ${projects.join(" then ")}`);
    if (groups.length) parts.push(`groups ${groups.join(", ")}`);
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
