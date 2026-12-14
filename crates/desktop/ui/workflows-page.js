// The Workflows page (F7; decisions 795-798, 810): the blueprints, shared by all projects, apart
// from the runs that go and from the history of the last 30 days. A run shows only its global
// stage, never its sessions. What the rows say comes from workflows-board.js; the data from the
// commands of crates/desktop/src/flows.rs. While the page is open, the runs are read again every
// 2 s; the badge of the bar (« N workflows running ») every 5 s. A blueprint opens in the editor
// (workflows-editor.js), in the same dialog: Esc there goes back to the list. « launch » on a row
// or in the editor opens the launch window over the page (workflows-launch.js). A run of « running »
// or « history » opens read only, with the state of each node (workflows-run.js).

import { VIEWS, KIND_LABELS, chain, folderName, gaveText, goingCount, history, lastRun, lasted, matching, projectsOf, runningCount, stage, startedByText, startsOf, when, endText } from "./workflows-board.js";
import { namesShown, stepAmong } from "./ui-file.js";
import { WorkflowEditor } from "./workflows-editor.js";
import { WorkflowLaunch } from "./workflows-launch.js";
import { WorkflowRun } from "./workflows-run.js";

const { invoke } = window.__TAURI__.core;

const OPEN_EVERY = 2000;
const BAR_EVERY = 5000;
// How long a « stop » waits for its second click.
const CONFIRM_MS = 4000;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function twoLines(main, sub, className) {
  const cell = element("div", className);
  cell.append(element("div", "wf-main", main));
  if (sub) cell.append(element("div", "wf-sub muted", sub));
  return cell;
}

export class WorkflowsPage {
  // `badge`: the button of the bar that counts the runs going. `context()` → { accounts, project:
  // the folder of the tab in view, labels(accounts) → Map of each account with its usage }.
  constructor(dialog, badge, context) {
    this.dialog = dialog;
    this.badge = badge;
    this.tabs = [...dialog.querySelectorAll(".wf-view-tab")];
    this.boxes = Object.fromEntries(VIEWS.map((view) => [view, dialog.querySelector(`.wf-${view}-box`)]));
    this.searchField = dialog.querySelector(".wf-search");
    this.projectField = dialog.querySelector(".wf-project");
    this.blueprintField = dialog.querySelector(".wf-blueprint");
    this.message = dialog.querySelector(".wf-message");
    this.newButton = dialog.querySelector(".wf-new");
    this.editorBox = dialog.querySelector(".wf-editor");
    this.launcher = new WorkflowLaunch(dialog.querySelector(".wf-launch"), { context, launched: (id, name) => this.launched(id, name) });
    this.editor = new WorkflowEditor(this.editorBox, { context, say: (text) => this.say(text), back: () => this.back(), launch: (checked) => this.launcher.open(checked) });
    this.runView = new WorkflowRun(dialog.querySelector(".wf-runview"), { say: (text) => this.say(text), back: () => this.back() });
    this.newButton.addEventListener("click", () => this.edit(null));
    this.viewName = "blueprints";
    this.blueprints = { blueprints: [], unreadable: [] };
    this.runs = { runs: [], waiting: [], unreadable: [] };
    this.stopping = null;
    this.timer = null;
    for (const tab of this.tabs) tab.addEventListener("click", () => this.switchTo(tab.dataset.view));
    this.searchField.addEventListener("input", () => this.draw());
    this.projectField.addEventListener("change", () => this.draw());
    this.blueprintField.addEventListener("change", () => this.draw());
    badge.addEventListener("click", () => this.open("running"));
    document.addEventListener("keydown", (event) => {
      if (!dialog.open || event.key !== "F7" || this.editing() || this.runView.isOpen() || this.launcher.isOpen()) return;
      event.preventDefault();
      this.switchTo(stepAmong(this.shownViews(), this.viewName, 1));
    });
    dialog.addEventListener("cancel", (event) => {
      if (this.launcher.isOpen()) {
        event.preventDefault();
        this.launcher.close();
        return;
      }
      if (!this.editing() && !this.runView.isOpen()) return;
      event.preventDefault();
      this.back();
    });
    dialog.addEventListener("close", () => {
      if (this.launcher.isOpen()) this.launcher.close();
      if (this.runView.isOpen()) this.showRun(null);
      if (this.editing()) {
        this.editor.flush();
        this.showEditor(false);
      }
      clearInterval(this.timer);
      this.timer = null;
      this.stopping = null;
    });
  }

