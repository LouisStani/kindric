// The blueprint editor (decision 796-3, screen 2 of the mockups): the canvas, a list to add a node,
// the settings of the node chosen on the right, and the problems of the last check. Each change is
// saved half a second later, problems or not (a blueprint with problems is kept, only not
// launched); the check comes back with the save. The helper agent (796-4) comes in its own step.

import { icon } from "./icons.js";
import { KIND_ICONS } from "./workflows-board.js";
import { ADDABLE, AGENTS, KIND_NAMES, METHODS, NODE_HEIGHT, NODE_WIDTH, OPS, arranged, before, connect, emptyBlueprint, freeSpot, givesOf, newNode, onGridAll, opTakesValue, problemsByNode, sourcesOf, stacked, usedNotNeeded, withoutNode, writesItsGives } from "./workflows-graph.js";
import { WorkflowCanvas, sameEdge } from "./workflows-canvas.js";
import { differs } from "./workflows-helper-talk.js";
import { WorkflowHelper } from "./workflows-helper.js";

const { invoke } = window.__TAURI__.core;

const SAVE_AFTER = 500;
// How long « delete » waits for its second click.
const CONFIRM_MS = 4000;
const DAYS = [
  ["mon", "M"],
  ["tue", "T"],
  ["wed", "W"],
  ["thu", "T"],
  ["fri", "F"],
  ["sat", "S"],
  ["sun", "S"],
];
const EVENTS = [
  ["session_done", "a session's turn ends in the project"],
  ["pr_opened", "a pull request is opened in the project"],
];

export function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export function button(text, className, run) {
  const node = element("button", className, text);
  node.type = "button";
  node.addEventListener("click", run);
  return node;
}

// A labelled control of the panel.
export function field(label, ...controls) {
  const box = element("label", "wf-field");
  box.append(element("span", "wf-lbl", label), ...controls);
  return box;
}

export function input(value, onInput, { placeholder = "", area = false, code = false } = {}) {
  const node = element(area ? "textarea" : "input", code ? "wf-code" : "");
  if (!area) node.type = "text";
  node.value = value ?? "";
  node.placeholder = placeholder;
  node.spellcheck = false;
  node.addEventListener("input", () => onInput(node.value));
  return node;
}

// A <select> of [value, label] pairs, wrapped to be drawn in the theme's colours.
export function choice(options, value, onChange) {
  const wrap = element("span", "wf-select");
  const select = element("select");
  for (const [optionValue, label] of options) select.append(new Option(label, optionValue));
  select.value = value ?? "";
  select.addEventListener("change", () => onChange(select.value));
  wrap.append(select);
  return wrap;
}

function check(label, checked, onChange) {
  const box = element("label", "wf-check");
  const tick = element("input");
  tick.type = "checkbox";
  tick.checked = checked;
  tick.addEventListener("change", () => onChange(tick.checked));
  box.append(tick, element("span", "", label));
  return box;
}

export function section(title, ...children) {
  const box = element("div", "wf-section");
  box.append(element("div", "wf-lbl", title), ...children);
  return box;
}

