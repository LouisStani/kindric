// The pull request of a session, in its pane in place of the session (decisions 841, 845): what it
// is, its checks, what its reviews ask, its commits. Read only: "open on GitHub" is for the rest.

import { button as control, element } from "./artifact-dom.js";
import { blocksOf } from "./markdown.js";
import { absence, agoText, CHECK_SIGNS, checkName, checksText, counted, headText, reviewHead, reviewsText, settled, threadPlace, tookText } from "./pull-board.js";

const { invoke } = window.__TAURI__.core;

const TICK = 1000;
const COPIED_SHOWN = 1200;

export class PullView {
  // `session` is `{ account, short_id }`, `pulls` what is read of each (pulls.js).
  constructor(session, { pulls, onError }) {
    this.session = session;
    this.pulls = pulls;
    this.onError = onError;
    // What is drawn, to draw again only when it changed: a selection in the text stays.
    this.drawn = null;
    // The texts that change with time: `[node, text()]`.
    this.times = [];
    // The description drawn, and its "show all".
    this.folded = null;

    this.element = element("div", "view pull-view");
    this.head = element("span", "value");
    this.choice = element("select", "pull-choice");
    this.choice.title = "the pull requests of this session";
    this.choice.onchange = () => this.pulls.choose(this.session, this.choice.value);
    this.again = control("view-link", "refresh", "read GitHub again (r)", () => this.pulls.refresh(this.session));
    this.web = control("view-link", "open on GitHub", "open it in the browser (o)", () => this.open(this.pull?.url));
    const bar = element("div", "view-bar");
    bar.append(this.head, this.choice, this.again, this.web);
    this.page = element("div", "pull-page");
    this.page.tabIndex = 0;
    this.page.onkeydown = (event) => this.onKey(event);
    this.element.append(bar, this.page);
    this.draw();
  }

  get pull() {
    const answer = this.pulls.of(this.session)?.answer;
    return answer?.type === "found" ? answer.pull : null;
  }

  show() {
    this.pulls.refresh(this.session);
    this.draw();
    this.fold();
    this.hide();
    this.ticking = setInterval(() => this.tick(), TICK);
  }

  hide() {
    clearInterval(this.ticking);
  }

  focus() {
    this.page.focus();
  }

