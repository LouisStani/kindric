// The workflows page (F7; decisions 751, 752; mockup A): the list of workflows, then one of them on
// a free canvas. Agents and tools come from the palette on the left by drag or click; a block moves
// by drag; a link is pulled from a block's right edge onto another block; the block or link chosen
// is changed on the right. Every change is kept at once, even while the workflow cannot run, with
// its problems shown. « run » starts a pass, which the same canvas then shows.

import { EVENTS, scheduleChoice, scheduleFrom } from "./workflows-board.js";
import { runningPasses } from "./flows.js";
import { durationText } from "./stats-board.js";
import { GLYPHS, INPUT, NODE, addBlock, conditionText, connect, contentBox, fieldsOf, frame, inputPlace, linkPath, loopLinks, passLook, placeAll, problemsOf, readable, removeBlock, removeLink, renameBlock, startBlocks } from "./workflows-board.js";

const { invoke } = window.__TAURI__.core;

const SAVE_AFTER = 400;
const WATCH_EVERY = 1000;
const FOLLOW_EVERY = 2000;
const SVG = "http://www.w3.org/2000/svg";
// The schedules offered: every so many minutes.
const EVERY = [["every 15 min", 15], ["every hour", 60], ["every 6 hours", 360], ["every day", 1440]];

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

function svgElement(tag, attributes) {
  const node = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  return node;
}

function place(node, x, y) {
  node.style.left = `${Math.round(x)}px`;
  node.style.top = `${Math.round(y)}px`;
}

// A labelled field of the panel.
function row(label, control) {
  const line = element("label", "wf-row");
  line.append(element("span", "wf-row-name", label), control);
  return line;
}

function input(value, onChange, placeholder) {
  const node = element("input", "wf-input");
  node.value = value ?? "";
  node.spellcheck = false;
  if (placeholder) node.placeholder = placeholder;
  node.addEventListener("input", () => onChange(node.value));
  return node;
}

function area(value, onChange, placeholder) {
  const node = element("textarea", "wf-area");
  node.value = value ?? "";
  node.spellcheck = false;
  node.rows = 4;
  if (placeholder) node.placeholder = placeholder;
  node.addEventListener("input", () => onChange(node.value));
  return node;
}

function select(choices, value, onChange) {
  const node = element("select", "wf-select");
  for (const [shown, given] of choices) {
    const option = element("option", "", shown);
    option.value = given;
    node.append(option);
  }
  node.value = value;
  node.addEventListener("change", () => onChange(node.value));
  return node;
}

export class WorkflowsPage {
  // `hooks.openSession(key)` opens a session of a pass by `account/short id`; why it cannot, or null.
  // `hooks.asking()`, the keys `account/short id` of the sessions that wait for the user (askingKeys).
  // `hooks.place()`, where the page opens: `tab`, the visible tab's id, null in the overview, where
  // alone a pass run from here shows (decision 764); `folder`, its project's, null in « other » and
  // the overview, where a new workflow's blocks work (decision 763).
  constructor(dialog, hooks = {}) {
    this.dialog = dialog;
    this.hooks = hooks;
    this.crumb = dialog.querySelector(".wf-crumb");
    this.nameBox = dialog.querySelector(".wf-name");
    this.status = dialog.querySelector(".wf-status");
    this.runBox = dialog.querySelector(".wf-run");
    this.inputField = dialog.querySelector(".wf-input-text");
    this.runButton = dialog.querySelector(".wf-run-button");
    this.listBox = dialog.querySelector(".wf-list");
    this.body = dialog.querySelector(".wf-body");
    this.palette = dialog.querySelector(".wf-palette");
    this.canvas = dialog.querySelector(".wf-canvas");
    this.panel = dialog.querySelector(".wf-panel");
    this.hint = dialog.querySelector(".wf-hint");
    this.parts = { accounts: [], agents: [] };
    this.workflow = null;
    this.problems = [];
    this.triggerProblem = null;
    this.selected = null;
    this.mode = "list";
    this.pass = null;
    this.saving = null;
    this.savedName = null;
    this.crumb.addEventListener("click", () => this.showList());
    this.runButton.addEventListener("click", () => this.run());
    document.addEventListener("keydown", (event) => this.key(event));
    document.addEventListener("pointermove", (event) => this.drag?.move(event));
    document.addEventListener("pointerup", (event) => this.drag?.end(event));
    // A canvas of another size centres the drawing again.
    new ResizeObserver(() => {
      if (!this.workflow || this.body.hidden || this.drag) return;
      this.shift = undefined;
      this.drawCanvas();
    }).observe(this.canvas);
    dialog.addEventListener("close", () => {
      clearTimeout(this.watching);
      clearTimeout(this.following);
      this.mode = "list";
    });
  }

  async open() {
    this.place = this.hooks.place?.() ?? { tab: null, folder: null };
    this.dialog.showModal();
    this.dialog.focus();
    try {
      this.parts = await invoke("workflow_parts");
    } catch (error) {
      this.parts = { accounts: [], agents: [], error: String(error) };
    }
    await this.showList();
  }

