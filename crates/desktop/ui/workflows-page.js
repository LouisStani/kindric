// The Workflows page (F7; decisions 795-798, 810, 845-848): what runs now and the blueprints,
// shared by all projects, then the history of the last 30 days. A run shows only its global stage,
// never its sessions. What the rows say comes from workflows-board.js; the data from the commands
// of crates/desktop/src/flows.rs. While the page is in sight, the runs are read again every 2 s;
// the badge of the column (« N workflows running ») every 5 s. A blueprint opens in the editor
// (workflows-editor.js), a run read only with the state of each node (workflows-run.js), both in
// the place of the list: Esc goes back one step. « launch » opens the launch window over the page
// (workflows-launch.js).

import { VIEWS, KIND_ICONS, chain, folderName, gaveText, goingCount, history, lastRun, lasted, matching, projectsOf, stage, startedByText, startsOf, when, endText } from "./workflows-board.js";
import { icon } from "./icons.js";
import { namesShown } from "./ui-file.js";
import { forPage } from "./work-pages.js";
import { KIND_NAMES } from "./workflows-graph.js";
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

function button(className, text) {
  const node = element("button", className, text);
  node.type = "button";
  return node;
}

function twoLines(main, sub, className) {
  const cell = element("div", className);
  cell.append(element("div", "wf-main", main));
  if (sub) {
    const line = element("div", "wf-sub", sub);
    line.title = sub;
    cell.append(line);
  }
  return cell;
}

function count(number, one) {
  return `${number} ${one}${number === 1 ? "" : "s"}`;
}

