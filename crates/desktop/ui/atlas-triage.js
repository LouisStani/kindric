// Sorting what is wrong in the memory, a note at a time (decision 574): one card in the middle of
// the atlas, the sky dimmed behind it. The card says what is wrong with the note, shows the lines
// in question cut around the wrong part, advises what repairs it and offers a key per action.
// Once something is done, the card that takes its place opens; filters at the top keep one kind.

import {
  KIND_SHORT,
  triageCards,
  cardsOfKind,
  kindCounts,
  nextCard,
  cardProblems,
  cardActions,
  mainAction,
  excerptOf,
  noteLines,
  linkTarget,
  fixAllPrompt,
} from "./atlas-scene.js";

const { invoke } = window.__TAURI__.core;

const KEYS = { archive: "P", dismiss: "N", relink: "R", unlink: "U" };
const NAMES = { archive: "put away", relink: "pick the right note", unlink: "remove the link", dismiss: "not a problem" };
// How many characters of a line a card shows around what is wrong in it.
const EXCERPT_CHARS = 84;

function element(tag, className, text) {
  const made = document.createElement(tag);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
}

function keyCap(key) {
  return element("kbd", "", key);
}

export class Triage {
  // `atlas`: the window it sorts for, which reads the problems (`findings`, `loadHealth`), aims the
  // camera (`aimAt`), opens the whole note (`openProblem`), says what was done (`say`) and starts
  // the session that fixes them all (`onDelegate`).
  constructor(root, atlas) {
    this.root = root;
    this.atlas = atlas;
    this.path = null;
    this.kind = null;
    // Opened from a card, the whole note: Escape comes back to the card.
    this.paused = false;
    this.busy = false;
    this.choices = null;
    // Asking whether one session should fix them all (decision 596).
    this.asking = false;
  }

  get shown() {
    return !this.root.hidden || this.paused;
  }

  cards() {
    return cardsOfKind(triageCards(this.atlas.findings), this.kind);
  }

  // From the list: the card of `path`, or the first one.
  start(path = null) {
    const cards = triageCards(this.atlas.findings);
    if (cards.length === 0) return;
    this.kind = null;
    this.path = cards.some((card) => card.path === path) ? path : cards[0].path;
    this.paused = false;
    // The atlas may have been opened again on the question or the choices: none is left over.
    this.asking = false;
    this.choices = null;
    this.atlas.enterTriage();
    this.root.hidden = false;
    this.show();
  }

  close() {
    this.root.hidden = true;
    this.paused = false;
    this.choices = null;
    this.asking = false;
    this.atlas.leaveTriage();
  }

  // The whole note, read at its line; Escape comes back to the card.
  readWhole() {
    const card = this.cards().find((each) => each.path === this.path);
    if (!card) return;
    this.paused = true;
    this.root.hidden = true;
    this.atlas.openProblem(card.findings.find((finding) => finding.line) ?? card.findings[0]);
    // The card had the focus: the atlas takes it back, or Escape would not reach it.
    this.atlas.dialog.focus();
  }

  resume() {
    this.paused = false;
    const cards = this.cards();
    if (!cards.some((card) => card.path === this.path)) this.path = cards[0]?.path ?? null;
    this.atlas.reader.hidden = true;
    this.atlas.say("");
    this.root.hidden = false;
    this.show();
  }

  step(by) {
    const cards = this.cards();
    if (cards.length === 0) return;
    const at = cards.findIndex((card) => card.path === this.path);
    this.path = cards[(at + by + cards.length) % cards.length].path;
    this.choices = null;
    this.show();
  }

  filter(kind) {
    this.kind = kind;
    const cards = this.cards();
    if (!cards.some((card) => card.path === this.path)) this.path = cards[0]?.path ?? null;
    this.choices = null;
    this.show();
  }

  // ----- Drawing the card -----

  show() {
    const cards = this.cards();
    const at = cards.findIndex((card) => card.path === this.path);
    const card = cards[at];
    if (!card) {
      this.close();
      return;
    }
    this.atlas.aimAt(card.path);
    if (this.asking) {
      this.root.replaceChildren(this.top(at, cards.length), this.question());
      this.root.querySelector(".atlas-triage-actions button")?.focus();
      return;
    }
    this.root.replaceChildren(this.top(at, cards.length), this.stack(card, cards.length - at - 1));
    // The keys reach the atlas only from inside it: the focus goes to the advised action.
    this.root.querySelector(".atlas-triage-actions button")?.focus();
    this.loadLines(card);
  }