  // The pass `id` of the workflow `name`, from the bar.
  async openPass(name, id) {
    if (!this.dialog.open) {
      this.place = this.hooks.place?.() ?? { tab: null, folder: null };
      this.dialog.showModal();
      this.dialog.focus();
      try {
        this.parts = await invoke("workflow_parts");
      } catch (error) {
        this.parts = { accounts: [], agents: [], error: String(error) };
      }
    }
    clearTimeout(this.watching);
    await this.flush();
    this.mode = "list";
    await this.openWorkflow(name, id);
  }

  // ---- the list

  async showList() {
    clearTimeout(this.watching);
    clearTimeout(this.following);
    await this.flush();
    this.mode = "list";
    this.workflow = null;
    this.listBox.hidden = false;
    this.body.hidden = true;
    this.runBox.hidden = true;
    this.nameBox.textContent = "";
    this.status.textContent = "";
    this.hint.textContent = "⏎ open · esc close · a session can build one too: it knows the kindric-workflows skill";
    let list = [];
    try {
      list = await invoke("workflows_list");
    } catch (error) {
      this.listBox.replaceChildren(element("p", "wf-problem", String(error)));
      return;
    }
    const lines = list.map((summary) => {
      const line = button("", () => this.openWorkflow(summary.name), "wf-list-row");
      const problems = summary.problems.length ? `${summary.problems.length} problem${summary.problems.length > 1 ? "s" : ""}` : "can run";
      line.append(element("b", "", summary.name), element("span", "muted", `${summary.agents} agent · ${summary.tools} tool`), element("span", summary.problems.length ? "wf-warn" : "muted", problems));
      return line;
    });
    const fresh = button("+ new workflow", () => this.create(list), "wf-new");
    this.runningBox = element("div", "wf-running");
    this.listBox.replaceChildren(this.runningBox, ...lines, fresh);
    (lines[0] ?? fresh).focus();
    await this.showRunning();
  }

  // « running » above the workflows (decision 787): every pass that runs, those that wait for the
  // user first; a click opens it. Looked at again every 2 s while the list shows.
  async showRunning() {
    clearTimeout(this.watching);
    if (this.mode !== "list" || !this.dialog.open) return;
    let passes = [];
    try {
      passes = (await invoke("workflow_passes")).passes ?? [];
    } catch {
      passes = [];
    }
    if (this.mode !== "list") return;
    const rows = runningPasses(passes, [], this.hooks.asking?.() ?? new Set()).map((look) => {
      const line = button("", () => this.openPass(look.workflow, look.id), `wf-list-row wf-running-row wf-running-${look.state}`);
      const since = look.started === null ? "" : ` · ${durationText(Math.max(0, Date.now() - look.started))}`;
      line.append(element("b", "", look.name), element("span", "muted", `${look.done}/${look.total} blocks${since}`), element("span", "wf-running-words", look.words));
      return line;
    });
    const titles = rows.length ? [element("h3", "wf-section", "running"), ...rows, element("h3", "wf-section", "workflows")] : [];
    this.runningBox.replaceChildren(...titles);
    this.watching = setTimeout(() => this.showRunning(), 2000);
  }

  async create(list) {
    const taken = new Set(list.map((summary) => summary.name.toLowerCase()));
    let name = "new workflow";
    for (let n = 2; taken.has(name); n += 1) name = `new workflow ${n}`;
    this.workflow = { name, blocks: [], links: [], max_parallel: 3 };
    this.triggerProblem = null;
    if (this.place?.folder) this.workflow.folder = this.place.folder;
    this.savedName = null;
    await this.saveNow();
    this.showEditor();
  }

  // Opens the workflow `name` to edit it, or on its pass `passId`.
  async openWorkflow(name, passId) {
    try {
      const read = await invoke("workflow_read", { name });
      this.workflow = read.workflow;
      this.problems = read.problems;
      this.triggerProblem = read.trigger_problem ?? null;
      this.savedName = read.workflow.name;
    } catch (error) {
      this.status.textContent = String(error);
      return;
    }
    this.selected = null;
    this.showEditor();
    if (passId) return this.watch(passId, true);
    const last = await invoke("workflow_last", { name }).catch(() => null);
    if (last) this.watch(last, false);
  }

  // ---- the editor

  showEditor() {
    this.mode = "edit";
    this.shift = undefined;
    this.body.classList.remove("wf-passing");
    this.listBox.hidden = true;
    this.body.hidden = false;
    this.runBox.hidden = false;
    this.nameBox.textContent = this.workflow.name;
    this.hint.textContent = "drag a block from the left · pull a link from a block's right edge · del removes what is chosen · esc back";
    this.drawPalette();
    this.draw();
    this.follow();
  }

