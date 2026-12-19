// One agent, in the agents page (F6, agents-page.js; decisions 678, 686, 687, 848): the one opened,
// to change, or a new one; beside it who gets it, the checks, which run as it is typed (one marked
// « ! » in red stops the saving), and « try it », which asks haiku which agent it would hand a few
// typical requests to (agent_try.rs). It also reads the agents the columns show (agents-manage.js).
// Rust writes the files (agents.rs).

import { ROLES, changed, checks, modelChoices, placeName, reachLines, roleAdds, roleOf, savable, toolsOf, tryAccount, tryLines, tryNote } from "./agents-board.js";
import { icon } from "./icons.js";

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

const TOOLS = [
  ["claude", "Claude Code"],
  ["codex", "Codex"],
  ["opencode", "OpenCode"],
];
const REACH_WORDS = { given: "gets it", trust: "gets it in a trusted project only", none: "does not get it" };
const SIGNS = { good: "✓", bad: "!", note: "·" };

// « Claude Code Codex OpenCode », each in the tone of what its sessions get (reachOf).
export function reachWords(reach) {
  const box = element("p", "agents-reach");
  for (const [key, tool] of TOOLS) {
    const word = element("span", `agents-reach-${reach[key]}`, tool);
    word.title = `${tool} ${REACH_WORDS[reach[key]]}`;
    box.append(word);
  }
  return box;
}

// A line of a check or of a try, its sign before it.
function signed({ tone, text }) {
  const line = element("p", `agents-check agents-check-${tone}`);
  line.append(element("b", "", SIGNS[tone] ?? "·"), element("span", "", text));
  return line;
}

export class AgentsView {
  // `accounts()`: the accounts, `{ name, agent, isolated }`; `onChange()`: the agents were read again;
  // `onBack()`: back to the columns; `onRemoved(said)`: the agent was removed, in words.
  constructor(box, { accounts, onChange, onBack, onRemoved }) {
    this.box = box;
    this.accounts = accounts;
    this.onChange = onChange;
    this.onBack = onBack;
    this.onRemoved = onRemoved;
    // The typical requests typed under « try it », kept while the app runs, and the last try:
    // { result } or { error }, or null.
    this.requests = "";
    this.tried = null;
    this.trying = false;
    this.agents = [];
    // The agents kindric does not keep, in the folders of the projects and in the mods (agents_found).
    this.found = [];
    this.zones = [];
    // zone → its folders, from projects_overview.
    this.folders = new Map();
    // The agent being changed, { zone, file }, or null for a new one.
    this.picked = null;
    // Whether Escape was pressed once with changes not saved.
    this.warned = false;
    // Whether a save is under way, from the writing to the list read again.
    this.saving = false;
    this.draft = null;
    // The removal waiting for its yes.
    this.confirming = false;
    this.error = "";
  }

  // Reads the agents and the projects again; keeps the agent picked when it is still there, and what
  // is written of a new one.
  async load() {
    try {
      const [agents, projects, found] = await Promise.all([invoke("agents_list"), invoke("projects_overview").catch(() => []), invoke("agents_found").catch(() => [])]);
      this.agents = agents;
      this.found = found;
      this.zones = projects.map((project) => project.zone);
      this.folders = new Map(projects.map((project) => [project.zone, project.folders]));
      this.error = "";
    } catch (error) {
      this.agents = [];
      this.error = `${error}`;
    }
    const kept = this.agents.findIndex((agent) => this.isPicked(agent));
    if (kept >= 0) this.pick(kept);
    else if (this.picked || !this.draft) this.startNew();
    else {
      // The page can be read while a new agent's name is typed: it keeps the keys.
      const typing = Boolean(this.nameField) && document.activeElement === this.nameField;
      this.draw();
      if (typing) this.focusName();
    }
    this.onChange?.();
  }

  isPicked(agent) {
    return Boolean(this.picked) && agent.file === this.picked.file && agent.zone === this.picked.zone;
  }

  // The agent the draft was read from, or null for a new one.
  original() {
    return this.agents.find((agent) => this.isPicked(agent)) ?? null;
  }

  // Whether the draft differs from the agent it was read from.
  hasChanges() {
    return Boolean(this.draft) && changed(this.draft, this.original());
  }