  top(at, count) {
    const top = element("header", "atlas-triage-top");
    const where = element("p", "atlas-triage-where");
    where.append(element("strong", "", "triage"), element("span", "", `note ${at + 1} of ${count} · ${this.atlas.findings.length} problems`));
    const all = element("button", "atlas-triage-all");
    all.type = "button";
    all.append("fix them all with Claude", keyCap("A"));
    all.addEventListener("click", () => this.ask());
    const sky = element("span", "atlas-triage-sky");
    sky.append(keyCap("esc"), " back to the sky");
    where.append(all, sky);
    const progress = element("div", "atlas-triage-progress");
    const done = element("i");
    done.style.width = `${((at + 1) / Math.max(1, count)) * 100}%`;
    progress.append(done);
    const kinds = element("nav", "atlas-triage-kinds");
    kinds.setAttribute("aria-label", "kinds of problem");
    const chip = (kind, label, number, level) => {
      const button = element("button", `atlas-triage-kind${this.kind === kind ? " on" : ""}${level === "broken" ? " broken" : ""}`);
      button.type = "button";
      button.append(label, element("span", "", `${number}`));
      button.addEventListener("click", () => this.filter(kind));
      return button;
    };
    kinds.append(chip(null, "all", this.atlas.findings.length, null));
    for (const { kind, count: number, level } of kindCounts(this.atlas.findings)) kinds.append(chip(kind, KIND_SHORT[kind] ?? kind, number, level));
    top.append(where, progress, kinds);
    return top;
  }