  drawPalette() {
    const items = [element("h6", "", "agents")];
    const agentItem = (label, agent) => {
      const item = element("div", "wf-item", `◆ ${label}`);
      item.addEventListener("pointerdown", (event) => this.dragNew(event, "agent", agent, item.textContent));
      return item;
    };
    for (const agent of this.parts.agents ?? []) items.push(agentItem(agent.name, agent.name));
    items.push(agentItem("any session", null));
    items.push(element("h6", "", "tools"));
    for (const [type, label] of [["script", "script"], ["http", "HTTP call"], ["page", "read a page"]]) {
      const item = element("div", "wf-item", `${GLYPHS[type]} ${label}`);
      item.addEventListener("pointerdown", (event) => this.dragNew(event, type, null, item.textContent));
      items.push(item);
    }
    if (this.parts.error) items.push(element("p", "wf-problem", this.parts.error));
    this.palette.replaceChildren(...items);
  }

  // The canvas: the input pill, the links, the blocks; in a pass, how each block is doing. The
  // drawing sits in the middle of the canvas (`frame`); `this.places` are canvas coordinates,
  // `this.shift` away from the workflow's own.
  drawCanvas() {
    const workflow = this.workflow;
    const own = placeAll(workflow);
    const ownInput = inputPlace(own, workflow);
    const view = { width: this.canvas.clientWidth, height: this.canvas.clientHeight };
    const size = frame(contentBox(own, ownInput), view, this.shift);
    this.shift = { dx: size.dx, dy: size.dy, scale: size.scale };
    this.places = new Map([...own].map(([id, [x, y]]) => [id, [x + size.dx, y + size.dy]]));
    // The scrolled box takes the scaled size; the drawing in it is scaled from its corner.
    const scroll = element("div", "wf-scroll");
    scroll.style.width = `${Math.floor(size.width * size.scale)}px`;
    scroll.style.height = `${Math.floor(size.height * size.scale)}px`;
    const inner = element("div", "wf-inner");
    inner.style.width = `${size.width}px`;
    inner.style.height = `${size.height}px`;
    if (size.scale !== 1) inner.style.transform = `scale(${size.scale})`;
    scroll.append(inner);
    const look = this.mode === "pass" ? passLook(this.pass) : null;
    const loops = this.mode === "pass" && Array.isArray(this.pass?.loops) ? this.pass.loops : loopLinks(workflow);
    const svg = svgElement("svg", { class: "wf-links", width: size.width, height: size.height });
    const defs = svgElement("defs", {});
    const marker = svgElement("marker", { id: "wf-arrow", viewBox: "0 0 8 8", refX: "7", refY: "4", markerWidth: "7", markerHeight: "7", orient: "auto-start-reverse" });
    marker.append(svgElement("path", { d: "M0,0 L8,4 L0,8 z", class: "wf-arrow" }));
    defs.append(marker);
    svg.append(defs);
    const box = (id) => {
      const [x, y] = this.places.get(id) ?? [0, 0];
      return { x, y, width: NODE.width, height: NODE.height };
    };
    const [inputX, inputY] = [ownInput[0] + size.dx, ownInput[1] + size.dy];
    const inputBox = { x: inputX, y: inputY, width: INPUT.width, height: INPUT.height };
    for (const id of startBlocks(workflow)) {
      svg.append(svgElement("path", { d: linkPath(inputBox, box(id), false).d, class: "wf-link wf-start" }));
    }
    const labels = [];
    workflow.links.forEach((link, at) => {
      if (!this.places.has(link.from) || !this.places.has(link.to)) return;
      const loop = loops[at] === true;
      const path = linkPath(box(link.from), box(link.to), loop);
      const chosen = this.selected?.link === at;
      svg.append(svgElement("path", { d: path.d, class: `wf-link${loop ? " wf-loop" : ""}${chosen ? " wf-chosen" : ""}`, "marker-end": "url(#wf-arrow)" }));
      const hit = svgElement("path", { d: path.d, class: "wf-hit" });
      hit.addEventListener("click", () => this.choose({ link: at }));
      svg.append(hit);
      const fromBlock = workflow.blocks.find((block) => block.id === link.from);
      const text = [loop ? "loop back" : "", conditionText(link, fromBlock)].filter(Boolean).join(" · ");
      if (text) {
        const label = element("span", `wf-label wf-label-${path.side}${loop ? " wf-loop" : ""}${chosen ? " wf-chosen" : ""}`, text);
        place(label, path.label[0], path.label[1]);
        label.addEventListener("click", () => this.choose({ link: at }));
        labels.push(label);
      }
    });
    const pill = element("div", "wf-node wf-input-pill");
    place(pill, inputX, inputY);
    pill.append(element("span", "wf-glyph", "▸"), this.nodeText("input", "{{input}}"));
    const nodes = workflow.blocks.map((block) => this.node(block, box(block.id), look));
    inner.append(svg, ...labels, pill, ...nodes);
    this.canvas.replaceChildren(scroll);
    this.inner = inner;
    this.svg = svg;
    return look;
  }

  // The canvas, the panel and the status.
  draw() {
    if (!this.workflow) return;
    const look = this.drawCanvas();
    this.drawPanel(look);
    this.drawStatus();
  }