  // Counts the runs for the bar now, then every 5 s.
  start() {
    this.readRuns();
    setInterval(() => {
      if (!this.dialog.open) this.readRuns();
    }, BAR_EVERY);
  }

  shownViews() {
    return namesShown(VIEWS, (view) => this.tabs.find((tab) => tab.dataset.view === view));
  }

  async open(view = "blueprints") {
    if (!this.dialog.open) this.dialog.showModal();
    if (this.editing() || this.runView.isOpen()) await this.back();
    this.say("");
    const shown = this.shownViews();
    this.switchTo(shown.includes(view) ? view : (shown[0] ?? view));
    clearInterval(this.timer);
    this.timer = setInterval(() => this.readRuns(), OPEN_EVERY);
    await Promise.all([this.readBlueprints(), this.readRuns()]);
  }

  editing() {
    return !this.editorBox.hidden;
  }

  showEditor(shown) {
    if (!shown) this.editor.leave();
    this.editorBox.hidden = !shown;
    this.dialog.classList.toggle("editing", shown);
  }

  // Opens `checked` in the editor, or a new blueprint when it is null.
  async edit(checked) {
    this.say("");
    this.showEditor(true);
    await this.editor.open(checked);
  }

  // Opens run `id` read only, from the view in sight; null closes it.
  async showRun(id) {
    if (id === null) {
      this.runView.close();
      this.dialog.classList.toggle("editing", this.editing());
      return;
    }
    this.say("");
    this.dialog.classList.add("editing");
    await this.runView.open(id, this.viewName);
  }

  // A run asked from the launch window: shown with the runs going, where it waits for the service.
  async launched(id, name) {
    if (this.editing()) await this.back();
    this.switchTo("running");
    this.say(`« ${name} » launched: run ${id}.`);
    await this.readRuns();
  }

  // From the editor back to the list of blueprints, once what was changed is saved; from a run
  // back to the view it was opened from.
  async back() {
    if (this.runView.isOpen()) {
      const from = this.runView.from;
      this.showRun(null);
      this.switchTo(from);
      this.dialog.querySelector(`[data-focus="${CSS.escape(`run:${this.runView.id}`)}"]`)?.focus();
      return;
    }
    await this.editor.flush();
    this.showEditor(false);
    this.switchTo("blueprints");
    await this.readBlueprints();
  }

  switchTo(name) {
    this.viewName = name;
    for (const tab of this.tabs) tab.setAttribute("aria-selected", String(tab.dataset.view === name));
    for (const [view, box] of Object.entries(this.boxes)) box.hidden = view !== name;
    this.searchField.hidden = name !== "blueprints";
    this.newButton.hidden = name !== "blueprints";
    this.projectField.hidden = name === "blueprints";
    this.blueprintField.hidden = name !== "history";
    if (name === "blueprints") this.searchField.focus();
    this.draw();
  }

  say(text) {
    this.message.textContent = text;
    this.message.hidden = !text;
  }

  async readBlueprints() {
    try {
      this.blueprints = await invoke("workflow_blueprints");
    } catch (error) {
      this.say(String(error));
    }
    this.draw();
  }

  async readRuns() {
    try {
      this.runs = await invoke("workflow_runs");
    } catch (error) {
      if (this.dialog.open) this.say(String(error));
    }
    const going = goingCount(this.runs);
    this.badge.hidden = going === 0;
    this.badge.textContent = `${going} workflow${going === 1 ? "" : "s"} running`;
    if (this.dialog.open) this.draw();
  }

  draw() {
    if (!this.dialog.open) return;
    const going = goingCount(this.runs);
    this.tabs.find((tab) => tab.dataset.view === "blueprints").querySelector("b").textContent = String(this.blueprints.blueprints.length);
    this.tabs.find((tab) => tab.dataset.view === "running").querySelector("b").textContent = String(going);
    this.fillFilters();
    const box = this.boxes[this.viewName];
    // The rows are drawn anew every 2 s: the button that had the focus gets it back.
    const focused = box.contains(document.activeElement) ? document.activeElement.dataset?.focus : undefined;
    box.replaceChildren(...this[`${this.viewName}Rows`]());
    if (focused) box.querySelector(`[data-focus="${CSS.escape(focused)}"]`)?.focus();
  }

