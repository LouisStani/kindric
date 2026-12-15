// kindric's window « a session wants to add » (decisions 700, 722, 726, 729): a session called the
// `add` tool of kindric's MCP server. The user picks where it goes and has it reviewed, as in the
// marketplace, or refuses; the session waits for what became of it. One request at a time, the
// oldest first.

import { addedNote, facts, firstChoice, ordered, outcomeOf, receives, reviewSteps, whoLine } from "./addition-board.js";
import { addedAsInstalled, choiceNote, findingText, matchingChoices, needsSignIn, patternLines, placeName, projectChoices, reviewAccounts, reviewOn } from "./marketplace-board.js";

const { invoke } = window.__TAURI__.core;

// The window opens by itself, maybe while the user types in a session: an Enter meant for the
// session must not add anything.
const ENTER_AFTER_MS = 800;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, key, main) {
  const node = element("button", main ? "add-button add-main" : "add-button", text);
  node.type = "button";
  node.append(element("span", "add-key", key));
  return node;
}

export class AdditionWindow {
  // `context()`: the names of the accounts and the sessions of the window.
  constructor(dialog, { context }) {
    this.dialog = dialog;
    this.context = context;
    // The request shown: its places, the one picked, the search, the account of the review, and
    // how far it went (« choose », « running », « signin » and « signing » for a server that wants
    // an account, « done »).
    this.current = null;
    // Requests already answered whose files are not gone yet: not shown again.
    this.answered = new Set();
    document.addEventListener("keydown", (event) => this.dialog.open && this.onKey(event));
    dialog.addEventListener("cancel", (event) => event.preventDefault());
  }

  // The requests waiting, read every second: shows the oldest, and closes the one its session no
  // longer waits for (cancelled, or the session ended) while nothing was done with it yet.
  async setRequests(requests) {
    const ids = new Set(requests.map((request) => request.id));
    for (const id of this.answered) if (!ids.has(id)) this.answered.delete(id);
    if (this.current?.stage === "choose" && !ids.has(this.current.request.id)) this.close();
    if (this.current || this.opening) return;
    const next = requests.find((request) => !this.answered.has(request.id));
    if (next) await this.open(next);
  }

  async open(request) {
    this.opening = true;
    try {
      const names = this.context().accounts;
      const [projects, groups, installed, added, usages, accounts] = await Promise.all([
        invoke("projects_overview").catch(() => []),
        invoke("groups_overview").catch(() => []),
        invoke("marketplace_installed").catch(() => []),
        invoke("registry_added").catch(() => []),
        invoke("account_usage", { accounts: names }).catch(() => []),
        invoke("account_agents", { names }).catch(() => names.map((name) => ({ name, agent: "claude-code" }))),
      ]);
      const server = request.kind === "server";
      const slug = server ? request.entry.name : request.entry.slug;
      const choices = projectChoices(projects, { installed: server ? addedAsInstalled(added) : installed, slug, sessions: this.context().sessions, global: true });
      const closed = groups.filter((group) => group.closed).flatMap((group) => group.members.map((member) => member.name));
      const open = ordered(
        choices.filter((choice) => !choice.holds && (choice.global || choice.folders.length) && receives(choice, request.account, closed)),
        request.cwd,
      );
      this.current = { request, choices: open, held: choices.filter((choice) => choice.holds), picked: firstChoice(open, request.cwd), query: "", account: reviewAccounts(accounts, usages, closed).pick, usages, stage: "choose" };
      this.openedAt = Date.now();
      this.render();
      if (!this.dialog.open) this.dialog.showModal();
    } finally {
      this.opening = false;
    }
  }

  close() {
    this.current = null;
    if (this.dialog.open) this.dialog.close();
  }

  shown() {
    const { choices, query } = this.current;
    return matchingChoices(choices, query);
  }

  render() {
    const { request, stage } = this.current;
    const box = element("div", "add-box");
    const who = element("p", "add-who");
    const dot = element("span", `add-dot${stage === "done" ? (this.current.outcome?.kind === "added" ? " add-dot-done" : " add-dot-error") : ""}`);
    who.append(dot, element("span", "", whoLine(request, this.context().sessions)));
    box.append(who);
    if (stage === "choose") box.append(...this.choosing());
    if (stage === "running") box.append(...this.running());
    if (stage === "signin") box.append(...this.offerSignIn());
    if (stage === "signing") box.append(...this.signing());
    if (stage === "done") box.append(...this.done());
    this.dialog.classList.toggle("add-wide", stage === "choose");
    this.dialog.replaceChildren(box);
    this.dialog.querySelector(".add-focus")?.focus({ preventScroll: true });
  }