  nodeText(name, sub) {
    const text = element("div", "wf-node-text");
    text.append(element("b", "", name), element("span", "wf-sub", sub));
    return text;
  }

  node(block, box, look) {
    const kind = block.kind;
    const sub =
      kind.type === "agent"
        ? [kind.agent ?? "session", kind.account ?? "project's account"].join(" · ")
        : kind.type === "script"
          ? kind.command || "no command"
          : kind.type === "http"
            ? `${kind.method} ${kind.url}`
            : kind.url || "no URL";
    const state = look?.blocks.get(block.id);
    const classes = ["wf-node", `wf-${kind.type}`];
    if (this.selected?.block === block.id) classes.push("wf-chosen");
    if (state) classes.push(`wf-look-${state.look}`);
    if (!state && problemsOf(this.problems, block.id).length) classes.push("wf-has-problem");
    const node = element("div", classes.join(" "));
    node.dataset.block = block.id;
    place(node, box.x, box.y);
    node.append(element("span", "wf-glyph", GLYPHS[kind.type] ?? "?"), this.nodeText(block.title || block.id, sub));
    if (state && state.runs > 1) node.append(element("span", "wf-runs", `${state.runs}×`));
    if (this.mode === "edit") {
      const port = element("span", "wf-port");
      port.title = "pull a link to another block";
      port.addEventListener("pointerdown", (event) => this.dragLink(event, block.id));
      node.append(port);
      node.addEventListener("pointerdown", (event) => this.dragBlock(event, block.id));
    } else {
      node.addEventListener("click", () => this.choose({ block: block.id }));
    }
    return node;
  }

  // The workflow's coordinates of a canvas point, as a block keeps its place.
  own([x, y]) {
    return [Math.round(x - (this.shift?.dx ?? 0)), Math.round(y - (this.shift?.dy ?? 0))];
  }

  // Canvas coordinates of a pointer event.
  at(event) {
    const rect = this.inner.getBoundingClientRect();
    const scale = this.shift?.scale ?? 1;
    return [(event.clientX - rect.left) / scale, (event.clientY - rect.top) / scale];
  }

  dragBlock(event, id) {
    if (event.button !== 0 || event.target.classList.contains("wf-port")) return;
    event.preventDefault();
    const [x0, y0] = this.places.get(id);
    const [px, py] = this.at(event);
    const node = event.currentTarget;
    let moved = false;
    this.drag = {
      move: (move) => {
        const [x, y] = this.at(move);
        if (Math.abs(x - px) + Math.abs(y - py) > 3) moved = true;
        if (moved) place(node, Math.max(0, x0 + x - px), Math.max(0, y0 + y - py));
      },
      end: (end) => {
        this.drag = null;
        if (!moved) return this.choose({ block: id });
        const [x, y] = this.at(end);
        this.change((workflow) => {
          const block = workflow.blocks.find((known) => known.id === id);
          block.position = this.own([Math.max(0, x0 + x - px), Math.max(0, y0 + y - py)]);
        });
      },
    };
  }

  dragLink(event, from) {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const [x0, y0] = this.places.get(from);
    const start = [x0 + NODE.width, y0 + NODE.height / 2];
    const line = svgElement("path", { class: "wf-link wf-pulling", d: "" });
    this.svg.append(line);
    this.drag = {
      move: (move) => {
        const [x, y] = this.at(move);
        line.setAttribute("d", `M${start[0]},${start[1]} L${x},${y}`);
      },
      end: (end) => {
        this.drag = null;
        line.remove();
        const target = document.elementFromPoint(end.clientX, end.clientY)?.closest(".wf-node[data-block]");
        if (!target) return;
        const linked = connect(this.workflow, from, target.dataset.block);
        if (!linked) return;
        this.selected = { link: linked.links.length - 1 };
        this.change(() => linked, true);
      },
    };
  }

  // A block from the palette: dropped on the canvas where the pointer is, or a click puts it on
  // the right of the others.
  dragNew(event, type, agent, label) {
    if (event.button !== 0 || this.mode !== "edit") return;
    event.preventDefault();
    const ghost = element("div", "wf-node wf-ghost");
    ghost.append(this.nodeText(label, "drop to add"));
    document.body.append(ghost);
    const follow = (move) => place(ghost, move.clientX - 20, move.clientY - 20);
    follow(event);
    let moved = false;
    const [sx, sy] = [event.clientX, event.clientY];
    this.drag = {
      move: (move) => {
        if (Math.abs(move.clientX - sx) + Math.abs(move.clientY - sy) > 3) moved = true;
        follow(move);
      },
      end: (end) => {
        this.drag = null;
        ghost.remove();
        let at;
        if (moved) {
          const rect = this.canvas.getBoundingClientRect();
          const inside = end.clientX >= rect.left && end.clientX <= rect.right && end.clientY >= rect.top && end.clientY <= rect.bottom;
          if (!inside) return;
          const [x, y] = this.at(end);
          at = this.own([Math.max(0, x - 20), Math.max(0, y - 20)]);
        } else {
          const placed = [...(this.places?.values() ?? [])];
          const right = Math.max(INPUT.width + 70, ...placed.map(([x]) => x + NODE.width + 70));
          at = this.own([right, placed.length ? Math.min(...placed.map(([, y]) => y)) : 24]);
        }
        const added = addBlock(this.workflow, type, at, agent);
        this.selected = { block: added.id };
        this.change(() => added.workflow, true);
      },
    };
  }