  stack(card, after) {
    const stack = element("div", "atlas-triage-stack");
    if (after > 1) stack.append(element("div", "atlas-triage-ghost far"));
    if (after > 0) stack.append(element("div", "atlas-triage-ghost"));
    const article = element("article", `atlas-triage-card atlas-triage-${card.level}`);
    const note = this.atlas.noteOf(card.path);
    const eyebrow = element("p", "atlas-triage-eyebrow");
    const folders = card.path.replace(/^projets\//, "").split("/").slice(0, -1);
    eyebrow.append(element("span", "", folders.join(" · ") || "memory"));
    if (note?.date) eyebrow.append(element("span", "atlas-triage-date", `updated ${note.date}`));
    const title = element("h2", "", card.path.split("/").pop());
    article.append(eyebrow, title);
    if (note?.description && !card.path.endsWith(note.description)) article.append(element("p", "atlas-triage-description", note.description));
    const problems = element("ul", "atlas-triage-problems");
    for (const line of cardProblems(card)) problems.append(element("li", `atlas-triage-problem-${line.level}`, line.text));
    const lines = element("div", "atlas-triage-lines");
    lines.textContent = "reading…";
    article.append(problems, lines, this.advice(card), this.actions(card));
    stack.append(article);
    return stack;
  }

  // The lines in question, cut around what is wrong; none: the first lines of the note.
  async loadLines(card) {
    const box = this.root.querySelector(".atlas-triage-lines");
    let text;
    try {
      text = await invoke("memory_note", { path: card.path });
    } catch (error) {
      box.textContent = `${error}`;
      return;
    }
    if (this.path !== card.path || !box.isConnected) return;
    const marks = new Map();
    for (const finding of card.findings) {
      if (!finding.line) continue;
      if (!marks.has(finding.line)) marks.set(finding.line, []);
      marks.get(finding.line).push(finding.reason);
    }
    const numbers = [...marks.keys()].sort((a, b) => a - b);
    const rows = [];
    let last = null;
    for (const { number, text: line } of noteLines(text, numbers)) {
      if (numbers.length > 0 && last !== null && number > last + 1) rows.push(element("div", "atlas-triage-gap", "⋮"));
      last = number;
      const row = element("div", `atlas-triage-row${marks.has(number) ? " here" : ""}`);
      const excerpt = excerptOf(line, marks.get(number) ?? [], EXCERPT_CHARS);
      const body = element("span", `atlas-triage-text${marks.has(number) && excerpt.whole ? " whole" : ""}`);
      if (excerpt.cutStart) body.append(element("span", "atlas-triage-cut", "… "));
      for (const part of excerpt.parts) body.append(part.marked ? element("mark", "", part.text) : part.text);
      if (excerpt.cutEnd) body.append(element("span", "atlas-triage-cut", " …"));
      row.append(element("span", "atlas-triage-number", `${number}`), body);
      rows.push(row);
    }
    box.replaceChildren(...rows);
    if (rows.length === 0) box.remove();
  }

  advice(card) {
    const { actions, link } = cardActions(card);
    const main = mainAction(actions);
    const advice = element("p", "atlas-triage-advice");
    const count = card.findings.length;
    const said = {
      archive: ["put it away", `. It moves to status/archive/, and ${count > 1 ? `its ${count} problems go` : "its problem goes"} with it.`],
      relink: ["pick the right note", link ? ` for ${link.reason}, or remove the link.` : "."],
      dismiss: ["set it aside", " if it is fine as it is; else « fix them all with Claude » (A) gives it to a session."],
    }[main];
    advice.append("Suggested: ", element("strong", "", said[0]), said[1]);
    return advice;
  }

  actions(card) {
    const row = element("div", "atlas-triage-actions");
    if (this.choices) {
      this.choices.forEach((choice, index) => {
        if (index > 8) return;
        const button = element("button", index === 0 ? "main" : "");
        button.type = "button";
        button.append(`[[${choice}]]`, keyCap(`${index + 1}`));
        button.addEventListener("click", () => this.relinkTo(card, choice));
        row.append(button);
      });
      const back = element("button", "skip");
      back.type = "button";
      back.append("back", keyCap("esc"));
      back.addEventListener("click", () => {
        this.choices = null;
        this.show();
      });
      row.append(back);
      return row;
    }
    const { actions } = cardActions(card);
    const main = mainAction(actions);
    for (const action of [main, ...actions.filter((each) => each !== main)]) {
      const button = element("button", action === main ? "main" : "");
      button.type = "button";
      button.append(NAMES[action], keyCap(KEYS[action]));
      button.addEventListener("click", () => this.act(action, card));
      row.append(button);
    }
    const whole = element("button");
    whole.type = "button";
    whole.append("whole note", keyCap("O"));
    whole.addEventListener("click", () => this.readWhole());
    const skip = element("button", "skip");
    skip.type = "button";
    skip.append("skip", keyCap("→"));
    skip.addEventListener("click", () => this.step(1));
    row.append(whole, skip);
    return row;
  }

  // The problems the session would get: those of the filter, or all of them.
  toFix() {
    return this.kind === null ? this.atlas.findings : this.atlas.findings.filter((finding) => finding.kind === this.kind);
  }

  ask() {
    // Not while an action is under way: its result would land on the question.
    if (this.busy) return;
    this.asking = true;
    this.choices = null;
    this.show();
  }

  // Whether one session should fix them all: what it would get and do, launch or cancel.
  question() {
    const count = this.toFix().length;
    const card = element("article", "atlas-triage-card atlas-triage-question");
    card.append(
      element("h2", "", `Launch a Claude session to fix the ${count} problem${count > 1 ? "s" : ""}?`),
      element("p", "atlas-triage-advice", `It opens in ${this.atlas.memoryRoot} with the list. It puts away the status notes that are over, splits the long notes keeping every fact, repairs or removes the dead links and paths, never changes a decision nor a note of yours, and tells you what it did.`),
    );
    const row = element("div", "atlas-triage-actions");
    const launch = element("button", "main");
    launch.type = "button";
    launch.append("launch", keyCap("⏎"));
    launch.addEventListener("click", () => this.launch());
    const cancel = element("button", "skip");
    cancel.type = "button";
    cancel.append("cancel", keyCap("esc"));
    cancel.addEventListener("click", () => this.cancelAsking());
    row.append(launch, cancel);
    card.append(row);
    const stack = element("div", "atlas-triage-stack");
    stack.append(card);
    return stack;
  }

  cancelAsking() {
    this.asking = false;
    this.show();
  }

  launch() {
    const prompt = fixAllPrompt(this.toFix(), this.atlas.memoryRoot);
    const directory = this.atlas.memoryRoot;
    this.close();
    this.atlas.dialog.close();
    this.atlas.onDelegate({ directory, prompt });
  }

  // ----- Acting -----

  async act(action, card) {
    if (this.busy) return;
    const { actions, link } = cardActions(card);
    if (!actions.includes(action)) return;
    this.busy = true;
    let said;
    try {
      if (action === "dismiss") {
        for (const finding of card.findings) await invoke("memory_dismiss", { key: finding.key });
        said = `set aside: ${card.path.replace(/^projets\//, "")}`;
      } else if (action === "archive") {
        said = `put away: ${await invoke("memory_archive", { path: card.path })}`;
      } else if (action === "unlink") {
        await invoke("memory_fix_link", { path: link.path, line: link.line, target: linkTarget(link), replacement: null });
        said = `link removed: ${linkTarget(link)}`;
      } else if (action === "relink") {
        const choices = await invoke("memory_link_choices", { target: linkTarget(link) });
        if (choices.length === 0) {
          this.atlas.say(`no note is named like ${linkTarget(link)}: remove the link (U) or set it aside (N)`);
          return;
        }
        this.choices = choices;
        const row = this.actions(card);
        this.root.querySelector(".atlas-triage-actions").replaceWith(row);
        row.querySelector("button")?.focus();
        return;
      }
    } catch (error) {
      this.atlas.say(`${error.message ?? error}`);
      return;
    } finally {
      this.busy = false;
    }
    await this.moveOn(card, said);
  }

  async relinkTo(card, choice) {
    const { link } = cardActions(card);
    if (this.busy || !link) return;
    this.busy = true;
    try {
      await invoke("memory_fix_link", { path: link.path, line: link.line, target: linkTarget(link), replacement: choice });
    } catch (error) {
      this.atlas.say(`${error.message ?? error}`);
      return;
    } finally {
      this.busy = false;
    }
    await this.moveOn(card, `link now points to [[${choice}]]`);
  }

  // The problems read again: the same card while it holds one, else the one in its place; a filter
  // emptied gives way to all of them, and nothing left brings the sky back.
  async moveOn(card, said) {
    const before = this.atlas.findings;
    await this.atlas.loadHealth();
    this.choices = null;
    let next = nextCard(before, this.atlas.findings, card.path, this.kind);
    if (!next && this.kind !== null) {
      this.kind = null;
      next = nextCard(before, this.atlas.findings, card.path);
    }
    if (next) {
      this.path = next.path;
      this.show();
    } else {
      this.close();
    }
    this.atlas.say(next ? said : `${said} · nothing left to check`);
  }

  // The keys of the card; false for those it leaves alone.
  onKey(event) {
    const { key } = event;
    if (event.ctrlKey || event.metaKey || event.altKey) return false;
    if (this.asking) {
      if (key === "Escape") this.cancelAsking();
      else if (key === "Enter" && !(this.root.contains(document.activeElement) && document.activeElement.tagName === "BUTTON")) this.launch();
      else return false;
      return true;
    }
    if (key === "Escape") {
      if (this.choices) {
        this.choices = null;
        this.show();
      } else this.close();
      return true;
    }
    if (key === "ArrowRight" || key === "ArrowLeft") {
      this.step(key === "ArrowRight" ? 1 : -1);
      return true;
    }
    const card = this.cards().find((each) => each.path === this.path);
    if (!card) return false;
    if (this.choices && /^[1-9]$/.test(key)) {
      const choice = this.choices[Number(key) - 1];
      if (choice) this.relinkTo(card, choice);
      return true;
    }
    if (key === "Enter") {
      // A button with the focus clicks itself.
      if (this.root.contains(document.activeElement) && document.activeElement.tagName === "BUTTON") return false;
      if (this.choices) {
        if (this.choices[0]) this.relinkTo(card, this.choices[0]);
      } else this.act(mainAction(cardActions(card).actions), card);
      return true;
    }
    const letter = key.toUpperCase();
    if (letter === "A") {
      this.ask();
      return true;
    }
    if (letter === "O") {
      this.readWhole();
      return true;
    }
    const action = Object.keys(KEYS).find((each) => KEYS[each] === letter);
    if (action) {
      this.act(action, card);
      return true;
    }
    return false;
  }
}