  // The project filter of « running » and « history », and the blueprint filter of « history »:
  // the choices of the rows the view has, the one chosen kept.
  fillFilters() {
    const rows = this.viewName === "running" ? [...this.runs.runs.filter((row) => !row.ended), ...this.runs.waiting] : history(this.runs);
    fill(this.projectField, "all projects", projectsOf(rows).map((project) => [project, folderName(project)]));
    const names = new Map(rows.map((row) => [row.blueprint, row.name]));
    fill(this.blueprintField, "all blueprints", [...names].sort((one, other) => one[1].localeCompare(other[1])));
  }

  filtered(rows) {
    const project = this.projectField.value;
    const blueprint = this.viewName === "history" ? this.blueprintField.value : "";
    return rows.filter((row) => (!project || row.project === project) && (!blueprint || row.blueprint === blueprint));
  }

  unreadable(list) {
    return list.map((why) => element("p", "wf-unreadable", `${why}. Open it in an editor, or remove it.`));
  }

  blueprintsRows() {
    const shown = matching(this.blueprints.blueprints, this.searchField.value);
    const rows = [this.head("wf-bp", ["Blueprint", "Starts", "Nodes", "Last run", "Running", ""])];
    for (const checked of shown) {
      const { blueprint, problems } = checked;
      const row = element("div", "wf-row wf-bp");
      const name = twoLines(blueprint.name, blueprint.description || "", "wf-name");
      const opener = element("button", "wf-open", "");
      opener.type = "button";
      opener.title = "open in the editor";
      opener.dataset.focus = `open:${blueprint.id}`;
      opener.replaceChildren(...name.childNodes);
      opener.addEventListener("click", () => this.edit(checked));
      name.append(opener);
      row.append(name);
      const starts = startsOf(blueprint);
      row.append(twoLines(starts.line, starts.detail));
      const strip = element("div", "wf-strip");
      chain(checked).forEach((node, index) => {
        if (index) strip.append(element("span", "wf-arrow", "→"));
        const chip = element("i", `wf-kind wf-kind-${node.kind}`, KIND_LABELS[node.kind]);
        chip.title = node.title;
        strip.append(chip);
      });
      if (problems.length) {
        const flag = element("span", "wf-problems", `${problems.length} problem${problems.length === 1 ? "" : "s"}`);
        flag.title = problems.map((problem) => (problem.node ? `${problem.node}: ${problem.message}` : problem.message)).join("\n");
        strip.append(flag);
      }
      row.append(strip);
      const last = lastRun(this.runs, blueprint.id);
      row.append(last ? twoLines(when(last.started), folderName(last.project)) : element("div", "muted", "—"));
      const count = runningCount(this.runs, blueprint.id);
      const running = element("div");
      running.append(count ? element("span", "wf-count", String(count)) : element("span", "muted", "—"));
      row.append(running);
      const launch = element("button", "wf-launch-open", "launch");
      launch.type = "button";
      launch.disabled = problems.length > 0;
      launch.title = problems.length ? "fix its problems in the editor first" : "launch it by hand";
      launch.dataset.focus = `launch:${blueprint.id}`;
      launch.addEventListener("click", () => this.launcher.open(checked));
      const end = element("div", "wf-end");
      end.append(launch);
      row.append(end);
      rows.push(row);
    }
    if (!this.blueprints.blueprints.length) rows.push(element("p", "wf-empty muted", "No blueprint yet: « new blueprint » starts one."));
    else if (!shown.length) rows.push(element("p", "wf-empty muted", "No blueprint matches this search."));
    rows.push(...this.unreadable(this.blueprints.unreadable));
    rows.push(element("p", "wf-foot muted", "Blueprints are shared by all projects. Each launch runs in a project, in its own worktree. Scheduled and event starts run even when the kindric window is closed."));
    return rows;
  }