  choose(selected) {
    this.selected = selected;
    this.draw();
  }

  // ---- the panel on the right

  drawPanel(look) {
    if (this.mode === "pass") return this.panel.replaceChildren(...this.passPanel(look));
    const block = this.workflow.blocks.find((known) => known.id === this.selected?.block);
    if (block) return this.panel.replaceChildren(...this.blockPanel(block));
    if (Number.isInteger(this.selected?.link) && this.workflow.links[this.selected.link]) return this.panel.replaceChildren(...this.linkPanel(this.selected.link));
    this.panel.replaceChildren(...this.workflowPanel());
  }

  problemLines(problems) {
    return problems.map((problem) => element("p", "wf-problem", problem));
  }

  workflowPanel() {
    const head = element("div", "wf-panel-head");
    head.append(element("b", "", "workflow"));
    const name = input(this.workflow.name, (value) => {
      if (!value.trim()) return;
      this.change((workflow) => {
        workflow.name = value;
      });
      this.nameBox.textContent = value;
    });
    const parallel = select([1, 2, 3, 4, 5, 6].map((n) => [`${n}`, `${n}`]), `${this.workflow.max_parallel ?? 3}`, (value) =>
      this.change((workflow) => {
        workflow.max_parallel = Number(value);
      }),
    );
    const lines = [head, row("name", name), row("sessions at once", parallel), ...this.scheduleRows()];
    if (!this.workflow.blocks.length) lines.push(element("p", "muted", "Drag an agent or a tool from the left to start."));
    if (this.problems.length) lines.push(element("h6", "", "why it cannot run yet"), ...this.problemLines(this.problems));
    lines.push(...this.askLines());
    return lines;
  }

  // When kindric starts the workflow on its own (decisions 754, 766): never (« run » only), every
  // so many minutes from the input given here, or on an event, from what the event says.
  scheduleRows() {
    const schedule = this.workflow.schedule ?? null;
    const choices = [["only by run", ""], ...EVERY.map(([label, minutes]) => [label, `${minutes}`]), ...EVENTS.map(([label, event]) => [label, `on:${event}`])];
    const known = !schedule || schedule.on || EVERY.some(([, minutes]) => minutes === schedule.every_minutes);
    if (!known) choices.push([`every ${schedule.every_minutes} min`, `${schedule.every_minutes}`]);
    const when = select(choices, scheduleChoice(schedule), (value) =>
      this.change((workflow) => {
        workflow.schedule = scheduleFrom(value, workflow.schedule);
      }, true),
    );
    const lines = [row("starts on its own", when)];
    if (schedule?.on === "session_done") {
      lines.push(element("p", "muted", "{{input}}: the session's name, folder and last reply. Only sessions of this workflow's project start it, never those of its passes."));
    } else if (schedule?.on === "pr_opened") {
      lines.push(element("p", "muted", "{{input}}: the pull request's number, title, branch and link. kindric asks gh every 5 minutes in the workflow's folder; those open before start nothing."));
      if (this.triggerProblem) lines.push(element("p", "wf-warn", this.triggerProblem));
    } else if (schedule) {
      lines.push(row("with input", input(schedule.input, (value) => this.change((workflow) => (workflow.schedule.input = value)), "typed as {{input}}")));
      lines.push(element("p", "muted", "kindric starts it while the app runs, never twice at once; its sessions ask no permission."));
    }
    return lines;
  }

  // Ask an AI (decision 752): a session on the account chosen builds or changes this workflow, and
  // the canvas follows what it writes. It never runs it.
  askLines() {
    const accounts = [["the project's account", ""], ...(this.parts.accounts ?? []).map((name) => [name, name])];
    const who = select(accounts, this.askAccount ?? "", (value) => (this.askAccount = value));
    const request = area(this.askText ?? "", (value) => (this.askText = value), "say what to build or change");
    const lines = [element("h6", "", "ask an AI"), row("account", who), request, button("ask", () => this.ask(), "wf-act wf-ask")];
    if (this.asked) lines.push(element("p", "muted", this.asked));
    return lines;
  }

  async ask() {
    const request = (this.askText ?? "").trim();
    if (!request) return;
    await this.flush();
    this.asked = "opening a session…";
    if (!this.selected) this.drawPanel(null);
    try {
      const session = await invoke("workflow_ask", { name: this.workflow.name, account: this.askAccount || null, request });
      this.asked = `${session} works on it: the canvas follows what it writes; the session is in the bar.`;
      this.askText = "";
    } catch (error) {
      this.asked = String(error);
    }
    if (this.mode === "edit" && !this.selected) this.drawPanel(null);
  }