  // Changes not saved; once Escape was pressed with them, the next one goes on without them.
  // While a save runs, the changes are being written, not left.
  unsaved() {
    if (this.saving || this.warned || !this.hasChanges()) return false;
    this.warned = true;
    this.setNotice("not saved: go back again to leave without saving.");
    return true;
  }

  // Leaves the changes not saved: the agent as it was read, or a new one emptied.
  discard() {
    const index = this.agents.findIndex((agent) => this.isPicked(agent));
    if (index >= 0) this.pick(index);
    else this.startNew(this.draft?.zone ?? null);
  }

  // Opens the agent of the file `file` in `zone`, or a new one there when `file` is null.
  open(zone, file) {
    const index = file === null ? -1 : this.agents.findIndex((agent) => agent.zone === zone && agent.file === file);
    if (index >= 0) this.pick(index);
    else this.startNew(zone);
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

  startNew(zone = null) {
    this.picked = null;
    this.tried = null;
    this.warned = false;
    this.draft = { name: "", zone, description: "", tools: ROLES[0].tools, role: "read", custom: null, model: null, others: [], instructions: "" };
    this.confirming = false;
    this.notice = "";
    this.draw();
  }

  // Draws the view again, each column scrolled where it was.
  draw() {
    const scrolled = [...this.box.querySelectorAll("[data-keep]")].map((node) => [node.dataset.keep, node.scrollTop]);
    const body = element("div", "agents-write");
    body.append(this.editor(), this.sideColumn());
    this.box.replaceChildren(this.head(), body);
    if (this.error) body.before(element("p", "agents-error", this.error));
    for (const [key, top] of scrolled) {
      const node = this.box.querySelector(`[data-keep="${key}"]`);
      if (node) node.scrollTop = top;
    }
    this.drawChecks();
  }

  // The way back, the agent's name, whether it is saved, then what to do with it.
  head() {
    const head = element("div", "page-head");
    const back = button("", () => this.onBack(), "page-crumb agents-back");
    back.append(icon("back"), "agents");
    const title = element("h1", "agents-title", this.picked ? this.original()?.name || this.picked.file : `new agent for ${placeName(this.draft.zone)}`);
    this.noticeLine = element("p", "page-state agents-notice");
    this.noticeLine.setAttribute("role", "status");
    const actions = element("div", "agents-actions");
    if (this.picked) {
      actions.append(button(this.confirming ? `remove ${this.draft.name}: sure?` : "remove", () => this.remove(), this.confirming ? "page-button danger" : "page-button"));
    }
    this.saveButton = element("button", "page-button main", this.picked ? "save" : "add");
    this.saveButton.type = "submit";
    this.saveButton.setAttribute("form", "agents-form");
    actions.append(this.saveButton);
    head.append(back, title, this.noticeLine, element("span", "page-grow"), actions);
    this.drawNotice();
    return head;
  }

  // Who gets it, the checks and « try it »: beside the agent, in sight while it is written.
  sideColumn() {
    const column = element("aside", "agents-side");
    column.dataset.keep = "side";
    const reach = element("dl", "agents-reach-lines");
    for (const line of reachLines(this.draft.zone)) reach.append(element("dt", "", line.agent), element("dd", "", line.text));
    this.checksBox = element("div", "agents-checks");
    column.append(element("h2", "", "who gets it"), reach, element("h2", "", "checks"), this.checksBox, ...this.tryParts());
    return column;
  }

  editor() {
    const draft = this.draft;
    const form = element("form", "agents-editor");
    form.id = "agents-form";
    form.dataset.keep = "editor";
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.save();
    });
    const field = (label, control, tag = "label") => {
      const line = element(tag, "agents-field");
      line.append(element("span", "muted", label), control);
      return line;
    };
    const name = element("input");
    name.value = draft.name;
    name.spellcheck = false;
    name.autocomplete = "off";
    name.placeholder = "e.g. reviewer";
    name.addEventListener("input", () => this.change({ name: name.value }));
    this.nameField = name;

