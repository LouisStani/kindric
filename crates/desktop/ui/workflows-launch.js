// The launch window (screen 3 of the mockups, decisions 798-6 and 796-6): the project, one account
// for the whole run, the inputs the Start declares, and, folded, another account for an agent node.
// It covers the Workflows page, whose other parts it makes inert while it is open. A blueprint
// with problems is shown with them and cannot be launched; a refused launch says why under the
// fields. What it sends comes from workflows-launch-form.js.

import { agentNodes, blueprintChoice, changedCount, firstProject, inputsOf, request, summary } from "./workflows-launch-form.js";
import { choice, element, field, input } from "./workflows-editor.js";

const { invoke } = window.__TAURI__.core;

export class WorkflowLaunch {
  // `page`: { context() → { accounts, project, labels(accounts) → Map }, launched(id, name) }.
  constructor(root, page) {
    this.root = root;
    this.page = page;
    this.title = root.querySelector(".wf-launch-title");
    this.sub = root.querySelector(".wf-launch-sub");
    this.body = root.querySelector(".wf-launch-body");
    this.problems = root.querySelector(".wf-launch-problems");
    this.go = root.querySelector(".wf-launch-go");
    this.cancel = root.querySelector(".wf-launch-cancel");
    this.go.addEventListener("click", () => this.launch());
    this.cancel.addEventListener("click", () => this.close());
    root.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || event.target.tagName === "SELECT" || event.target.tagName === "SUMMARY" || event.target.tagName === "BUTTON") return;
      event.preventDefault();
      this.launch();
    });
    this.checked = null;
    this.sending = false;
  }

  isOpen() {
    return !this.root.hidden;
  }

  // Opens the window for `checked` ({ blueprint, problems }).
  async open(checked) {
    this.opener = document.activeElement;
    this.checked = checked;
    this.chosen = {};
    this.values = {};
    this.account = "";
    const { blueprint, problems } = checked;
    this.title.textContent = `Launch « ${blueprint.name} »`;
    this.sub.textContent = summary(blueprint);
    const titles = new Map((blueprint.nodes ?? []).map((node) => [node.id, node.title || node.id]));
    this.showProblems(problems.map((problem) => (problem.node ? `${titles.get(problem.node) ?? problem.node}: ${problem.message}` : problem.message)), "It cannot be launched until these are fixed in the editor:");
    this.go.disabled = problems.length > 0;
    this.setInert(true);
    this.root.hidden = false;
    const context = this.page.context();
    const accounts = context.accounts ?? [];
    const [projects, labels] = await Promise.all([
      invoke("projects_overview").catch(() => []),
      context.labels ? context.labels(accounts).catch(() => new Map()) : new Map(),
    ]);
    if (this.checked !== checked) return;
    const folders = [...new Set(projects.flatMap((project) => project.folders ?? []))].sort();
    this.project = firstProject(folders, context.project);
    this.draw(folders, accounts, labels);
    (this.body.querySelector("input") ?? this.go).focus();
  }

  // Closes the window; the focus goes back to what opened it, or to the button drawn in its
  // place since (the rows of the page are drawn anew every 2 s).
  close() {
    this.root.hidden = true;
    this.checked = null;
    this.setInert(false);
    const key = this.opener?.dataset?.focus;
    const back = this.opener?.isConnected ? this.opener : key ? this.root.parentElement.querySelector(`[data-focus="${CSS.escape(key)}"]`) : null;
    back?.focus();
    this.opener = null;
  }

  // The page under the window takes neither the focus nor the clicks while it is open.
  setInert(inert) {
    for (const child of this.root.parentElement.children) {
      if (child !== this.root) child.inert = inert;
    }
  }

  draw(folders, accounts, labels) {
    const { blueprint } = this.checked;
    const project = input(this.project, (value) => {
      this.project = value.trim();
    }, { code: true, placeholder: "the project's folder" });
    const listId = "wf-launch-projects";
    const list = element("datalist");
    list.id = listId;
    list.append(...folders.map((folder) => new Option(folder, folder)));
    project.setAttribute("list", listId);
    const accountChoices = [["", "the project's account"], ...accounts.map((name) => [name, labels.get(name) ?? name])];
    const two = element("div", "wf-two");
    two.append(
      field("Project", project, list),
      field("Account", choice(accountChoices, this.account, (value) => {
        this.account = value;
      })),
    );
    const parts = [two];
    const inputs = inputsOf(blueprint);
    if (inputs.length) {
      parts.push(element("div", "wf-lbl", "Inputs (from Start)"));
      for (const declared of inputs) {
        const row = element("label", "wf-launch-row");
        const name = element("div");
        name.append(element("code", "", declared.name));
        if (declared.description) name.append(element("div", "wf-sub muted", declared.description));
        row.append(name, input("", (value) => {
          this.values[declared.name] = value;
        }, { code: true }));
        parts.push(row);
      }
    } else {
      parts.push(element("p", "muted wf-launch-none", "It takes no input."));
    }
    const agents = agentNodes(blueprint);
    if (agents.length) {
      const fold = element("details", "wf-launch-nodes");
      const head = element("summary", "wf-lbl");
      const count = element("span", "wf-launch-changed");
      const recount = () => {
        const changed = changedCount(blueprint, this.chosen);
        count.textContent = changed ? ` · ${changed} changed` : "";
      };
      head.append("Accounts per node", count);
      fold.append(head);
      for (const node of agents) {
        const row = element("div", "wf-launch-row");
        const name = element("div");
        name.append(element("span", "wf-launch-agent", "agent "), node.title, element("span", "muted", ` · ${node.agent}`));
        const choices = [["", blueprintChoice(node)], ...accounts.filter((name) => name !== node.account).map((name) => [name, name])];
        const pick = choice(choices, "", (value) => {
          this.chosen[node.id] = value;
          pick.classList.toggle("changed", Boolean(value));
          recount();
        });
        row.append(name, pick);
        fold.append(row);
      }
      parts.push(fold);
    }
    parts.push(element("p", "wf-launch-hint muted", "In a git repository it runs in its own worktree, on its own branch; elsewhere in the folder itself. Nothing waits for you: agents get no questions, and may do anything inside that folder and nothing outside it."));
    this.body.replaceChildren(...parts);
  }

  showProblems(lines, lead) {
    this.problems.replaceChildren();
    this.problems.hidden = lines.length === 0;
    if (!lines.length) return;
    if (lead) this.problems.append(element("div", "", lead));
    const list = element("ul");
    for (const line of lines) list.append(element("li", "", line));
    this.problems.append(list);
  }

  async launch() {
    if (!this.checked || this.go.disabled || this.sending) return;
    const { blueprint } = this.checked;
    if (!this.project) {
      this.showProblems(["Give the project's folder the run works in."]);
      return;
    }
    this.sending = true;
    this.go.disabled = true;
    try {
      const id = await invoke("workflow_launch", { launch: request(blueprint, this.project, this.account, this.chosen, this.values) });
      this.close();
      this.page.launched(id, blueprint.name);
    } catch (error) {
      this.showProblems([String(error)]);
    } finally {
      this.sending = false;
      if (this.checked) this.go.disabled = false;
    }
  }
}