  // While editing, reads the workflow again now and then: what a session writes shows here. Not
  // while a change of the page waits to be kept, nor during a drag.
  follow() {
    clearTimeout(this.following);
    if (this.mode !== "edit" || !this.dialog.open) return;
    this.following = setTimeout(async () => {
      if (this.mode === "edit" && !this.drag && !this.saveTimer && !this.saving && this.workflow) {
        try {
          const read = await invoke("workflow_read", { name: this.workflow.name });
          this.triggerProblem = read.trigger_problem ?? null;
          const changed = JSON.stringify(read.workflow) !== JSON.stringify(this.workflow);
          if (changed && this.mode === "edit" && !this.drag && !this.saveTimer) {
            this.workflow = read.workflow;
            this.problems = read.problems;
            if (this.selected?.block && !this.workflow.blocks.some((block) => block.id === this.selected.block)) this.selected = null;
            // A field being typed in keeps its cursor: only the canvas is drawn again then.
            if (this.panel.contains(document.activeElement)) this.drawCanvas();
            else this.draw();
            this.drawStatus();
          }
        } catch {
          // Renamed or removed by a session: the page keeps what it shows.
        }
      }
      this.follow();
    }, FOLLOW_EVERY);
  }

  blockPanel(block) {
    const kind = block.kind;
    const head = element("div", "wf-panel-head");
    head.append(element("span", "wf-glyph", GLYPHS[kind.type]), element("b", "", block.id), element("span", "muted", `${kind.type === "agent" ? "agent" : kind.type} block`));
    const edit = (apply) => this.change((workflow) => apply(workflow.blocks.find((known) => known.id === block.id)));
    const idField = input(block.id, () => {});
    idField.addEventListener("change", () => {
      const renamed = renameBlock(this.workflow, block.id, idField.value.trim());
      if (!renamed) {
        idField.value = block.id;
        this.status.textContent = "an id takes letters, digits, _ and -, and is not taken";
        return;
      }
      this.selected = { block: idField.value.trim() };
      this.change(() => renamed, true);
    });
    const lines = [head, row("id", idField), row("title", input(block.title, (value) => edit((it) => (it.title = value)), "optional"))];
    if (kind.type === "agent") {
      const agents = [["the session itself", ""], ...(this.parts.agents ?? []).map((agent) => [agent.name, agent.name])];
      lines.push(row("agent", select(agents, kind.agent ?? "", (value) => edit((it) => (it.kind.agent = value || undefined)))));
      const accounts = [["the project's", ""], ...(this.parts.accounts ?? []).map((name) => [name, name])];
      lines.push(row("account", select(accounts, kind.account ?? "", (value) => edit((it) => (it.kind.account = value || undefined)))));
      lines.push(row("folder", input(kind.directory, (value) => edit((it) => (it.kind.directory = value)))));
      lines.push(element("h6", "", "task"));
      const task = area(kind.prompt, (value) => edit((it) => (it.kind.prompt = value)), "what the agent does");
      lines.push(task, this.refChips(block, task, (value) => edit((it) => (it.kind.prompt = value))));
      lines.push(element("h6", "", "gives back"), ...this.outputRows(block));
    } else if (kind.type === "script") {
      lines.push(element("h6", "", "command"));
      const command = area(kind.command, (value) => edit((it) => (it.kind.command = value)), "run by the system's shell");
      lines.push(command, this.refChips(block, command, (value) => edit((it) => (it.kind.command = value))));
      lines.push(row("folder", input(kind.directory, (value) => edit((it) => (it.kind.directory = value)))));
    } else if (kind.type === "http") {
      const methods = ["GET", "POST", "PUT", "PATCH", "DELETE"].map((method) => [method, method]);
      lines.push(row("method", select(methods, kind.method, (value) => edit((it) => (it.kind.method = value)))));
      const url = input(kind.url, (value) => edit((it) => (it.kind.url = value)), "https://…");
      lines.push(row("URL", url), element("h6", "", "body"));
      const body = area(kind.body, (value) => edit((it) => (it.kind.body = value)));
      lines.push(body, this.refChips(block, body, (value) => edit((it) => (it.kind.body = value))));
    } else {
      const url = input(kind.url, (value) => edit((it) => (it.kind.url = value)), "https://…");
      lines.push(row("URL", url), this.refChips(block, url, (value) => edit((it) => (it.kind.url = value))));
    }
    if (kind.type !== "agent") {
      const gives = fieldsOf(block).map((field) => element("div", "wf-field muted", `${field.name} · ${field.description}`));
      lines.push(element("h6", "", "gives back"), ...gives);
    }
    const runs = select([1, 2, 3, 5, 10, 20].map((n) => [`${n}`, `${n}`]), `${block.max_runs ?? 5}`, (value) => edit((it) => (it.max_runs = Number(value))));
    lines.push(row("runs at most", runs));
    lines.push(...this.problemLines(problemsOf(this.problems, block.id)));
    lines.push(button("remove this block", () => this.removeChosen(), "wf-remove"));
    return lines;
  }