  onKey(event) {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.key === "r") this.pulls.refresh(this.session);
    else if (event.key === "o" && this.pull) this.open(this.pull.url);
    else return;
    event.preventDefault();
  }

  async open(url) {
    try {
      await invoke("open_page", { url });
    } catch (error) {
      this.onError(`${error}`);
    }
  }

  // What was read last, when it is not what is drawn.
  draw() {
    const entry = this.pulls.of(this.session);
    this.again.disabled = entry?.reading ?? true;
    const shown = JSON.stringify([entry?.answer ?? null, entry?.problem ?? null]);
    if (shown === this.drawn) return;
    this.drawn = shown;
    this.times = [];
    this.folded = null;
    const { pull } = this;
    this.head.textContent = pull ? headText(pull) : "pull request";
    this.head.title = pull?.url ?? "";
    this.web.hidden = !pull;
    this.drawChoice(entry?.answer);
    const body = element("div", "pull-body");
    if (!entry?.answer) body.append(element("p", "pull-note", "reading GitHub…"));
    else if (pull) {
      if (entry.problem) body.append(element("p", "pull-problem", `GitHub could not be read again: ${entry.problem}`));
      body.append(...this.parts(pull));
    } else body.append(...this.nothing(absence(entry.answer)));
    this.page.replaceChildren(body);
    this.fold();
  }

  drawChoice(answer) {
    const others = answer?.type === "found" ? answer.others : [];
    this.choice.hidden = others.length < 2;
    this.choice.replaceChildren(
      ...others.map((link) => {
        const option = element("option", "", `#${link.number}`);
        option.value = link.url;
        return option;
      }),
    );
    if (this.pull) this.choice.value = this.pull.url;
  }

  parts(pull) {
    const facts = element("p", "pull-facts");
    const ago = element("span");
    this.follow(ago, () => `opened ${agoText(pull.opened, Date.now())}`);
    facts.append(
      `${counted(pull.commit_count, "commit")} · ${counted(pull.files, "file")} · `,
      element("span", "change-added", `+${pull.added}`),
      " ",
      element("span", "change-removed", `−${pull.removed}`),
      " · ",
      ago,
    );
    const parts = [element("h1", "pull-title", pull.title), facts];
    if (pull.conflicts && !settled(pull)) parts.push(element("p", "pull-problem", `conflicts with ${pull.base}: GitHub cannot merge it as it is`));
    if (pull.body.trim() !== "") parts.push(this.description(pull.body));
    if (pull.checks.length > 0) parts.push(this.section("checks", checksText(pull.checks), pull.checks.map((check) => this.checkRow(check, pull.checks))));
    const said = [...pull.threads.map((thread) => this.threadRow(thread)), ...pull.reviews.map((review) => this.reviewRow(review))];
    if (said.length > 0) parts.push(this.section("reviews", reviewsText(pull), said));
    parts.push(this.commits(pull));
    return parts;
  }

  section(name, side, rows) {
    const section = element("section", "pull-section");
    section.dataset.part = name;
    const head = element("div", "pull-section-head");
    head.append(element("h2", "", name), element("span", "pull-side", side));
    section.append(head, ...rows);
    return section;
  }

  checkRow(check, checks) {
    const row = check.url ? control(`pull-row check ${check.state}`, undefined, "open its log on GitHub", () => this.open(check.url)) : element("div", `pull-row check ${check.state}`);
    const sign = element("span", "pull-sign", CHECK_SIGNS[check.state]);
    sign.title = check.state;
    const took = element("span", "pull-side");
    this.follow(took, () => tookText(check, Date.now()) || (check.state === "waiting" || check.state === "skipped" ? check.state : ""));
    row.append(sign, element("span", "pull-name", checkName(check, checks)), took);
    return row;
  }

  // What someone wrote: who or where, when, and the text.
  saidRow(head, title, url, at, text, after) {
    const row = element("article", "pull-said");
    const line = element("div", "pull-said-head");
    line.append(control("view-link", head, title, () => this.open(url)));
    if (at) {
      const when = element("span", "pull-side");
      this.follow(when, () => agoText(at, Date.now()));
      line.append(when);
    }
    row.append(line);
    if (text.trim() !== "") row.append(this.written(text));
    if (after) row.append(element("p", "pull-after", after));
    return row;
  }

  threadRow(thread) {
    const answers = thread.replies > 0 ? counted(thread.replies, "answer") : "";
    return this.saidRow(`${threadPlace(thread)} · ${thread.author}`, "open this comment on GitHub", thread.url, thread.at, thread.body, answers);
  }

  reviewRow(review) {
    return this.saidRow(reviewHead(review), "open this review on GitHub", review.url, review.at, review.body, "");
  }

  commits(pull) {
    const rows = pull.commits.map((commit) => {
      const row = element("div", "pull-row");
      const name = element("span", "pull-name", commit.title);
      name.title = commit.title;
      row.append(name, element("span", "pull-side", commit.id.slice(0, 7)));
      return row;
    });
    const before = pull.commit_count - pull.commits.length;
    return this.section("commits", before > 0 ? `${before} before these` : "", rows);
  }

  description(text) {
    const box = element("div", "pull-description");
    const written = this.written(text);
    const more = control("view-link pull-more", "show all", "show the whole description", () => {
      const open = written.classList.toggle("open");
      more.textContent = open ? "show less" : "show all";
    });
    more.hidden = true;
    box.append(written, more);
    this.folded = { written, more };
    return box;
  }

  // "show all" only under a description that is cut: it is measured once in the page.
  fold() {
    if (!this.folded?.written.isConnected || this.folded.written.clientHeight === 0) return;
    const { written, more } = this.folded;
    if (!written.classList.contains("open")) more.hidden = written.scrollHeight <= written.clientHeight + 1;
    written.classList.toggle("cut", !more.hidden);
  }

  written(text) {
    const box = element("div", "written");
    for (const block of blocksOf(text)) {
      if (block.type === "rule") box.append(element("hr"));
      else if (block.type === "code") box.append(element("pre", "", block.text));
      else if (block.type === "list") {
        const list = element("ul");
        for (const { mark, depth, pieces } of block.items) {
          const item = element("li");
          item.style.setProperty("--depth", depth);
          const said = element("span");
          said.append(...this.pieces(pieces));
          item.append(element("span", "written-mark", mark), said);
          list.append(item);
        }
        box.append(list);
      } else {
        const node = element({ heading: "h3", quote: "blockquote", text: "p" }[block.type]);
        node.append(...this.pieces(block.pieces));
        box.append(node);
      }
    }
    return box;
  }

  pieces(pieces) {
    return pieces.map(({ text, code, strong, soft, link }) => {
      const node = link ? control("written-link", text, link, () => this.open(link)) : element(code ? "code" : strong ? "strong" : soft ? "em" : "span", "", text);
      if (strong) node.classList.add("strong");
      return node;
    });
  }

  // Why there is none, and what to run.
  nothing({ text, steps }) {
    const nodes = [element("p", "pull-note", text)];
    for (const { name, command, link } of steps) {
      const row = element("div", "pull-row");
      row.append(element("span", "pull-side", name), element("code", "pull-name", command ?? link));
      if (link) row.append(control("view-link", "open", "open it in the browser", () => this.open(link)));
      else {
        const copy = control("view-link", "copy", "copy this command", () => this.copy(command, copy));
        row.append(copy);
      }
      nodes.push(row);
    }
    if (steps.length > 0) nodes.push(element("p", "pull-note", "Then refresh."));
    return nodes;
  }

  async copy(text, button) {
    try {
      await navigator.clipboard.writeText(text);
    } catch (error) {
      this.onError(`cannot copy: ${error}`);
      return;
    }
    button.textContent = "copied";
    clearTimeout(this.copied);
    this.copied = setTimeout(() => (button.textContent = "copy"), COPIED_SHOWN);
  }

  follow(node, text) {
    node.textContent = text();
    this.times.push([node, text]);
  }

  tick() {
    for (const [node, text] of this.times) {
      const now = text();
      if (node.textContent !== now) node.textContent = now;
    }
  }

  // Kept with its session: where it was read comes back with it.
  get stays() {
    return true;
  }

  // No terminal here: the theme reaches it through the pane's variables.
  paint() {}

  dispose() {
    this.hide();
    clearTimeout(this.copied);
    this.element.remove();
  }
}