    const place = element("select");
    for (const zone of [null, ...this.zones]) {
      const option = element("option", "", zone === null ? "all sessions" : `project ${zone}`);
      option.value = zone ?? "";
      option.selected = zone === draft.zone;
      place.append(option);
    }
    place.addEventListener("change", () => {
      this.change({ zone: place.value || null });
      this.draw();
    });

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
    roles.setAttribute("role", "group");
    roles.setAttribute("aria-label", "what it may do");
    const choices = draft.role === "custom" ? [...ROLES, { id: "custom", label: "as written" }] : ROLES;
    for (const role of [...choices, { id: "all", label: "every tool" }]) {
      const choice = button(role.label, () => {
        this.change({ role: role.id, tools: toolsOf(role.id, draft.custom) });
        this.draw();
      });
      choice.append(element("span", "", roleAdds(role.id, draft.custom)));
      choice.setAttribute("aria-pressed", String(role.id === draft.role));
      roles.append(choice);
    }

    const instructions = element("textarea", "agents-instructions");
    instructions.value = draft.instructions;
    instructions.spellcheck = false;
    instructions.placeholder = "what the agent does, step by step, and what it answers";
    instructions.addEventListener("input", () => this.change({ instructions: instructions.value }));

    const three = element("div", "agents-three");
    three.append(field("name", name), field("for", themed(place)), field("model", themed(model)));
    const fills = field("instructions", instructions);
    fills.classList.add("agents-fills");
    form.append(three, field("when should a session call it?", description), field("what it may do", roles, "div"), fills);
    return form;
  }

  // Typical requests, one per line, and which agent a session would hand each to.
  tryParts() {
    const requests = element("textarea", "agents-try-requests");
    requests.value = this.requests;
    requests.rows = 3;
    requests.placeholder = "review my last commit";
    requests.setAttribute("aria-label", "typical requests, one per line");
    requests.addEventListener("input", () => (this.requests = requests.value));
    const run = button(this.trying ? "trying…" : "try it", () => this.tryIt(), "page-button");
    run.disabled = this.trying;
    const parts = [element("h2", "", "try it"), element("p", "agents-small", "Which agent would a session call? One request per line, about 0.01 $."), requests, run];
    if (this.tried?.error) parts.push(signed({ tone: "bad", text: this.tried.error }));
    if (this.tried?.result) {
      for (const line of tryLines(this.tried.result)) parts.push(signed(line));
      parts.push(element("p", "agents-small", tryNote(this.tried.result)));
    }
    return parts;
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
    this.notice = "";
    this.drawNotice();
    this.drawChecks();
  }

  drawChecks() {
    if (!this.checksBox) return;
    const found = checks(this.draft, this.agents, this.picked);
    this.checksBox.replaceChildren(...found.map(signed));
    this.saveButton.disabled = !savable(found);
  }

  // Rust writes it in its place and takes the file it was read from away, here or in another
  // place, once the new one is written. On an error the list is read again: part of it may be done.
  async save() {
    const draft = this.draft;
    const agent = { name: draft.name.trim(), description: draft.description.trim(), tools: draft.tools, model: draft.model ?? null, instructions: draft.instructions };
    this.saving = true;
    try {
      await invoke("agent_save", { zone: draft.zone, previous: this.picked, agent });
      this.picked = { zone: draft.zone, file: agent.name };
      await this.load();
      this.setNotice("saved: sessions get it from their next start.");
    } catch (error) {
      await this.load();
      this.setNotice(`${error}`);
    } finally {
      this.saving = false;
    }
  }

  async remove() {
    if (!this.confirming) {
      this.confirming = true;
      this.draw();
      return;
    }
    const name = this.draft.name;
    const zone = this.picked.zone;
    try {
      await invoke("agent_remove", { zone, file: this.picked.file });
    } catch (error) {
      this.setNotice(`${error}`);
      return;
    }
    this.picked = null;
    this.draft = null;
    await this.load();
    this.onRemoved(`${name} removed from ${placeName(zone)}: sessions lose it from their next start.`);
  }

  focusName() {
    this.nameField?.focus();
  }

  setNotice(text) {
    this.notice = text;
    this.drawNotice();
  }

  // What was just done or refused, else whether changes wait to be saved.
  drawNotice() {
    if (!this.noticeLine) return;
    const text = this.notice || (this.hasChanges() ? "not saved" : "");
    this.noticeLine.textContent = text;
    this.noticeLine.title = text;
  }
}