export class WorkflowEditor {
  // `root`: the editor's section of the Workflows dialog. `page`: { context() → { accounts },
  // say(text), back() } of workflows-page.js.
  constructor(root, page) {
    this.root = root;
    this.page = page;
    this.nameField = root.querySelector(".wf-ed-name");
    this.stateText = root.querySelector(".wf-ed-state");
    this.deleteButton = root.querySelector(".wf-ed-delete");
    this.banner = root.querySelector(".wf-banner");
    this.palette = root.querySelector(".wf-palette");
    this.zoomText = root.querySelector(".wf-zoom");
    this.panel = root.querySelector(".wf-panel");
    this.projects = [];
    this.blueprint = null;
    this.problems = [];
    this.order = [];
    this.selected = null;
    this.dirty = false;
    this.saving = false;
    this.again = false;
    this.deleting = false;
    this.canvas = new WorkflowCanvas(root.querySelector(".wf-canvas"), {
      editable: true,
      on: {
        select: (selection) => this.select(selection),
        moved: () => this.changed(),
        connect: (from, to) => this.connect(from, to),
        flip: (edge) => this.flip(edge),
        zoomed: (scale) => {
          this.zoomText.textContent = `${Math.round(scale * 100)}%`;
        },
      },
    });
    this.locked = false;
    this.helper = new WorkflowHelper(root.querySelector(".wf-helper"), {
      context: () => this.page.context(),
      flush: () => this.keepPlaces(),
      lock: (on) => this.lock(on),
      reload: () => this.reload(),
    });
    root.querySelector(".wf-ed-back").addEventListener("click", () => this.page.back());
    root.querySelector(".wf-zoom-out").addEventListener("click", () => this.canvas.zoom(1 / 1.2));
    root.querySelector(".wf-zoom-in").addEventListener("click", () => this.canvas.zoom(1.2));
    this.zoomText.addEventListener("click", () => this.canvas.actualSize());
    root.querySelector(".wf-fit").addEventListener("click", () => this.fit());
    this.nameField.addEventListener("input", () => {
      this.blueprint.name = this.nameField.value;
      this.changed();
    });
    this.deleteButton.addEventListener("click", () => this.remove());
    root.querySelector(".wf-ed-launch").addEventListener("click", () => this.launch());
    root.addEventListener("keydown", (event) => {
      if (event.key !== "Delete" && event.key !== "Backspace") return;
      if (event.target.closest("input, textarea, select")) return;
      event.preventDefault();
      this.removeSelected();
    });
  }

  // Opens `checked` ({ blueprint, problems, order }), or a new blueprint when it is null.
  async open(checked) {
    this.blueprint = structuredClone(checked?.blueprint ?? emptyBlueprint("New workflow"));
    this.problems = checked?.problems ?? [];
    this.order = checked?.order ?? this.blueprint.nodes.map((node) => node.id);
    // Written without places: put in rows, kept with the next change.
    this.placed = stacked(this.blueprint.nodes);
    this.blueprint.nodes = this.placed ? arranged(this.blueprint, this.order) : onGridAll(this.blueprint.nodes);
    this.selected = null;
    this.dirty = !checked;
    this.deleting = false;
    this.nameField.value = this.blueprint.name;
    this.deleteButton.textContent = "delete";
    this.deleteButton.hidden = !checked;
    this.status(checked ? "saved" : "not saved yet");
    this.drawPalette();
    this.drawCanvas();
    this.drawPanel();
    // At once, not at the next frame: the nodes would move under a click just made.
    this.fit();
    if (!checked) await this.save();
    this.lock(false);
    await this.helper.open(this.blueprint.id ?? null);
    const projects = await invoke("projects_overview").catch(() => []);
    this.projects = [...new Set(projects.flatMap((project) => project.folders ?? []))].sort();
  }

  // Every node in view, none under the problems, the list to add a node or a loop's label.
  fit() {
    const goesBack = this.blueprint.edges?.some((edge) => this.order.indexOf(edge.to) !== -1 && this.order.indexOf(edge.to) <= this.order.indexOf(edge.from));
    this.canvas.fit({
      top: this.banner.hidden ? 40 : this.banner.offsetTop + this.banner.offsetHeight + 24,
      right: 40,
      bottom: 56,
      left: goesBack ? 130 : 40,
    });
  }

  // Before the helper reads the blueprint: saved, with the places the editor gave to nodes written
  // without any, so that what the helper moves does not pile up the others.
  async keepPlaces() {
    if (this.placed && this.blueprint?.id) this.dirty = true;
    this.placed = false;
    await this.flush();
  }

  // The editor is left: the helper's talk is no longer read.
  leave() {
    this.helper.close();
    this.lock(false);
  }

