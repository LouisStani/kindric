// The page of the groups (F5). Its view « a session »: pick an account and a folder, or an open
// session, and see what kindric gives that session, item by item with where it comes from, and
// what the other agents would get there. Rust works it out (`session_effective`), the same way
// as the launch; groups-board.js turns it into words.

import { DirectoryField } from "./directories.js";
import { agentLetter, differences, originText, otherAgents, rows, stateText, summary } from "./groups-board.js";

const { invoke } = window.__TAURI__.core;

const HINT = "enter show · tab complete the folder · esc close";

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
    dialog.querySelector(".groups-hint").textContent = HINT;
    this.accounts = [];
    this.account = null;
    this.request = 0;
    this.form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.show();
    });
    this.sessions.addEventListener("change", () => this.fromSession());
  }

  async open() {
    this.dialog.showModal();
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
    const request = ++this.request;
    this.warnings.textContent = "";
    this.table.replaceChildren(element("p", "muted", "reading…"));
    this.others.replaceChildren();
    let mine;
    try {
      mine = await invoke("session_effective", { account: this.account, directory });
    } catch (error) {
      if (request === this.request) this.table.replaceChildren(element("p", "error", `${error}`));
      return;
    }
    if (request !== this.request) return;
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
      if (request !== this.request) return;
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
    if (request !== this.request) return;
    if (boxes.length) boxes.unshift(element("h2", "groups-others-title", "same folder, other agents"));
    boxes.push(element("p", "groups-note", "Only what kindric adds is listed: plugins you installed in an account come on top."));
    this.others.replaceChildren(...boxes);
  }
}