  // The values a text may take from earlier blocks; a click puts one where the cursor is.
  refChips(block, field, onChange) {
    const chips = element("div", "wf-refs");
    chips.append(element("span", "muted", "insert"));
    for (const ref of readable(this.workflow, block.id)) {
      const chip = button(ref, () => {
        const at = field.selectionStart ?? field.value.length;
        field.value = `${field.value.slice(0, at)}${ref}${field.value.slice(field.selectionEnd ?? at)}`;
        onChange(field.value);
        field.focus();
      }, "wf-ref");
      chips.append(chip);
    }
    return chips;
  }

  outputRows(block) {
    const output = block.kind.output ?? [];
    const edit = (apply) => this.change((workflow) => apply(workflow.blocks.find((known) => known.id === block.id).kind.output), true);
    const rows = output.map((field, at) => {
      const line = element("div", "wf-out");
      const name = input(field.name, () => {});
      name.addEventListener("change", () => edit((fields) => (fields[at].name = name.value.trim())));
      const kinds = [["yes / no", "yes_no"], ["text", "text"], ["number", "number"]];
      const kind = select(kinds, field.kind, (value) => edit((fields) => (fields[at].kind = value)));
      const about = input(field.description, (value) => this.change((workflow) => (workflow.blocks.find((known) => known.id === block.id).kind.output[at].description = value)), "what it means");
      line.append(name, kind, about, button("×", () => edit((fields) => fields.splice(at, 1)), "wf-x"));
      return line;
    });
    rows.push(button("+ field", () => edit((fields) => fields.push({ name: `field${fields.length + 1}`, kind: "text", description: "" })), "wf-add"));
    return rows;
  }

  linkPanel(at) {
    const link = this.workflow.links[at];
    const loop = loopLinks(this.workflow)[at];
    const from = this.workflow.blocks.find((block) => block.id === link.from);
    const head = element("div", "wf-panel-head");
    head.append(element("b", "", `${link.from} → ${link.to}`), element("span", "muted", loop ? "loop: runs it again" : "link"));
    const edit = (apply) => this.change((workflow) => apply(workflow.links[at]), true);
    const fields = [["always", ""], ...fieldsOf(from ?? { kind: { type: "page" } }).map((field) => [field.name, field.name])];
    const lines = [head, row("when", select(fields, link.condition?.field ?? "", (value) => edit((it) => (it.condition = value ? { field: value, op: "is", value: "true" } : undefined))))];
    if (link.condition) {
      const ops = [["is", "is"], ["is not", "is_not"], ["contains", "contains"]];
      lines.push(row("test", select(ops, link.condition.op, (value) => edit((it) => (it.condition.op = value)))));
      lines.push(row("value", input(link.condition.value, (value) => this.change((workflow) => (workflow.links[at].condition.value = value)))));
    }
    if (loop) lines.push(element("p", "muted", `${link.to} and what follows it run again, at most ${this.workflow.blocks.find((block) => block.id === link.to)?.max_runs ?? 5} times, then the workflow asks you.`));
    lines.push(button("remove this link", () => this.removeChosen(), "wf-remove"));
    return lines;
  }

  removeChosen() {
    if (this.selected?.block) {
      const id = this.selected.block;
      this.selected = null;
      this.change(() => removeBlock(this.workflow, id), true);
    } else if (Number.isInteger(this.selected?.link)) {
      const at = this.selected.link;
      this.selected = null;
      this.change(() => removeLink(this.workflow, at), true);
    }
  }

  // ---- keeping changes

  // Applies `apply` to a copy of the workflow (or takes what it returns), keeps it after a pause;
  // `redraw` draws the panel again too (a typed letter does not, to keep the cursor).
  change(apply, redraw = false) {
    const copy = structuredClone(this.workflow);
    const given = apply(copy);
    // `apply` changes the copy, or gives a whole new workflow.
    this.workflow = given && Array.isArray(given.blocks) ? given : copy;
    if (redraw) this.draw();
    else this.drawCanvas();
    clearTimeout(this.saveTimer);
    this.status.textContent = "saving…";
    this.saveTimer = setTimeout(() => this.saveNow(), SAVE_AFTER);
  }

  async saveNow() {
    clearTimeout(this.saveTimer);
    this.saveTimer = null;
    const workflow = this.workflow;
    if (!workflow) return;
    const previous = this.savedName && this.savedName !== workflow.name ? this.savedName : null;
    this.saving = invoke("workflow_save", { workflow, previous })
      .then((problems) => {
        this.problems = problems;
        this.savedName = workflow.name;
        this.drawStatus();
        if (this.mode === "edit") this.refreshMarks();
      })
      .catch((error) => {
        this.status.textContent = String(error);
      });
    await this.saving;
    this.saving = null;
  }