  // While the helper answers, nothing in the editor changes the blueprint: it is the helper's.
  lock(on) {
    this.locked = on;
    this.root.classList.toggle("wf-locked", on);
    this.nameField.disabled = on;
    this.deleteButton.disabled = on;
    this.root.querySelector(".wf-ed-launch").disabled = on;
    for (const box of [this.root.querySelector(".wf-canvas"), this.panel]) box.inert = on;
  }

  // The blueprint as saved, drawn again when it differs from the one shown: what the helper wrote.
  async reload() {
    const id = this.blueprint?.id;
    if (!id || this.dirty || this.saving) return;
    let checked;
    try {
      checked = await invoke("workflow_blueprint", { id });
    } catch {
      return;
    }
    if (this.blueprint?.id !== id || this.dirty) return;
    if (!differs(this.blueprint, checked.blueprint)) return;
    this.blueprint = structuredClone(checked.blueprint);
    this.problems = checked.problems;
    this.order = checked.order;
    this.blueprint.nodes = stacked(this.blueprint.nodes) ? arranged(this.blueprint, this.order) : onGridAll(this.blueprint.nodes);
    if (this.selected?.node && !this.blueprint.nodes.some((node) => node.id === this.selected.node)) this.selected = null;
    if (this.selected?.edge && !this.blueprint.edges.some((edge) => sameEdge(edge, this.selected.edge))) this.selected = null;
    this.nameField.value = this.blueprint.name;
    this.drawPalette();
    this.drawCanvas();
    this.drawPanel();
  }

  // Saves what is not saved yet: before going back to the list, closing or launching. Returns
  // once no save is on its way, the one already sent included.
  async flush() {
    clearTimeout(this.saveTimer);
    await this.save();
    while (this.saving) await new Promise((resolve) => setTimeout(resolve, 50));
  }

  // The blueprint as saved, with the problems of its check, to launch it: none when it could not
  // be saved, which the state of the head says.
  async launch() {
    await this.flush();
    if (!this.blueprint || this.dirty || !this.blueprint.id) return;
    this.page.launch({ blueprint: this.blueprint, problems: this.problems });
  }

  status(text, wrong = false) {
    this.stateText.textContent = text;
    this.stateText.classList.toggle("wrong", wrong);
  }

