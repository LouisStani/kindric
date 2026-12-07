// The category « agents » of the settings (decisions 619-621, 674, 678): on the left the agents
// kindric gives the sessions, where each goes and what Claude Code (C), Codex (X) and OpenCode (O)
// get of it; on the right the agent picked, to change, or a new one. The checks run as it is
// typed, and one marked « ! » in red stops the saving. Rust writes the files (agents.rs).
// « try it » asks haiku which agent it would hand a few typical requests to (agent_try.rs).

import { ROLES, changed, checks, modelChoices, placeName, reachOf, roleOf, savable, searchText, toolsOf, tryAccount, tryLines, tryNote } from "./agents-board.js";

const { invoke } = window.__TAURI__.core;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, onClick, className) {
  const node = element("button", className, text);
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

// The system draws a select in its own grey: drawn like a field, with an arrow of the theme.
function themed(select) {
  const box = element("span", "agents-select");
  box.append(select);
  return box;
}

const LETTERS = [
  ["claude", "C", "Claude Code"],
  ["codex", "X", "Codex"],
  ["opencode", "O", "OpenCode"],
];
const REACH_WORDS = { given: "gets it", trust: "gets it in a trusted project only", none: "does not get it" };

export class AgentsView {
  // `accounts()`: the accounts of the settings, `{ name, agent, isolated }`.
  constructor(box, { accounts }) {
    this.box = box;
    this.accounts = accounts;
    // The typical requests typed under « try it », kept while the settings are open, and the
    // last try: { result } or { error }, or null.
    this.requests = "";
    this.tried = null;
    this.trying = false;
    this.agents = [];
    this.zones = [];
    // The agent being changed, { zone, file }, or null for a new one.
    this.picked = null;
    // Whether Escape was pressed once with changes not saved.
    this.warned = false;
    this.draft = null;
    // The removal waiting for its yes.
    this.confirming = false;
    this.error = "";
  }

  // Reads the agents and the projects again; keeps the agent picked when it is still there.
  async load() {
    try {
      const [agents, projects] = await Promise.all([invoke("agents_list"), invoke("projects_overview").catch(() => [])]);
      this.agents = agents;
      this.zones = projects.map((project) => project.zone);
      this.error = "";
    } catch (error) {
      this.agents = [];
      this.error = `${error}`;
    }
    const kept = this.picked && this.agents.findIndex((agent) => this.isPicked(agent));
    if (kept !== null && kept >= 0) this.pick(kept);
    else if (this.agents.length) this.pick(0);
    else this.startNew();
  }

  isPicked(agent) {
    return Boolean(this.picked) && agent.file === this.picked.file && agent.zone === this.picked.zone;
  }

  // The agent the draft was read from, or null for a new one.
  original() {
    return this.agents.find((agent) => this.isPicked(agent)) ?? null;
  }

  // Changes not saved; once Escape was pressed with them, the next one closes.
  unsaved() {
    if (!this.draft || !changed(this.draft, this.original()) || this.warned) return false;
    this.warned = true;
    this.setNotice("not saved: Escape again to close without saving.");
    return true;
  }

  pick(index) {
    const agent = this.agents[index];
    this.tried = null;
    this.picked = { zone: agent.zone, file: agent.file };
    this.warned = false;
    this.draft = { ...agent, tools: agent.tools, role: roleOf(agent.tools), custom: agent.tools };
    this.confirming = false;
    this.notice = "";
    this.draw();
  }

  startNew() {
    this.picked = null;
    this.tried = null;
    this.warned = false;
    this.draft = { name: "", zone: null, description: "", tools: ROLES[0].tools, role: "read", custom: null, model: null, others: [], instructions: "" };
    this.confirming = false;
    this.notice = "";
    this.draw();
  }

  draw() {
    this.box.dataset.search = ["agents subagents new agent", ...this.agents.map(searchText)].join(" ");
    const body = element("div", "agents-body");
    body.append(this.listColumn(), this.editor());
    this.box.replaceChildren(body);
    if (this.error) this.box.prepend(element("p", "agents-error", this.error));
    this.drawChecks();
  }

  listColumn() {
    const column = element("div", "agents-list");
    if (!this.agents.length) column.append(element("p", "muted", "no agent yet."));
    this.agents.forEach((agent, index) => {
      const picked = this.isPicked(agent);
      const item = element("button", `agents-item${picked ? " chosen" : ""}`);
      item.type = "button";
      const head = element("span", "agents-item-head");
      head.append(element("span", "agents-name", agent.name), element("span", "agents-place", placeName(agent.zone)), this.letters(reachOf(agent)));
      const description = agent.description.trim() ? element("span", "agents-description", agent.description) : element("span", "agents-description agents-bad", "no description");
      item.append(head, description);
      item.addEventListener("click", () => this.pick(index));
      column.append(item);
    });
    column.append(button("+ new agent…", () => this.startNew(), "agents-new"));
    return column;
  }

  letters(reach) {
    const box = element("span", "agents-reach");
    for (const [key, letter, agent] of LETTERS) {
      const mark = element("span", `agents-reach-${reach[key]}`, letter);
      mark.title = `${agent} ${REACH_WORDS[reach[key]]}`;
      box.append(mark);
    }
    return box;
  }

  editor() {
    const draft = this.draft;
    const form = element("form", "agents-editor");
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.save();
    });
    const field = (label, control) => {
      const line = element("label", "agents-field");
      line.append(element("span", "muted", label), control);
      return line;
    };
    const name = element("input");
    name.value = draft.name;
    name.spellcheck = false;
    name.autocomplete = "off";
    name.placeholder = "e.g. reviewer";
    name.addEventListener("input", () => this.change({ name: name.value }));

    const place = element("select");
    for (const zone of [null, ...this.zones]) {
      const option = element("option", "", zone === null ? "all sessions" : `project ${zone}`);
      option.value = zone ?? "";
      option.selected = zone === draft.zone;
      place.append(option);
    }
    place.addEventListener("change", () => this.change({ zone: place.value || null }));

    const model = element("select");
    for (const choice of modelChoices(draft.model)) {
      const option = element("option", "", choice.label);
      option.value = choice.value ?? "";
      option.selected = choice.value === (draft.model ?? null);
      model.append(option);
    }
    model.addEventListener("change", () => this.change({ model: model.value || null }));

    const description = element("textarea", "agents-short");
    description.value = draft.description;
    description.rows = 2;
    description.placeholder = "what it does, and when a session should call it";
    description.addEventListener("input", () => this.change({ description: description.value }));

    const roles = element("div", "agents-roles");
    const choices = draft.role === "custom" ? [...ROLES, { id: "custom", label: "as written" }] : ROLES;
    for (const role of [...choices, { id: "all", label: "every tool" }]) {
      const choice = button(role.label, () => {
        this.change({ role: role.id, tools: toolsOf(role.id, draft.custom) });
        this.draw();
      });
      choice.setAttribute("aria-pressed", String(role.id === draft.role));
      roles.append(choice);
    }
    const toolLine = element("p", "agents-tools muted", draft.tools ? draft.tools.join(", ") : "every tool Claude Code has");

    const instructions = element("textarea", "agents-instructions");
    instructions.value = draft.instructions;
    instructions.rows = 8;
    instructions.spellcheck = false;
    instructions.placeholder = "what the agent does, step by step, and what it answers";
    instructions.addEventListener("input", () => this.change({ instructions: instructions.value }));

    this.checksBox = element("div", "agents-checks");
    this.noticeLine = element("p", "agents-notice muted", this.notice ?? "");
    const actions = element("div", "agents-actions");
    this.saveButton = element("button", "", this.picked ? "save" : "add");
    this.saveButton.type = "submit";
    actions.append(this.saveButton);
    if (this.picked) {
      actions.append(button(this.confirming ? `remove ${this.draft.name}: sure?` : "remove", () => this.remove(), this.confirming ? "danger" : ""));
    }
    form.append(
      field("name", name),
      field("for", themed(place)),
      field("model", themed(model)),
      field("when should a session call it? (its description)", description),
      field("what it may do", roles),
      toolLine,
      field("instructions", instructions),
      this.checksBox,
      actions,
      this.noticeLine,
      this.tryBox(),
    );
    return form;
  }

  // Typical requests, one per line, and which agent a session would hand each to.
  tryBox() {
    const box = element("div", "agents-try");
    const requests = element("textarea", "agents-try-requests");
    requests.value = this.requests;
    requests.rows = 3;
    requests.placeholder = "typical requests, one per line: « review my last commit »";
    requests.addEventListener("input", () => (this.requests = requests.value));
    const run = button(this.trying ? "trying…" : "try it", () => this.tryIt());
    run.disabled = this.trying;
    const head = element("div", "agents-try-head");
    head.append(element("span", "", "try it"), element("span", "muted", "which agent would a session call? haiku, with no tool, about 0.01 $"));
    box.append(head, requests, run);
    if (this.tried?.error) box.append(element("p", "agents-check-bad", this.tried.error));
    if (this.tried?.result) {
      for (const line of tryLines(this.tried.result)) box.append(element("p", `agents-check-${line.tone}`, line.text));
      box.append(element("p", "agents-check-note", tryNote(this.tried.result)));
    }
    return box;
  }

  async tryIt() {
    const draft = this.draft;
    const accounts = this.accounts();
    this.trying = true;
    this.tried = null;
    this.draw();
    try {
      const usages = await invoke("account_usage", { accounts: accounts.map((account) => account.name) }).catch(() => []);
      const account = tryAccount(accounts, usages);
      if (!account) throw new Error("no Claude Code account outside a closed group to try on");
      const agent = { name: draft.name.trim(), description: draft.description.trim(), tools: draft.tools, model: draft.model ?? null, instructions: draft.instructions };
      const requests = this.requests.split("\n");
      this.tried = { result: await invoke("agent_try", { account, zone: draft.zone, previous: this.picked, agent, requests }) };
    } catch (error) {
      this.tried = { error: `${error.message ?? error}` };
    }
    this.trying = false;
    this.draw();
  }

  change(fields) {
    Object.assign(this.draft, fields);
    this.confirming = false;
    this.warned = false;
    this.drawChecks();
  }

  drawChecks() {
    if (!this.checksBox) return;
    const found = checks(this.draft, this.agents, this.picked);
    this.checksBox.replaceChildren(
      ...found.map((check) => element("p", `agents-check-${check.tone}`, `${check.tone === "good" ? "✓" : check.tone === "bad" ? "!" : "·"} ${check.text}`)),
    );
    this.saveButton.disabled = !savable(found);
  }

  // Rust writes it in its place and takes the file it was read from away, here or in another
  // place, once the new one is written. On an error the list is read again: part of it may be done.
  async save() {
    const draft = this.draft;
    const agent = { name: draft.name.trim(), description: draft.description.trim(), tools: draft.tools, model: draft.model ?? null, instructions: draft.instructions };
    try {
      await invoke("agent_save", { zone: draft.zone, previous: this.picked, agent });
      this.picked = { zone: draft.zone, file: agent.name };
      await this.load();
      this.setNotice("saved: sessions get it from their next start.");
    } catch (error) {
      await this.load();
      this.setNotice(`${error}`);
    }
  }

  async remove() {
    if (!this.confirming) {
      this.confirming = true;
      this.draw();
      return;
    }
    try {
      await invoke("agent_remove", { zone: this.picked.zone, file: this.picked.file });
      this.picked = null;
      await this.load();
      this.setNotice("removed: sessions lose it from their next start.");
    } catch (error) {
      this.setNotice(`${error}`);
    }
  }

  setNotice(text) {
    this.notice = text;
    if (this.noticeLine) this.noticeLine.textContent = text;
  }
}