  // What changes with the problems alone: the marks on the blocks and the run button.
  refreshMarks() {
    for (const node of this.canvas.querySelectorAll(".wf-node[data-block]")) node.classList.toggle("wf-has-problem", problemsOf(this.problems, node.dataset.block).length > 0);
    if (!this.selected) this.panel.replaceChildren(...this.workflowPanel());
  }

  async flush() {
    if (this.saveTimer) await this.saveNow();
    if (this.saving) await this.saving;
  }

  drawStatus() {
    if (this.mode === "pass") {
      this.status.textContent = "";
      return;
    }
    const count = this.problems.length;
    this.status.textContent = count ? `saved · ${count} problem${count > 1 ? "s" : ""} before it can run` : "saved";
    this.status.classList.toggle("wf-warn", count > 0);
    this.runButton.disabled = count > 0 || !this.workflow?.blocks.length;
  }

  // ---- a pass

  async run() {
    await this.flush();
    if (this.problems.length) return;
    try {
      const id = await invoke("workflow_run", { name: this.workflow.name, input: this.inputField.value, tab: this.place?.tab ?? null });
      this.watch(id, true);
    } catch (error) {
      this.status.textContent = String(error);
    }
  }

  // Shows the pass `id` on the canvas, read again every second until it is over; `now`: it has just
  // started, else it shows only while it runs.
  async watch(id, now) {
    clearTimeout(this.watching);
    let pass;
    try {
      pass = await invoke("workflow_pass", { id });
    } catch (error) {
      if (now) this.status.textContent = String(error);
      return;
    }
    if (!now && this.mode !== "pass" && pass.state === "over") return;
    if (this.mode === "list" || !this.dialog.open) return;
    this.pass = pass;
    this.passId = id;
    if (this.mode !== "pass") {
      clearTimeout(this.following);
      this.mode = "pass";
      this.selected = null;
      this.body.classList.add("wf-passing");
      this.hint.textContent = "esc back to editing · the pass runs on its own · its sessions are under its chip in the bar, and here";
      this.runBox.hidden = true;
    }
    this.draw();
    if (pass.state !== "over") this.watching = setTimeout(() => this.watch(id, true), WATCH_EVERY);
  }

  passPanel(look) {
    const head = element("div", "wf-panel-head");
    head.append(element("b", "", "pass"), element("span", "muted", look.state === "over" ? "over" : "running"));
    const lines = [head];
    for (const block of this.workflow.blocks) {
      const state = look.blocks.get(block.id) ?? { look: "idle", runs: 0, reason: "" };
      const line = element("div", "wf-log");
      const words = { done: "done", running: "running", failed: "could not run", skipped: "skipped", idle: "not yet" }[state.look];
      line.append(element("span", `wf-dot wf-dot-${state.look}`), element("b", "", block.id), element("span", "muted", `${words}${state.runs > 1 ? ` · ${state.runs} runs` : ""}`));
      lines.push(line);
      if (state.look === "failed" && state.reason) lines.push(element("p", "wf-problem wf-why", state.reason));
    }
    const sessions = Object.entries(this.pass?.sessions ?? {});
    if (sessions.length) {
      lines.push(element("h6", "", "sessions of this pass"));
      for (const [block, session] of sessions) {
        const line = button("", () => {
          const problem = this.hooks.openSession?.(session) ?? null;
          if (problem) this.status.textContent = problem;
        }, "wf-log wf-session");
        line.append(element("b", "", block), element("span", "muted", session), element("span", "wf-open", "open ▸"));
        line.title = "open this session";
        lines.push(line);
      }
    }
    // Another pass of the workflow, with the same input; this one goes on (decision 760).
    lines.push(button("run again", () => this.runAgain(), "wf-add"));
    if (look.state !== "working") lines.push(button("back to editing", () => this.backToEdit(), "wf-act wf-back"));
    else lines.push(button("stop the pass", async () => invoke("workflow_stop", { id: this.passId }).catch((error) => (this.status.textContent = String(error))), "wf-add"));
    return lines;
  }

  async runAgain() {
    try {
      const id = await invoke("workflow_run", { name: this.workflow.name, input: this.pass?.run?.input ?? "", tab: this.place?.tab ?? null });
      this.watch(id, true);
    } catch (error) {
      this.status.textContent = String(error);
    }
  }

  backToEdit() {
    clearTimeout(this.watching);
    this.mode = "edit";
    this.pass = null;
    this.showEditor();
  }

  key(event) {
    if (!this.dialog.open) return;
    const typing = ["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement?.tagName);
    if ((event.key === "Delete" || event.key === "Backspace") && !typing && this.mode === "edit" && this.selected) {
      event.preventDefault();
      this.removeChosen();
      return;
    }
    if (event.key !== "Escape") return;
    if (this.drag) return;
    if (this.mode === "pass") {
      event.preventDefault();
      this.backToEdit();
    } else if (this.mode === "edit" && this.selected) {
      event.preventDefault();
      this.choose(null);
    } else if (this.mode === "edit") {
      event.preventDefault();
      this.showList();
    }
  }
}