  runningRows() {
    const going = this.filtered(this.runs.runs.filter((row) => !row.ended));
    const waiting = this.filtered(this.runs.waiting);
    const rows = [this.head("wf-run", ["Workflow", "Stage", "Started", ""])];
    for (const launch of waiting) {
      const row = element("div", "wf-row wf-run");
      row.append(twoLines(launch.name, folderName(launch.project), "wf-name"));
      row.append(twoLines("waiting for the service to start it", ""));
      row.append(twoLines(startedByText(launch.started_by), ""));
      row.append(this.stopButton(launch.id));
      rows.push(row);
    }
    for (const run of going) {
      const seen = stage(run);
      const row = element("div", "wf-row wf-run");
      row.append(this.runOpener(run.id, twoLines(run.name, [folderName(run.project), run.account].filter(Boolean).join(" · "), "wf-name")));
      const state = element("div", "wf-state");
      const bar = element("div", "wf-stage");
      for (const box of seen.boxes) {
        const cell = element("i", `wf-box wf-box-${box.state}`);
        cell.title = box.pass > 1 ? `${box.title} · pass ${box.pass}` : box.title;
        bar.append(cell);
      }
      const line = element("div", "wf-stage-line");
      line.append(element("span", "wf-lead", seen.head));
      for (const badge of seen.badges) line.append(element("span", `wf-badge wf-badge-${badge.kind}`, badge.text));
      state.append(bar, line);
      row.append(state);
      row.append(twoLines(when(run.started), `${startedByText(run.started_by)} · ${lasted(run)}`));
      row.append(this.stopButton(run.id));
      rows.push(row);
    }
    if (!going.length && !waiting.length) rows.push(element("p", "wf-empty muted", "No workflow is running."));
    rows.push(...this.unreadable(this.runs.unreadable));
    rows.push(element("p", "wf-foot muted", "A run's agents are not in the tab bar nor the overview. Stop ends a run where it is: its worktree stays."));
    return rows;
  }

  historyRows() {
    const ended = this.filtered(history(this.runs));
    const rows = [this.head("wf-history", ["Workflow", "Project", "Started by", "When", "End", "Gave"])];
    for (const run of ended) {
      const row = element("div", "wf-row wf-history");
      row.append(this.runOpener(run.id, twoLines(run.name, "", "wf-name")));
      row.append(element("div", "", folderName(run.project)));
      row.append(element("div", "", startedByText(run.started_by)));
      row.append(twoLines(when(run.started), lasted(run)));
      row.append(element("div", run.ended.end === "stopped" ? "muted" : "wf-finished", endText(run.ended)));
      const gave = run.ended.end === "stopped" ? `stopped at ${stage(run).done}/${run.nodes.length}` : gaveText(run);
      const cell = element("div", "wf-gave", gave || "—");
      cell.title = run.gave.map((one) => `${one.name}: ${one.value}`).join("\n");
      row.append(cell);
      rows.push(row);
    }
    if (!ended.length) rows.push(element("p", "wf-empty muted", "No workflow ended in the last 30 days."));
    return rows;
  }

  // The name cell of a run's row, as a button that opens the run read only.
  runOpener(id, cell) {
    const opener = element("button", "wf-open wf-name", "");
    opener.type = "button";
    opener.title = "see where each node is and what it did";
    opener.dataset.focus = `run:${id}`;
    opener.replaceChildren(...cell.childNodes);
    opener.addEventListener("click", () => this.showRun(id));
    return opener;
  }

  head(className, names) {
    const row = element("div", `wf-row wf-head ${className}`);
    for (const name of names) row.append(element("span", "", name));
    return row;
  }

  // « stop », then « really stop? » for 4 s: a run stopped does not come back.
  stopButton(id) {
    const cell = element("div", "wf-actions");
    const asking = this.stopping === id;
    const button = element("button", asking ? "wf-stop asking" : "wf-stop", asking ? "really stop?" : "stop");
    button.type = "button";
    button.dataset.focus = `stop:${id}`;
    button.addEventListener("click", async () => {
      if (this.stopping !== id) {
        this.stopping = id;
        this.draw();
        setTimeout(() => {
          if (this.stopping === id) {
            this.stopping = null;
            this.draw();
          }
        }, CONFIRM_MS);
        return;
      }
      this.stopping = null;
      try {
        this.say(await invoke("workflow_stop", { id }));
      } catch (error) {
        this.say(String(error));
      }
      await this.readRuns();
    });
    cell.append(button);
    return cell;
  }
}

// Fills a <select> with « all » then `choices` ([value, label]), keeping the value chosen while it
// is still there.
function fill(select, all, choices) {
  const kept = select.value;
  const options = [new Option(all, ""), ...choices.map(([value, label]) => new Option(label, value))];
  select.replaceChildren(...options);
  select.value = choices.some(([value]) => value === kept) ? kept : "";
}