export class WorkflowsPage {
  // `root`: its section of #work; `pages`: the WorkPages. `badge`: the button of the column that counts the runs going. `context()` → { accounts, project:
  // the folder of the tab in view, labels(accounts) → Map of each account with its usage }.
  constructor(root, pages, badge, context) {
    this.root = root;
    this.page = pages.add(root, () => this.left());
    this.badge = badge;
    this.tabs = [...root.querySelectorAll(".wf-view-tab")];
    this.bodies = [...root.querySelectorAll(".page-body")];
    this.boxes = Object.fromEntries(["running", "blueprints", "history"].map((name) => [name, root.querySelector(`.wf-${name}-box`)]));
    this.findBox = root.querySelector(".wf-find");
    this.searchField = root.querySelector(".wf-search");
    this.projectField = root.querySelector(".wf-project");
    this.blueprintField = root.querySelector(".wf-blueprint");
    this.message = root.querySelector(".wf-message");
    this.newButton = root.querySelector(".wf-new");
    this.editorBox = root.querySelector(".wf-editor");
    this.launcher = new WorkflowLaunch(root.querySelector(".wf-launch"), { context, launched: (id, name) => this.launched(id, name) });
    this.editor = new WorkflowEditor(this.editorBox, { context, say: (text) => this.say(text), back: () => this.back(), launch: (checked) => this.launcher.open(checked) });
    this.runView = new WorkflowRun(root.querySelector(".wf-runview"), { say: (text) => this.say(text), back: () => this.back() });
    this.newButton.addEventListener("click", () => this.edit(null));
    this.viewName = "now";
    this.blueprints = { blueprints: [], unreadable: [] };
    this.runs = { runs: [], waiting: [], unreadable: [] };
    this.stopping = null;
    this.timer = null;
    for (const tab of this.tabs) tab.addEventListener("click", () => this.switchTo(tab.dataset.view));
    this.searchField.addEventListener("input", () => this.draw());
    this.projectField.addEventListener("change", () => this.draw());
    this.blueprintField.addEventListener("change", () => this.draw());
    badge.addEventListener("click", () => this.open());
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !forPage(this.page, event, document)) return;
      event.preventDefault();
      if (this.launcher.isOpen()) this.launcher.close();
      else if (this.editing() || this.runView.isOpen()) this.back();
      else this.page.close();
    });
  }

  // The page is no longer in sight: what was changed in the editor is saved.
  left() {
    if (this.launcher.isOpen()) this.launcher.close();
    if (this.runView.isOpen()) this.showRun(null);
    if (this.editing()) {
      this.editor.flush();
      this.showEditor(false);
    }
    clearInterval(this.timer);
    this.timer = null;
    this.stopping = null;
  }

  // Counts the runs for the bar now, then every 5 s.
  start() {
    this.readRuns();
    setInterval(() => {
      if (!this.page.isOpen) this.readRuns();
    }, BAR_EVERY);
  }

  shownViews() {
    return namesShown(VIEWS, (view) => this.tabs.find((tab) => tab.dataset.view === view));
  }

  // F7, its icon or the badge: the page, and from anywhere in it the list of what runs now.
  async open(view = "now") {
    if (this.launcher.isOpen()) this.launcher.close();
    this.page.show();
    if (this.editing() || this.runView.isOpen()) await this.back();
    if (!this.page.isOpen) return;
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
    this.root.classList.toggle("editing", shown);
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
      this.root.classList.toggle("editing", this.editing());
      return;
    }
    this.say("");
    this.root.classList.add("editing");
    await this.runView.open(id, this.viewName);
  }

  // A run asked from the launch window: shown with the runs going, where it waits for the service.
  async launched(id, name) {
    if (this.editing()) await this.back();
    this.switchTo("now");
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
      this.root.querySelector(`[data-focus="${CSS.escape(`run:${this.runView.id}`)}"]`)?.focus();
      return;
    }
    await this.editor.flush();
    this.showEditor(false);
    this.switchTo("now");
    await this.readBlueprints();
  }

  switchTo(name) {
    this.viewName = name;
    for (const tab of this.tabs) tab.setAttribute("aria-selected", String(tab.dataset.view === name));
    for (const body of this.bodies) body.hidden = body.dataset.view !== name;
    this.findBox.hidden = name !== "now";
    this.newButton.hidden = name !== "now";
    this.projectField.hidden = name !== "history";
    this.blueprintField.hidden = name !== "history";
    if (name === "now") this.searchField.focus();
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
      if (this.page.isOpen) this.say(String(error));
    }
    const going = goingCount(this.runs);
    this.badge.hidden = going === 0;
    this.badge.textContent = `${count(going, "workflow")} running`;
    if (this.page.isOpen) this.draw();
  }

  draw() {
    if (!this.page.isOpen) return;
    if (this.viewName === "history") this.fillFilters();
    for (const name of this.viewName === "now" ? ["running", "blueprints"] : ["history"]) {
      const box = this.boxes[name];
      // The rows are drawn anew every 2 s: the button that had the focus gets it back.
      const focused = box.contains(document.activeElement) ? document.activeElement.dataset?.focus : undefined;
      const rows = this[`${name}Rows`]();
      box.replaceChildren(...rows);
      box.classList.toggle("wf-empty-box", rows.length === 0);
      if (focused) box.querySelector(`[data-focus="${CSS.escape(focused)}"]`)?.focus();
    }
  }

  // The filters of the history: the projects and the blueprints its rows have, the one chosen kept.
  fillFilters() {
    const rows = history(this.runs);
    fill(this.projectField, "all projects", projectsOf(rows).map((project) => [project, folderName(project)]));
    const names = new Map(rows.map((row) => [row.blueprint, row.name]));
    fill(this.blueprintField, "all blueprints", [...names].sort((one, other) => one[1].localeCompare(other[1])));
  }

  filtered(rows) {
    const project = this.projectField.value;
    const blueprint = this.blueprintField.value;
    return rows.filter((row) => (!project || row.project === project) && (!blueprint || row.blueprint === blueprint));
  }

  unreadable(list) {
    return list.map((why) => element("p", "wf-unreadable", `${why}. Open it in an editor, or remove it.`));
  }

  blueprintsRows() {
    const shown = matching(this.blueprints.blueprints, this.searchField.value);
    const rows = [this.head("blueprints", this.blueprints.blueprints.length, "shared by all projects, each launch runs in one")];
    for (const checked of shown) {
      const { blueprint, problems } = checked;
      const row = element("div", "wf-row wf-bp");
      const opener = this.opener(`open:${blueprint.id}`, blueprint.name, blueprint.description || "", "open in the editor");
      opener.addEventListener("click", () => this.edit(checked));
      const starts = startsOf(blueprint);
      row.append(opener, twoLines(starts.line, starts.detail), this.chainOf(checked));
      const last = lastRun(this.runs, blueprint.id);
      row.append(last ? twoLines(when(last.started), folderName(last.project)) : element("div", "wf-sub", "never launched"));
      const launch = button("page-button wf-launch-open", "launch");
      launch.disabled = problems.length > 0;
      launch.title = problems.length ? "fix its problems in the editor first" : "launch it by hand";
      launch.dataset.focus = `launch:${blueprint.id}`;
      launch.addEventListener("click", () => this.launcher.open(checked));
      const end = element("div", "wf-end");
      end.append(launch);
      row.append(end);
      rows.push(row);
    }
    if (!this.blueprints.blueprints.length) rows.push(element("p", "wf-empty", "No blueprint yet: « new blueprint » starts one."));
    else if (!shown.length) rows.push(element("p", "wf-empty", "No blueprint matches this search."));
    rows.push(...this.unreadable(this.blueprints.unreadable));
    return rows;
  }

  // The nodes of a blueprint in their order, one icon each, then what keeps it from being launched.
  chainOf(checked) {
    const cell = element("div", "wf-strip");
    for (const node of chain(checked)) {
      const kind = element("span", "wf-kind");
      kind.title = `${KIND_NAMES[node.kind]}: ${node.title}`;
      kind.append(icon(KIND_ICONS[node.kind]));
      cell.append(kind);
    }
    const { problems } = checked;
    if (problems.length) {
      const flag = element("span", "wf-problems", count(problems.length, "problem"));
      flag.title = problems.map((problem) => (problem.node ? `${problem.node}: ${problem.message}` : problem.message)).join("\n");
      cell.append(flag);
    }
    return cell;
  }

  // Nothing at all while nothing runs: the page then starts with the blueprints.
  runningRows() {
    const going = this.runs.runs.filter((row) => !row.ended);
    const { waiting, unreadable } = this.runs;
    if (!going.length && !waiting.length && !unreadable.length) return [];
    const rows = [this.head("running", goingCount(this.runs))];
    for (const launch of waiting) {
      const row = element("div", "wf-row wf-run");
      row.append(twoLines(launch.name, folderName(launch.project), "wf-name"));
      row.append(element("div", "wf-sub", "waiting for the service to start it"));
      row.append(twoLines(startedByText(launch.started_by), ""));
      row.append(this.stopButton(launch.id));
      rows.push(row);
    }
    for (const run of going) {
      const seen = stage(run);
      const row = element("div", "wf-row wf-run");
      row.append(this.runOpener(run.id, run.name, [folderName(run.project), run.account].filter(Boolean).join(" · ")));
      const state = element("div", "wf-state");
      const bar = element("div", "wf-stage");
      for (const box of seen.boxes) {
        const cell = element("i", `wf-box-${box.state}`);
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
    rows.push(...this.unreadable(unreadable));
    return rows;
  }

  historyRows() {
    const ended = this.filtered(history(this.runs));
    const rows = [this.head("ended", ended.length, "kept 30 days")];
    for (const run of ended) {
      const row = element("div", "wf-row wf-history");
      row.append(this.runOpener(run.id, run.name, folderName(run.project)));
      row.append(twoLines(when(run.started), `${startedByText(run.started_by)} · ${lasted(run)}`));
      const stopped = run.ended.end === "stopped";
      row.append(element("div", stopped ? "wf-quiet" : "", endText(run.ended)));
      const gave = stopped ? `stopped at ${stage(run).done} of ${run.nodes.length}` : gaveText(run);
      const cell = element("div", "wf-gave", gave || "—");
      cell.title = run.gave.map((one) => `${one.name}: ${one.value}`).join("\n");
      row.append(cell);
      rows.push(row);
    }
    if (!ended.length) rows.push(element("p", "wf-empty", "No workflow ended in the last 30 days."));
    return rows;
  }

  // The name cell of a row, as a button.
  opener(focus, name, sub, title) {
    const opener = button("wf-open wf-name", "");
    opener.title = title;
    opener.dataset.focus = focus;
    opener.append(...twoLines(name, sub).childNodes);
    return opener;
  }

  // The name of a run, which opens it read only.
  runOpener(id, name, sub) {
    const opener = this.opener(`run:${id}`, name, sub, "see where each node is and what it did");
    opener.addEventListener("click", () => this.showRun(id));
    return opener;
  }

  // The title of a group of rows, how many it has, and a word on them.
  head(title, number, about) {
    const head = element("div", "wf-group-head");
    head.append(element("h2", "", title), element("span", "wf-number", String(number)));
    if (about) head.append(element("span", "page-grow"), element("span", "wf-small", about));
    return head;
  }

  // « stop », then « really stop? » for 4 s: a run stopped does not come back.
  stopButton(id) {
    const cell = element("div", "wf-end");
    const asking = this.stopping === id;
    const stop = button(asking ? "page-button wf-stop asking" : "page-button wf-stop", asking ? "really stop?" : "stop");
    stop.dataset.focus = `stop:${id}`;
    stop.addEventListener("click", async () => {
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
    cell.append(stop);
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