  // C: what it is on the left, where it goes on the right.
  choosing() {
    const { request, picked, account, usages, held } = this.current;
    const what = element("div", "add-col");
    what.append(element("p", "add-label", "what"));
    const list = element("dl", "add-facts");
    for (const fact of facts(request)) list.append(element("dt", "", fact.label), element("dd", "", fact.value));
    what.append(list);
    if (request.reason) what.append(element("p", "add-why", request.reason));
    if (held.length) what.append(element("p", "add-review", `already in ${held.map((choice) => placeName(choice.zone)).join(", ")}`));
    const where = element("div", "add-col");
    where.append(element("p", "add-label", "where"));
    const places = element("ol", "add-places");
    places.setAttribute("role", "listbox");
    places.setAttribute("aria-label", "where it goes");
    const shown = this.shown();
    for (const choice of shown) {
      const item = element("li", choice === picked ? "add-place add-picked" : "add-place");
      item.setAttribute("role", "option");
      item.setAttribute("aria-selected", String(choice === picked));
      item.append(element("span", "add-mark", choice === picked ? "●" : ""), element("span", "add-name", placeName(choice.zone)), element("span", "add-detail", choiceNote(choice, { server: request.kind === "server" })));
      item.addEventListener("click", () => {
        this.current.picked = choice;
        this.render();
      });
      places.append(item);
    }
    if (!shown.length) places.append(element("li", "add-place add-idle", "no project matches"));
    const search = element("input", "add-search");
    search.type = "search";
    search.placeholder = "another project…";
    search.spellcheck = false;
    search.autocomplete = "off";
    search.setAttribute("aria-label", "search the projects");
    search.value = this.current.query;
    search.addEventListener("input", () => {
      this.current.query = search.value;
      const found = this.shown();
      if (!found.includes(this.current.picked)) this.current.picked = found[0] ?? null;
      this.render();
      const again = this.dialog.querySelector(".add-search");
      again?.focus();
      again?.setSelectionRange(again.value.length, again.value.length);
    });
    where.append(places, search);
    const columns = element("div", "add-cols");
    columns.append(what, where);
    const review = element("p", "add-review", account ? `Before adding, kindric has it reviewed: ${reviewOn(account, usages)}.` : "No Claude Code account outside a closed group can review it: nothing can be added.");
    const actions = element("div", "add-actions");
    const refuse = button("refuse", "esc");
    refuse.addEventListener("click", () => this.refuse());
    const go = button("review and add", "enter", true);
    go.classList.add("add-focus");
    go.disabled = !picked || !account;
    go.addEventListener("click", () => this.review());
    actions.append(element("span", "add-hint", "↑ ↓ pick · / search"), refuse, go);
    return [element("h2", "add-title", `Add ${request.title}?`), columns, review, actions];
  }

  // D: the review runs; closing the window refuses it for the session.
  running() {
    const { request, picked, account } = this.current;
    const steps = element("ul", "add-steps");
    for (const step of reviewSteps(request, account)) steps.append(element("li", "", step));
    const progress = element("div", "add-progress");
    progress.append(element("i"));
    const actions = element("div", "add-actions");
    const cancel = button("cancel", "esc");
    cancel.classList.add("add-focus");
    cancel.addEventListener("click", () => this.cancelRunning());
    actions.append(element("span", "add-hint", "the session waits for the verdict · a minute or two"), cancel);
    return [element("h2", "add-title", `Adding ${request.title} to ${placeName(picked.zone)}`), steps, progress, actions];
  }

  // E or F: what became of it.
  done() {
    const { request, picked, outcome, result, error, told } = this.current;
    const blocks = [];
    if (outcome.kind === "added") {
      blocks.push(element("h2", "add-title", `${request.title} is in ${placeName(picked.zone)}`));
      const box = element("div", "add-result add-good");
      box.append(element("strong", "", "safe"), element("span", "", addedNote(request, picked.zone, result?.signedIn)));
      blocks.push(box, element("p", "add-review", `This session started before: it gets ${request.title} once restarted.`));
    } else {
      blocks.push(element("h2", "add-title", `${request.title} was not added`));
      const box = element("div", "add-result add-bad");
      box.append(element("strong", "", outcome.kind === "flagged" ? "unsafe" : "failed"), element("span", "", outcome.summary ?? error));
      blocks.push(box);
      for (const finding of result?.verdict?.findings ?? []) blocks.push(element("p", "add-finding", findingText(finding)));
      for (const line of patternLines(result?.patterns)) blocks.push(element("p", "add-finding", `pattern reader: ${line.text}`));
    }
    if (told) blocks.push(element("p", "add-finding", told));
    const actions = element("div", "add-actions");
    const ok = button("ok", "enter", true);
    ok.classList.add("add-focus");
    ok.addEventListener("click", () => this.close());
    actions.append(ok);
    blocks.push(actions);
    return blocks;
  }

  // Tells the session; a session that no longer waits is said in the window.
  async tell(outcome) {
    const { request } = this.current;
    this.answered.add(request.id);
    try {
      await invoke("addition_answer", { session: request.session_id, id: request.id, outcome });
      return null;
    } catch (error) {
      return `the session was not told: ${error}`;
    }
  }