  // Something changed: drawn now, saved half a second after the last change. `panel`: the panel
  // is drawn again too (a row added or removed); typing in it does not redraw it.
  changed({ panel = false } = {}) {
    if (this.locked) return;
    this.dirty = true;
    this.status("editing");
    this.drawCanvas();
    if (panel) this.drawPanel();
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => this.save(), SAVE_AFTER);
  }

  async save() {
    if (this.saving) {
      this.again = true;
      return;
    }
    if (!this.dirty || !this.blueprint) return;
    this.saving = true;
    this.dirty = false;
    this.status("saving…");
    const sent = this.blueprint;
    try {
      const checked = await invoke("workflow_save", { blueprint: sent });
      if (!sent.id) {
        sent.id = checked.blueprint.id;
        this.deleteButton.hidden = false;
      }
      if (sent === this.blueprint) {
        this.problems = checked.problems;
        this.order = checked.order;
        this.status(this.dirty ? "editing" : "saved");
        this.drawCanvas();
        this.drawProblems();
      }
    } catch (error) {
      this.dirty = true;
      this.status(`not saved: ${error}`, true);
    }
    this.saving = false;
    if (this.again) {
      this.again = false;
      await this.save();
    }
  }

  // « delete », then « really delete? » for 4 s.
  async remove() {
    if (!this.deleting) {
      this.deleting = true;
      this.deleteButton.textContent = "really delete?";
      setTimeout(() => {
        this.deleting = false;
        this.deleteButton.textContent = "delete";
      }, CONFIRM_MS);
      return;
    }
    clearTimeout(this.saveTimer);
    this.dirty = false;
    try {
      await invoke("workflow_delete", { id: this.blueprint.id });
      this.page.say(`« ${this.blueprint.name} » is removed.`);
      this.blueprint = null;
      this.page.back();
    } catch (error) {
      this.page.say(String(error));
    }
  }

  drawCanvas() {
    this.canvas.draw(this.blueprint, { order: this.order, problems: problemsByNode(this.problems), selected: this.selected });
    this.drawBanner();
  }

  drawBanner() {
    this.banner.hidden = this.problems.length === 0;
    this.banner.replaceChildren(element("b", "", `▲ ${this.problems.length} problem${this.problems.length === 1 ? "" : "s"}: it can be saved, not launched`));
    for (const problem of this.problems.slice(0, 3)) {
      const node = this.blueprint.nodes.find((one) => one.id === problem.node);
      const line = element("button", "wf-banner-line", node ? `${node.title}: ${problem.message}` : problem.message);
      line.type = "button";
      line.disabled = !node;
      line.addEventListener("click", () => this.select({ node: node.id }));
      this.banner.append(line);
    }
    if (this.problems.length > 3) this.banner.append(element("span", "muted", `and ${this.problems.length - 3} more, in the panel with nothing chosen`));
  }

  drawPalette() {
    const hasStart = this.blueprint.nodes.some((node) => node.kind === "start");
    this.palette.replaceChildren(element("div", "wf-lbl", "add a node"));
    for (const [kind, label] of ADDABLE) {
      if (kind === "start" && hasStart) continue;
      const add = button("", "wf-add", () => this.add(kind));
      add.append(icon(KIND_ICONS[kind]), element("span", "", label));
      add.dataset.kind = kind;
      this.palette.append(add);
    }
  }

  add(kind) {
    const at = this.canvas.middle();
    const { x, y } = freeSpot(this.blueprint.nodes, { x: at.x - NODE_WIDTH / 2, y: at.y - NODE_HEIGHT / 2 });
    const node = newNode(this.blueprint, kind, x, y);
    this.blueprint.nodes.push(node);
    this.selected = { node: node.id };
    this.drawPalette();
    this.changed({ panel: true });
  }

  select(selection) {
    if (JSON.stringify(selection) === JSON.stringify(this.selected)) return;
    this.selected = selection;
    this.drawCanvas();
    this.drawPanel();
  }

  connect(from, to) {
    const made = connect(this.blueprint, from, to);
    if (made.refused) {
      this.page.say(made.refused);
      return;
    }
    this.page.say("");
    this.blueprint.edges = [...(this.blueprint.edges ?? []), made.edge];
    this.selected = { edge: made.edge };
    this.changed({ panel: true });
  }

  // The « yes » and « no » of a condition swapped.
  flip(edge) {
    for (const one of this.blueprint.edges) {
      if (one.from === edge.from && one.branch) one.branch = one.branch === "yes" ? "no" : "yes";
    }
    this.selected = null;
    this.changed({ panel: true });
  }

  removeSelected() {
    if (this.locked) return;
    if (this.selected?.edge) {
      this.blueprint.edges = this.blueprint.edges.filter((edge) => !sameEdge(edge, this.selected.edge));
    } else if (this.selected?.node) {
      const node = this.chosenNode();
      if (!node || (node.kind === "start" && this.blueprint.nodes.filter((one) => one.kind === "start").length === 1)) return;
      Object.assign(this.blueprint, withoutNode(this.blueprint, node.id));
      this.drawPalette();
    } else return;
    this.selected = null;
    this.changed({ panel: true });
  }

  chosenNode() {
    return this.blueprint.nodes.find((node) => node.id === this.selected?.node) ?? null;
  }

  // The problems block of the panel, drawn again after each save without touching the fields.
  drawProblems() {
    const box = this.panel.querySelector(".wf-panel-problems");
    if (!box) return;
    const node = this.chosenNode();
    const shown = node ? this.problems.filter((problem) => problem.node === node.id) : this.problems;
    box.replaceChildren(
      ...shown.map((problem) => {
        const other = !node && this.blueprint.nodes.find((one) => one.id === problem.node);
        const line = element(other ? "button" : "div", "wf-problem", other ? `${other.title}: ${problem.message}` : problem.message);
        if (other) {
          line.type = "button";
          line.addEventListener("click", () => this.select({ node: other.id }));
        }
        return line;
      }),
    );
    box.hidden = shown.length === 0;
    if (!this.panel.contains(document.activeElement)) this.drawNeedMarks();
  }

  drawNeedMarks() {
    const node = this.chosenNode();
    if (!node) return;
    const sources = sourcesOf(this.blueprint, node.id);
    for (const row of this.panel.querySelectorAll(".wf-need[data-name]")) {
      const from = sources[row.dataset.name] ?? [];
      row.classList.toggle("missing", from.length === 0);
      row.querySelector(".wf-need-mark").textContent = from.length ? "✓" : "▲";
      row.querySelector(".wf-need-from").textContent = from.length ? `from ${from.join(", ")}` : "no node before gives it";
    }
  }

  drawPanel() {
    const node = this.chosenNode();
    const parts = node ? this.nodePanel(node) : this.selected?.edge ? this.edgePanel(this.selected.edge) : this.blueprintPanel();
    const problems = element("div", "wf-panel-problems");
    this.panel.replaceChildren(...parts, problems);
    this.drawProblems();
  }

  blueprintPanel() {
    const help = element("ul", "wf-help muted");
    for (const line of ["Add a node from the list on the left.", "Drag from the dot under a node to another node to draw an edge.", "Click a node or an edge to choose it; Delete removes it.", "A condition's « yes » and « no »: click the label of its edge to swap them."]) help.append(element("li", "", line));
    return [
      element("div", "wf-panel-head", "blueprint"),
      field(
        "description",
        input(this.blueprint.description, (value) => {
          this.blueprint.description = value;
          this.changed();
        }, { area: true, placeholder: "what it does, for the list of blueprints" }),
      ),
      help,
    ];
  }

  edgePanel(edge) {
    const from = this.blueprint.nodes.find((node) => node.id === edge.from);
    const to = this.blueprint.nodes.find((node) => node.id === edge.to);
    const remove = button("remove this edge", "wf-remove", () => this.removeSelected());
    return [element("div", "wf-panel-head", "edge"), element("p", "", `${from?.title ?? edge.from} → ${to?.title ?? edge.to}${edge.branch ? ` · ${edge.branch}` : ""}`), remove];
  }

  nodePanel(node) {
    const head = element("div", "wf-panel-head");
    const title = input(node.title, (value) => {
      node.title = value;
      this.changed();
    });
    title.className = "wf-panel-title";
    title.setAttribute("aria-label", "title");
    head.append(title, element("span", "wf-small", `${KIND_NAMES[node.kind] ?? node.kind} · ${node.id}`));
    const parts = [head, ...this.settings(node)];
    if (node.kind !== "start") parts.push(this.needsPart(node));
    parts.push(this.givesPart(node));
    const alone = node.kind === "start" && this.blueprint.nodes.filter((one) => one.kind === "start").length === 1;
    if (!alone) parts.push(button("remove this node", "wf-remove", () => this.removeSelected()));
    return parts;
  }

  accountOptions(none) {
    const accounts = this.page.context().accounts ?? [];
    return [["", none], ...accounts.map((name) => [name, name])];
  }

  settings(node) {
    const set = (key, panel = false) => (value) => {
      node[key] = value;
      this.changed({ panel });
    };
    switch (node.kind) {
      case "start":
        return [this.schedulesPart(node), this.eventsPart(node)];
      case "agent":
        return [this.agentRow(node), field("prompt", input(node.prompt, set("prompt"), { area: true, placeholder: "what the agent does; {field} for a field it needs" })), this.usesPart(node)];
      case "api":
        return [
          (() => {
            const row = element("div", "wf-two wf-url");
            row.append(field("method", choice(METHODS.map((method) => [method, method]), node.method, set("method"))), field("URL", input(node.url, set("url"), { code: true, placeholder: "https://…/{field}" })));
            return row;
          })(),
          this.headersPart(node),
          field("body", input(node.body, set("body"), { area: true, code: true, placeholder: "JSON; {field} is encoded for it" })),
          this.usesPart(node),
        ];
      case "command":
        return [field("command", input(node.command, set("command"), { area: true, code: true, placeholder: "runs in the run's worktree; a field is $FIELD, never pasted in" })), this.usesPart(node)];
      case "condition":
        return [this.testPart(node)];
      case "notify":
        return [field("heading", input(node.heading, set("heading"))), field("body", input(node.body, set("body"), { area: true })), this.usesPart(node)];
      case "git":
        return [this.gitPart(node), this.usesPart(node)];
      default:
        return [];
    }
  }

  agentRow(node) {
    const row = element("div", "wf-two");
    row.append(
      field("agent", choice(AGENTS, node.agent, (value) => {
        node.agent = value;
        this.changed();
      })),
      field("account", choice(this.accountOptions("same as launch"), node.account ?? "", (value) => {
        node.account = value || null;
        this.changed();
      })),
    );
    return row;
  }

  // The fields its texts use that it does not need: one click adds each.
  usesPart(node) {
    const box = element("div", "wf-uses");
    const missing = usedNotNeeded(node);
    for (const name of missing) {
      box.append(button(`it uses {${name}}: need it`, "wf-use", () => {
        node.needs = [...(node.needs ?? []), { name, optional: false }];
        this.changed({ panel: true });
      }));
    }
    return box;
  }

  headersPart(node) {
    const rows = (node.headers ?? []).map((header, index) => {
      const row = element("div", "wf-pair");
      row.append(
        input(header.name, (value) => {
          header.name = value;
          this.changed();
        }, { code: true, placeholder: "name" }),
        input(header.value, (value) => {
          header.value = value;
          this.changed();
        }, { code: true, placeholder: "value; {secret.name} for a secret" }),
        button("×", "wf-x", () => {
          node.headers.splice(index, 1);
          this.changed({ panel: true });
        }),
      );
      return row;
    });
    return section("headers", ...rows, button("+ add a header", "wf-more", () => {
      node.headers = [...(node.headers ?? []), { name: "", value: "" }];
      this.changed({ panel: true });
    }));
  }

  testPart(node) {
    const test = node.test;
    const earlier = before(this.blueprint, node.id).map((id) => this.blueprint.nodes.find((one) => one.id === id)).filter(Boolean);
    const fields = [...new Set([...(node.needs ?? []).map((need) => need.name), ...earlier.flatMap(givesOf)])].sort();
    if (test.field && !fields.includes(test.field)) fields.unshift(test.field);
    const value = input(test.value, (text) => {
      test.value = text;
      this.changed();
    });
    value.hidden = !opTakesValue(test.op);
    const row = element("div", "wf-test");
    row.append(
      choice([["", "field…"], ...fields.map((name) => [name, name])], test.field, (name) => {
        test.field = name;
        if (name && !(node.needs ?? []).some((need) => need.name === name)) node.needs = [...(node.needs ?? []), { name, optional: false }];
        this.changed({ panel: true });
      }),
      choice(OPS, test.op, (op) => {
        test.op = op;
        value.hidden = !opTakesValue(op);
        this.changed();
      }),
      value,
    );
    return section("test · the « yes » edge when it holds", row);
  }

  gitPart(node) {
    const box = element("div", "wf-git");
    const commit = check("Commit what the run changed", Boolean(node.commit), (on) => {
      node.commit = on ? { message: "" } : undefined;
      if (!on) delete node.commit;
      this.changed({ panel: true });
    });
    box.append(commit);
    if (node.commit) {
      box.append(field("commit message", input(node.commit.message, (value) => {
        node.commit.message = value;
        this.changed();
      }, { placeholder: "{summary}" })));
    }
    box.append(check("Push the run's branch", Boolean(node.push), (on) => {
      node.push = on;
      this.changed();
    }));
    box.append(check("Open a pull request", Boolean(node.pull_request), (on) => {
      if (on) node.pull_request = { title: "", body: "" };
      else delete node.pull_request;
      this.changed({ panel: true });
    }));
    if (node.pull_request) {
      box.append(
        field("title", input(node.pull_request.title, (value) => {
          node.pull_request.title = value;
          this.changed();
        })),
        field("body", input(node.pull_request.body, (value) => {
          node.pull_request.body = value;
          this.changed();
        }, { area: true })),
      );
    }
    return box;
  }

  needsPart(node) {
    const sources = sourcesOf(this.blueprint, node.id);
    const rows = (node.needs ?? []).map((need, index) => {
      const from = sources[need.name] ?? [];
      const row = element("div", `wf-need${from.length ? "" : " missing"}`);
      row.dataset.name = need.name;
      row.append(element("span", "wf-need-mark", from.length ? "✓" : "▲"), element("code", "", need.name), element("span", "wf-need-from muted", from.length ? `from ${from.join(", ")}` : "no node before gives it"));
      row.append(check("optional", Boolean(need.optional), (on) => {
        need.optional = on;
        this.changed();
      }));
      row.append(button("×", "wf-x", () => {
        node.needs.splice(index, 1);
        this.changed({ panel: true });
      }));
      return row;
    });
    const adding = input("", () => {}, { code: true, placeholder: "+ need a field: its name, then Enter" });
    adding.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      const name = adding.value.trim();
      if (!name || (node.needs ?? []).some((need) => need.name === name)) return;
      node.needs = [...(node.needs ?? []), { name, optional: false }];
      this.changed({ panel: true });
      this.panel.querySelector(".wf-needs input.wf-code")?.focus();
    });
    const box = section("needs", ...rows, adding);
    box.classList.add("wf-needs");
    return box;
  }

  givesPart(node) {
    if (!writesItsGives(node)) {
      const names = givesOf(node);
      return section("gives", element("div", "wf-fixed", names.length ? names.join(", ") : "nothing: it only says where the run goes"));
    }
    const list = node.kind === "start" ? "inputs" : "gives";
    const rows = (node[list] ?? []).map((one, index) => {
      const row = element("div", "wf-pair");
      row.append(
        input(one.name, (value) => {
          one.name = value;
          this.changed();
        }, { code: true, placeholder: "name" }),
        input(one.description, (value) => {
          one.description = value;
          this.changed();
        }, { placeholder: node.kind === "start" ? "what to fill at launch" : "what the agent writes in it" }),
        button("×", "wf-x", () => {
          node[list].splice(index, 1);
          this.changed({ panel: true });
        }),
      );
      return row;
    });
    const more = button("+ add a field", "wf-more", () => {
      node[list] = [...(node[list] ?? []), { name: "", description: "" }];
      this.changed({ panel: true });
      const names = this.panel.querySelectorAll(".wf-gives .wf-pair input.wf-code");
      names[names.length - 1]?.focus();
    });
    const box = section(node.kind === "start" ? "inputs · filled at launch" : "gives · written in its last reply", ...rows, more);
    box.classList.add("wf-gives");
    return box;
  }

  // The values a schedule or an event gives the inputs of Start.
  valuesPart(node, start) {
    const inputs = node.inputs ?? [];
    if (!inputs.length) return element("span");
    start.values ??= {};
    const box = element("div", "wf-values");
    for (const one of inputs) {
      if (!one.name) continue;
      box.append(field(one.name, input(start.values[one.name], (value) => {
        start.values[one.name] = value;
        this.changed();
      })));
    }
    return box;
  }

  whereRow(start) {
    const row = element("div", "wf-two");
    const project = input(start.project, (value) => {
      start.project = value;
      this.changed();
    }, { code: true, placeholder: "the project's folder" });
    const listId = "wf-projects";
    let list = document.getElementById(listId);
    if (!list) {
      list = element("datalist");
      list.id = listId;
      document.body.append(list);
    }
    list.replaceChildren(...this.projects.map((folder) => new Option(folder, folder)));
    project.setAttribute("list", listId);
    row.append(
      field("project", project),
      field("account", choice(this.accountOptions("The project's"), start.account ?? "", (value) => {
        start.account = value || null;
        this.changed();
      })),
    );
    return row;
  }

  schedulesPart(node) {
    const cards = (node.schedules ?? []).map((schedule, index) => {
      const card = element("div", "wf-card");
      const head = element("div", "wf-card-head");
      head.append(
        choice([["week", "on days, at hours"], ["minutes", "every N minutes"]], schedule.when.every, (every) => {
          schedule.when = every === "minutes" ? { every, minutes: 30 } : { every, days: ["mon", "tue", "wed", "thu", "fri"], times: ["08:00"] };
          this.changed({ panel: true });
        }),
        choice([["once", "missed: once"], ["skip", "missed: skip"]], schedule.missed ?? "once", (missed) => {
          schedule.missed = missed;
          this.changed();
        }),
        button("×", "wf-x", () => {
          node.schedules.splice(index, 1);
          this.changed({ panel: true });
        }),
      );
      card.append(head);
      if (schedule.when.every === "minutes") {
        const minutes = input(String(schedule.when.minutes), (value) => {
          schedule.when.minutes = Number.parseInt(value, 10) || 0;
          this.changed();
        });
        minutes.inputMode = "numeric";
        card.append(field("every … minutes", minutes));
      } else {
        const days = element("div", "wf-days");
        for (const [day, letter] of DAYS) {
          const on = schedule.when.days.includes(day);
          const toggle = button(letter, on ? "wf-day on" : "wf-day", () => {
            schedule.when.days = on ? schedule.when.days.filter((one) => one !== day) : DAYS.map(([one]) => one).filter((one) => one === day || schedule.when.days.includes(one));
            this.changed({ panel: true });
          });
          toggle.title = day;
          toggle.setAttribute("aria-pressed", String(on));
          days.append(toggle);
        }
        const times = input(schedule.when.times.join(", "), (value) => {
          schedule.when.times = value.split(/[\s,]+/).filter(Boolean);
          this.changed();
        }, { code: true, placeholder: "08:00, 14:30" });
        card.append(field("days", days), field("hours", times));
      }
      card.append(this.whereRow(schedule), this.valuesPart(node, schedule));
      return card;
    });
    return section("schedules · run even with the window closed", ...cards, button("+ add a schedule", "wf-more", () => {
      node.schedules = [...(node.schedules ?? []), { when: { every: "week", days: ["mon", "tue", "wed", "thu", "fri"], times: ["08:00"] }, missed: "once", project: this.projects[0] ?? "", account: null, values: {} }];
      this.changed({ panel: true });
    }));
  }

  eventsPart(node) {
    const cards = (node.events ?? []).map((listen, index) => {
      const card = element("div", "wf-card");
      const head = element("div", "wf-card-head");
      head.append(
        choice(EVENTS, listen.on, (on) => {
          listen.on = on;
          this.changed();
        }),
        button("×", "wf-x", () => {
          node.events.splice(index, 1);
          this.changed({ panel: true });
        }),
      );
      card.append(head, this.whereRow(listen), this.valuesPart(node, listen));
      return card;
    });
    return section("events · start a run when", ...cards, button("+ add an event", "wf-more", () => {
      node.events = [...(node.events ?? []), { on: "pr_opened", project: this.projects[0] ?? "", account: null, values: {} }];
      this.changed({ panel: true });
    }));
  }
}
