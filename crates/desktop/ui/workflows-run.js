// A run, read only (decision 798-11, screen 5 of the mockups): the canvas of the blueprint as the
// run started with it, the state of each node, and on the right what the chosen node did: its
// pass, its state, the fields it gave and, for an agent, its thread, read from the session's
// transcript. No session opens. While the run goes, it is read again every 2 s, and the thread
// of a pass that runs with it. What it shows comes from workflows-run-state.js.

import { WorkflowCanvas } from "./workflows-canvas.js";
import { KIND_NAMES, arranged, stacked } from "./workflows-graph.js";
import { nodeStates, panelOf, runLine, threadGoing, threadLines } from "./workflows-run-state.js";

const { invoke } = window.__TAURI__.core;

const EVERY = 2000;
const CONFIRM_MS = 4000;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export class WorkflowRun {
  // `page`: { back(), say(text) }.
  constructor(root, page) {
    this.root = root;
    this.page = page;
    this.backButton = root.querySelector(".wf-rv-back");
    this.nameText = root.querySelector(".wf-rv-name");
    this.lineText = root.querySelector(".wf-rv-line");
    this.stopButton = root.querySelector(".wf-rv-stop");
    this.panel = root.querySelector(".wf-run-panel");
    this.zoomText = root.querySelector(".wf-zoom");
    this.canvas = new WorkflowCanvas(root.querySelector(".wf-canvas"), {
      editable: false,
      on: {
        select: (selection) => selection?.node && this.select(selection.node, undefined),
        zoomed: (scale) => {
          this.zoomText.textContent = `${Math.round(scale * 100)}%`;
        },
      },
    });
    this.backButton.addEventListener("click", () => this.page.back());
    root.querySelector(".wf-zoom-out").addEventListener("click", () => this.canvas.zoom(1 / 1.2));
    root.querySelector(".wf-zoom-in").addEventListener("click", () => this.canvas.zoom(1.2));
    this.zoomText.addEventListener("click", () => this.canvas.actualSize());
    root.querySelector(".wf-fit").addEventListener("click", () => this.fit());
    this.stopButton.addEventListener("click", () => this.stop());
    this.view = null;
    this.timer = null;
    this.thread = null;
    this.asked = 0;
  }

  isOpen() {
    return !this.root.hidden;
  }

  // Opens run `id`; `from`: the view it was opened from, « running » or « history ».
  async open(id, from) {
    this.id = id;
    this.from = from;
    this.selected = null;
    this.pass = undefined;
    this.thread = null;
    this.stopping = false;
    this.view = null;
    this.backButton.textContent = from === "history" ? "History /" : "Running /";
    this.nameText.textContent = "";
    this.lineText.textContent = "";
    this.panel.replaceChildren();
    this.root.hidden = false;
    await this.read();
    if (!this.view) return;
    this.selected = this.firstNode();
    this.drawPanel();
    this.readThread();
    // At once, not at the next frame: the nodes would move under a click just made.
    this.fit();
    this.backButton.focus();
    clearInterval(this.timer);
    this.timer = setInterval(() => this.refresh(), EVERY);
  }

  close() {
    clearInterval(this.timer);
    this.timer = null;
    this.root.hidden = true;
    this.view = null;
  }

  // The node shown first: one that runs or waits, else the last one that ran.
  firstNode() {
    const steps = [...(this.view?.run?.steps ?? [])].sort((one, other) => one.seq - other.seq);
    const going = steps.find((step) => ["running", "waiting"].includes(step.state.state));
    return (going ?? steps.at(-1))?.node ?? this.view?.order?.[0] ?? null;
  }

  async read() {
    try {
      const view = await invoke("workflow_run", { id: this.id });
      if (stacked(view.run.blueprint.nodes)) view.run.blueprint.nodes = arranged(view.run.blueprint, view.order);
      this.view = view;
    } catch (error) {
      this.page.say(String(error));
      return;
    }
    this.drawHead();
    this.drawCanvas();
  }

  // Every 2 s while the run goes: the run again, then its thread if the pass shown runs. Once it
  // ended, a last read and no more.
  async refresh() {
    if (!this.isOpen()) return;
    const going = !this.view?.run?.ended;
    if (!going) {
      clearInterval(this.timer);
      this.timer = null;
      return;
    }
    const before = this.panelNow();
    await this.read();
    if (!this.isOpen()) return;
    const after = this.panelNow();
    if (threadGoing(before?.step) || before?.step?.session !== after?.step?.session) await this.readThread(true);
    this.drawPanel();
  }

  panelNow() {
    return this.view && this.selected ? panelOf(this.view, this.selected, this.pass) : null;
  }

  fit() {
    this.canvas.fit({ top: 40, right: 40, bottom: 56, left: 130 });
  }

  drawHead() {
    const run = this.view.run;
    this.nameText.textContent = run.blueprint.name;
    this.lineText.textContent = runLine(run);
    this.stopButton.hidden = Boolean(run.ended);
    this.stopButton.textContent = this.stopping ? "really stop?" : "stop";
    this.stopButton.classList.toggle("asking", this.stopping);
  }

  drawCanvas() {
    this.canvas.draw(this.view.run.blueprint, { order: this.view.order, problems: new Map(), selected: this.selected ? { node: this.selected } : null, states: nodeStates(this.view) });
  }

  async select(node, pass) {
    if (node === this.selected && pass === this.pass) return;
    this.selected = node;
    this.pass = pass;
    this.thread = null;
    this.drawCanvas();
    this.drawPanel();
    await this.readThread();
  }

  // The thread of the pass shown, when it is an agent's with a session; a late answer for another
  // node or pass is dropped.
  async readThread(again = false) {
    const shown = this.panelNow();
    if (!shown?.thread) {
      this.thread = null;
      return;
    }
    const asked = ++this.asked;
    let thread;
    try {
      thread = await invoke("workflow_thread", { run: this.id, node: this.selected, pass: shown.pass });
    } catch (error) {
      thread = { error: String(error) };
    }
    if (asked !== this.asked || !this.isOpen()) return;
    if (again && thread.error && this.thread && !this.thread.error) return;
    this.thread = thread;
    this.drawPanel();
  }

  drawPanel() {
    const shown = this.panelNow();
    const focused = this.panel.contains(document.activeElement) ? document.activeElement.dataset?.focus : undefined;
    this.panel.replaceChildren(...(shown ? this.panelParts(shown) : [element("p", "muted", "Click a node to see what it did.")]));
    if (focused) this.panel.querySelector(`[data-focus="${CSS.escape(focused)}"]`)?.focus();
  }

  panelParts(shown) {
    const { node } = shown;
    const head = element("div", "wf-panel-head");
    head.dataset.kind = node.kind;
    head.append(element("span", "wf-panel-kind", (KIND_NAMES[node.kind] ?? node.kind).toUpperCase()), element("span", "wf-panel-title", node.title));
    if (shown.passes.length > 1) {
      const passes = element("div", "wf-rv-passes");
      passes.setAttribute("role", "group");
      passes.setAttribute("aria-label", "pass");
      for (const pass of shown.passes) {
        const button = element("button", pass === shown.pass ? "on" : "", `pass ${pass}`);
        button.type = "button";
        button.dataset.focus = `pass:${pass}`;
        button.setAttribute("aria-pressed", String(pass === shown.pass));
        button.addEventListener("click", () => this.select(node.id, pass));
        passes.append(button);
      }
      head.append(passes);
    }
    const parts = [head, element("div", "wf-rv-state", shown.state)];
    if (shown.left) parts.push(element("div", "muted", "A condition left it out of the pass going."));
    if (shown.again) parts.push(element("div", "muted", "An edge back started a new pass: it comes again."));
    if (shown.purpose) parts.push(element("div", "muted", shown.purpose));
    if (shown.branch) parts.push(element("div", "", `took « ${shown.branch} »`));
    if (shown.missing) parts.push(element("div", "wf-rv-missing", `lacked ${shown.missing.ask}: the run went back for it`));
    if (node.kind === "agent") parts.push(...this.threadParts(shown));
    parts.push(element("div", "wf-lbl", "Gives"));
    if (shown.gives.length) {
      const gives = element("div", "wf-rv-gives");
      for (const [name, value] of shown.gives) gives.append(element("code", "", name), element("span", "", value));
      parts.push(gives);
    } else parts.push(element("div", "muted", shown.step?.state?.state === "done" ? "nothing" : "nothing yet"));
    return parts;
  }

  threadParts(shown) {
    if (!shown.thread) return shown.step ? [element("div", "muted", "Its session has not started yet.")] : [];
    if (!this.thread) return [element("div", "muted", "reading its thread…")];
    if (this.thread.error) return [element("div", "wf-rv-missing", this.thread.error)];
    const parts = [element("div", "muted", `${this.thread.agent} · ${this.thread.account} · read only`)];
    const lines = threadLines(this.thread.steps);
    if (!lines.length) parts.push(element("div", "muted", "Nothing in its transcript yet."));
    for (const line of lines) {
      if (line.kind === "tool") {
        const tool = element("div", line.failed ? "wf-th-tool no" : "wf-th-tool");
        tool.append(element("b", "", line.text));
        if (line.result) tool.append(element("span", "muted", ` · ${line.result}`));
        parts.push(tool);
        continue;
      }
      const message = element("div", `wf-th-msg wf-th-${line.kind}`);
      if (line.kind === "prompt") message.append(element("div", "wf-th-who", "prompt"));
      if (line.last) message.append(element("div", "wf-th-who", "last reply"));
      message.append(document.createTextNode(line.text));
      parts.push(message);
    }
    return parts;
  }

  // « stop », then « really stop? » for 4 s: a run stopped does not come back.
  async stop() {
    if (!this.stopping) {
      this.stopping = true;
      this.drawHead();
      setTimeout(() => {
        if (!this.stopping || !this.view) return;
        this.stopping = false;
        this.drawHead();
      }, CONFIRM_MS);
      return;
    }
    this.stopping = false;
    try {
      this.page.say(await invoke("workflow_stop", { id: this.id }));
    } catch (error) {
      this.page.say(String(error));
    }
    await this.read();
  }
}