  async refuse() {
    await this.tell({ kind: "refused" });
    this.close();
  }

  async review() {
    const current = this.current;
    if (!current.picked || !current.account) return;
    current.stage = "running";
    current.error = null;
    this.render();
    const { request, picked, account } = current;
    const zone = picked.zone;
    try {
      current.result =
        request.kind === "server"
          ? await invoke("registry_add", { account, zone, name: request.entry.name, version: request.entry.version })
          : await invoke("marketplace_add", { account, zone, id: request.entry.id });
      current.outcome = outcomeOf(current.result, zone);
    } catch (error) {
      current.error = `${error}`;
      current.outcome = { kind: "failed", error: current.error };
    }
    if (current.cancelled) {
      await this.takeBack(current);
      return;
    }
    // A server that wants an account: the session waits while the user signs in, or gives up.
    if (request.kind === "server" && needsSignIn(current.error)) {
      current.stage = "signin";
      if (this.current === current) this.render();
      return;
    }
    current.told = await this.tell(current.outcome);
    current.stage = "done";
    if (this.current === current) this.render();
  }

  // The server wants an account: kindric signs in to it in the browser, then reviews it again.
  offerSignIn() {
    const { request, error } = this.current;
    const box = element("div", "add-result add-bad");
    box.append(element("strong", "", "account"), element("span", "", error));
    const note = element("p", "add-review", `kindric opens its sign-in page in your browser and keeps the sign-in in the keychain of the system, then reads ${request.title} again and has it reviewed. Only Claude Code sessions get it: Codex and OpenCode do not, for now.`);
    const actions = element("div", "add-actions");
    const later = button("not now", "esc");
    later.addEventListener("click", () => this.giveUp());
    const go = button("sign in", "enter", true);
    go.classList.add("add-focus");
    go.addEventListener("click", () => this.signIn());
    actions.append(element("span", "add-hint", "the session waits"), later, go);
    return [element("h2", "add-title", `${request.title} needs an account`), box, note, actions];
  }

  // The browser shows the sign-in page; closing the window refuses it for the session.
  signing() {
    const { request } = this.current;
    const progress = element("div", "add-progress");
    progress.append(element("i"));
    const actions = element("div", "add-actions");
    const cancel = button("cancel", "esc");
    cancel.classList.add("add-focus");
    cancel.addEventListener("click", () => this.cancelRunning());
    actions.append(element("span", "add-hint", "finish on the page your browser opened · kindric waits ten minutes"), cancel);
    return [element("h2", "add-title", `Signing in to ${request.title}`), progress, actions];
  }

  async signIn() {
    const current = this.current;
    const { request, picked } = current;
    current.stage = "signing";
    this.render();
    try {
      await invoke("registry_sign_in", { zone: picked.zone, name: request.entry.name, version: request.entry.version });
    } catch (error) {
      if (current.cancelled) return;
      current.error = `the sign-in did not finish: ${error}`;
      current.outcome = { kind: "failed", error: current.error };
      current.stage = "signin";
      if (this.current === current) this.render();
      return;
    }
    if (current.cancelled) return;
    await this.review();
  }

  // No sign-in: the session hears why it was not added.
  async giveUp() {
    await this.tell(this.current.outcome);
    this.close();
  }

  // The user closed the window during the review: the session hears « refused » now, and what the
  // review adds meanwhile is taken out again.
  async cancelRunning() {
    const current = this.current;
    current.cancelled = true;
    await this.tell({ kind: "refused" });
    this.close();
  }

  async takeBack({ request, picked, result }) {
    if (!result?.installed) return;
    try {
      if (request.kind === "server") await invoke("registry_remove", { zone: picked.zone, name: result.name });
      else await invoke("marketplace_remove", { zone: picked.zone, slug: request.entry.slug });
    } catch {
      // Left in place: the marketplace shows it, and takes it out from there.
    }
  }

  onKey(event) {
    const current = this.current;
    if (!current) return;
    const typing = event.target?.classList?.contains("add-search");
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (typing && current.query) {
        current.query = "";
        this.render();
      } else if (current.stage === "choose") this.refuse();
      else if (current.stage === "running" || current.stage === "signing") this.cancelRunning();
      else if (current.stage === "signin") this.giveUp();
      else this.close();
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      if (current.stage === "choose" && Date.now() - this.openedAt >= ENTER_AFTER_MS) this.review();
      else if (current.stage === "signin") this.signIn();
      else if (current.stage === "done") this.close();
      return;
    }
    if (current.stage !== "choose") return;
    if (event.key === "/" && !typing) {
      event.preventDefault();
      this.dialog.querySelector(".add-search")?.focus();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const shown = this.shown();
      if (!shown.length) return;
      const at = Math.max(shown.indexOf(current.picked), 0);
      current.picked = shown[(at + (event.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length];
      this.render();
      if (typing) this.dialog.querySelector(".add-search")?.focus();
    }
  }
}
