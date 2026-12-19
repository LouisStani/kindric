// The tabs and panes on the right. Rust owns them (tabs.rs, layout.rs): every change is a
// command, and this module only draws what it gets back.

import { icon } from "./icons.js";
import { mark, note, traced } from "./trace.js";
import { ScreenPhotos, fits } from "./photos.js";
import { dotSign } from "./chips.js";
import { needText } from "./sidebar.js";
import { FilesView } from "./files-view.js";
import { ShellView } from "./shell-view.js";
import { ArtifactsView } from "./artifacts-view.js";
import { PullView } from "./pull-view.js";
import { SessionViews, followScroll, moved } from "./session-views.js";

const { invoke } = window.__TAURI__.core;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

// A dot and how many sessions are in that state, at the right of a project.
function tabFigure(className, state, sign, count) {
  const figure = element("span", className);
  figure.classList.add(state);
  figure.append(element("span", "dot", sign), `${count}`);
  return figure;
}

// Sets a text only when it changes: a write, even of the same text, makes the page lay out again.
function setText(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

// What a tab's page is built from: its panes and splits, not the sessions shown in them.
function shapeOf(node) {
  return node.kind === "leaf" ? node.id : [node.direction, node.ratio, shapeOf(node.first), shapeOf(node.second)];
}

// A file path as a terminal pastes it on a drop: a `\` before any character that is not a letter,
// a digit or plainly safe, `\` of Windows paths included. Claude Code takes the escapes out again,
// and attaches the file as an image when its name ends like one.
export function escapedPath(path) {
  return path.replace(/[^\p{L}\p{N}._/~+\-:@,=]/gu, (character) => `\\${character}`);
}

export function sameSession(key, session) {
  return key !== null && key.account === session.account && key.short_id === session.short_id;
}

// The terminal colors come from the art direction in style.css, so a theme changes them too;
// `colors`, a theme of its own, comes first.
export function terminalTheme(colors = null) {
  const style = getComputedStyle(document.documentElement);
  const variable = (name) => colors?.[name] ?? style.getPropertyValue(`--${name}`).trim();
  return {
    background: variable("terminal"),
    foreground: variable("terminal-text"),
    cursor: variable("waiting"),
    cursorAccent: variable("terminal"),
    selectionBackground: variable("selection"),
  };
}

export function terminalOptions() {
  const font = getComputedStyle(document.documentElement).getPropertyValue("--font").trim();
  // `unicode`, which sets the width table (loadUnicode11), is a proposed API in xterm 6.
  return { fontFamily: font, fontSize: 13, allowProposedApi: true, theme: terminalTheme() };
}

const IMAGE_TYPES = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp" };

export function imageType(path) {
  return IMAGE_TYPES[path.split(".").pop().toLowerCase()] ?? "";
}

function fileName(path) {
  return path.split(/[\\/]/).pop();
}

// Emojis take two cells, as Claude Code counts them when it lines up its tables; xterm's own
// table (Unicode 6) gives them one.
export function loadUnicode11(terminal) {
  terminal.loadAddon(new Unicode11Addon.Unicode11Addon());
  terminal.unicode.activeVersion = "11";
}

export function loadWebgl(terminal) {
  try {
    const webgl = new WebglAddon.WebglAddon();
    webgl.onContextLoss(() => {
      mark("webgl context lost", performance.now());
      webgl.dispose();
    });
    terminal.loadAddon(webgl);
  } catch (error) {
    mark("webgl unavailable", performance.now());
    console.warn("WebGL unavailable, using the DOM renderer:", error);
  }
}

const NO_VIEWS = new Map();

// One pane: a terminal kept across renders, and the session attached in it. `current.output`
// tells its bytes apart from those of the session shown before, `current.generation` its end.
class PaneView {
  constructor(id, keyFilter, { makeView, viewsOf }) {
    this.id = id;
    // `makeView(name, session)`: the terminal, the files, the artifacts or the pull request of
    // a session, shown in place of it. `viewsOf(session)`: those it has, and which is open (session-views.js).
    this.makeView = makeView;
    this.viewsOf = viewsOf;
    // Those of the session this pane shows, null without one.
    this.held = null;
    // The session being opened here, until Rust has placed it.
    this.coming = null;
    this.current = null;
    // The session the head names, or null.
    this.shown = null;
    // A session can end before `open_session` has returned its generation.
    this.lastEnded = null;
    this.used = false;
    // Between opening a session and its first output: the pane says so instead of staying blank.
    this.waiting = false;
    // Meanwhile the terminal shows the last screen seen of the session, dimmed (`showPhoto`).
    this.stale = false;
    // The colors of the theme of its session's project, null for the window's (`paint`).
    this.colors = null;
    this.painted = "";
    this.element = element("div", "pane");
    this.element.dataset.view = this.viewName;
    this.title = element("span", "head-title");
    this.account = element("span", "head-account");
    this.done = element("span", "head-done", "✓ done");
    this.progress = element("span", "head-progress");
    this.changed = element("span", "head-changed");
    this.away = element("span", "head-away");
    const head = element("div", "pane-head");
    this.project = element("span", "prompt");
    head.append(this.project, this.title, this.account, this.progress, this.changed, this.away, this.done);
    this.screen = element("div", "screen");
    // Over the top of the terminal, which keeps its size: Claude Code does not draw again.
    this.gallery = element("div", "pane-images");
    this.gallery.hidden = true;
    this.screen.append(this.gallery);
    this.shownImages = "";
    this.imageUrls = [];
    this.placeholder = element("p", "placeholder", "select a session");
    this.element.append(head, this.screen, this.placeholder);
    this.terminal = new Terminal(terminalOptions());
    loadUnicode11(this.terminal);
    this.serializer = new SerializeAddon.SerializeAddon();
    this.terminal.loadAddon(this.serializer);
    this.fit = new FitAddon.FitAddon();
    this.terminal.loadAddon(this.fit);
    this.terminal.attachCustomKeyEventHandler(keyFilter);
    this.terminal.onData((data) => this.forward("write_input", { data }));
    this.terminal.onResize(({ cols, rows }) => {
      note(`pane ${this.id} terminal now ${cols}x${rows}, ${this.current && !this.current.ended ? "sent" : "not sent: no session"}`);
      this.forward("resize_pane", { columns: cols, rows });
    });
    // The last size measured, so the trace notes changes only.
    this.measured = "";
    this.observer = new ResizeObserver(() => {
      this.fit.fit();
      this.noteMeasure();
    });
    this.opened = false;
  }

  // xterm measures its cells when opened: only once the pane is in the page.
  openOnce() {
    if (this.opened) return;
    this.opened = true;
    this.terminal.open(this.screen);
    loadWebgl(this.terminal);
    this.observer.observe(this.screen);
    this.fit.fit();
    this.noteMeasure();
  }

  // In the trace: the screen's size in pixels and the terminal's in cells, when either changes.
  noteMeasure() {
    const measured = `${this.screen.clientWidth}x${this.screen.clientHeight}px, terminal ${this.terminal.cols}x${this.terminal.rows}`;
    if (measured === this.measured) return;
    this.measured = measured;
    note(`pane ${this.id} measures ${measured}`);
  }

  // The head names the session shown and its project, says how many files it changed in its repositories, until
  // when the user is away from it, and when it finished a turn not looked at yet.
  label(key, project, title, finished, progress, changed, away) {
    // The session before is still named while the next one opens: its views are gone already.
    if (this.coming === null || sameSession(this.coming, key)) this.holdViews(key);
    this.shown = key;
    setText(this.project, key === null ? "" : `${project} /`);
    setText(this.title, key === null ? "empty" : title);
    setText(this.account, key === null ? "" : `· ${key.account}`);
    setText(this.progress, key === null || !progress ? "" : `· ${progress}`);
    this.progress.title = progress || "";
    setText(this.changed, key === null || !changed ? "" : `· ${changed} ${changed === 1 ? "file" : "files"}`);
    setText(this.away, key === null || !away ? "" : `· ${away}`);
    this.done.hidden = !finished;
    this.element.classList.toggle("finished", finished);
  }

  // A session of a project with a theme of its own shows in its colors: the theme's variables on
  // the pane, its terminal too. Null gives the pane those of the window.
  paint(colors) {
    const painted = colors === null ? "" : JSON.stringify(colors);
    if (painted === this.painted) return;
    this.painted = painted;
    for (const name of Object.keys(this.colors ?? {})) this.element.style.removeProperty(`--${name}`);
    this.colors = colors;
    for (const [name, value] of Object.entries(colors ?? {})) this.element.style.setProperty(`--${name}`, value);
    this.retheme();
  }

  // The terminals are drawn by xterm: no variable of the page reaches them.
  retheme() {
    this.terminal.options.theme = terminalTheme(this.colors);
    for (const view of this.views.values()) view.paint(this.colors);
  }

  get views() {
    return this.held?.views ?? NO_VIEWS;
  }

  // What the pane shows of its session: "session", "terminal", "files", "artifacts" or "pull".
  get viewName() {
    return this.held?.name ?? "session";
  }

  // The views of the session `key` take the place of those of the session before, on the one it was
  // left on.
  holdViews(key) {
    const next = key === null ? null : this.viewsOf(key);
    if (next === this.held) return;
    this.letGoViews();
    this.held = next;
    if (next === null) return;
    for (const view of next.views.values()) this.element.append(view.element);
    this.showView(next.name);
  }

  // Another session comes, or the pane closes. The shell goes on in Rust, its terminal is made
  // again when it shows; the files and the artifacts stay with their session.
  letGoViews() {
    if (this.held === null) return;
    const { views } = this.held;
    for (const [name, view] of views) {
      // The session moved to another pane, which has them already.
      if (view.element.parentNode !== this.element) continue;
      if (view.stays) {
        view.hide?.();
        view.element.remove();
      } else {
        view.dispose();
        views.delete(name);
      }
    }
    this.held = null;
    this.element.dataset.view = "session";
    this.redraw();
  }

  redraw() {
    if (this.opened) this.terminal.refresh(0, this.terminal.rows - 1);
  }

  // Shows the session, its terminal, its files, its artifacts or its pull request. The session
  // keeps running under them, and its terminal keeps its size.
  showView(name) {
    if (this.held === null) return;
    const before = this.element.dataset.view;
    this.held.name = name;
    this.element.dataset.view = name;
    if (before !== name) this.views.get(before)?.hide?.();
    for (const [other, { element }] of this.views) element.hidden = other !== name;
    if (name === "session") {
      if (before !== "session") this.redraw();
      return;
    }
    let view = this.views.get(name);
    if (!view) {
      view = this.makeView(name, this.held.session);
      view.restoreScroll = followScroll(view.element);
      this.views.set(name, view);
      this.element.append(view.element);
    }
    view.paint(this.colors);
    view.restoreScroll();
    view.show();
  }

  // `stampOf(name)` changes when what that view shows may have: the one open is read again, the
  // others are when they show.
  follow(stampOf) {
    const { held, viewName } = this;
    if (held === null || viewName === "session") return;
    if (moved(held, viewName, stampOf(viewName))) held.views.get(viewName).show();
  }

  // What shows in place of the session, or null.
  openView() {
    return this.viewName === "session" ? null : (this.views.get(this.viewName)?.element ?? null);
  }

  // The terminal the keys go to, the session's or the user's own; null over the other views.
  typed() {
    if (this.viewName === "session") return this.terminal;
    return this.viewName === "terminal" ? this.views.get("terminal").terminal : null;
  }

  focus() {
    if (this.viewName === "session") this.terminal.focus();
    // The files have a field and a tree: the one that has the keys keeps them.
    else if (!this.views.get(this.viewName).element.contains(document.activeElement)) this.views.get(this.viewName).focus();
  }

  // The images the session's last turn proposed; none hides the band.
  async showImages(paths) {
    const shown = paths.join("\n");
    if (shown === this.shownImages) return;
    this.shownImages = shown;
    for (const url of this.imageUrls) URL.revokeObjectURL(url);
    this.imageUrls = [];
    this.gallery.replaceChildren();
    this.gallery.hidden = paths.length === 0;
    const loaded = await Promise.all(
      paths.map((path) =>
        invoke("image_bytes", { path }).then(
          (bytes) => ({ path, bytes }),
          (error) => ({ path, error: `${error}` }),
        ),
      ),
    );
    // Another list came while these were read.
    if (this.shownImages !== shown) return;
    for (const { path, bytes, error } of loaded) {
      if (error !== undefined) {
        this.gallery.append(element("p", "image-error", error));
        continue;
      }
      const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: imageType(path) }));
      this.imageUrls.push(url);
      const image = element("img");
      image.src = url;
      image.alt = fileName(path);
      image.title = path;
      this.gallery.append(image);
    }
  }

  forward(command, args) {
    if (!this.current || this.current.ended) return;
    invoke(command, { pane: this.id, ...args }).catch((error) => console.error(error));
  }

  // Sends `text` to the session as if the user typed it, then Enter. Pasted, so that the program
  // reads it as one block; Enter apart, so that it sends the message instead of adding a line.
  say(text) {
    if (!this.current || this.current.ended) return false;
    this.terminal.paste(text);
    setTimeout(() => this.forward("write_input", { data: "\r" }), 300);
    return true;
  }

  connecting(title) {
    this.waiting = true;
    setText(this.placeholder, `connecting to ${title}…`);
    this.placeholder.hidden = false;
  }

  // The screen of the session shown, to show while it attaches again; null when the terminal shows
  // no live session (nothing yet, a photo, its end). The modes stay out: they change what keys send.
  photo() {
    if (!this.opened || !this.current || this.current.ended || this.waiting) return null;
    return { text: this.serializer.serialize({ scrollback: 0, excludeModes: true }), columns: this.terminal.cols };
  }

  // Until the session draws, instead of "connecting to".
  showPhoto(photo) {
    this.waiting = true;
    this.stale = true;
    this.terminal.write(photo.text);
    this.element.classList.add("stale");
    this.placeholder.hidden = true;
  }

  connected() {
    if (!this.waiting) return;
    this.waiting = false;
    if (this.stale) {
      this.stale = false;
      this.element.classList.remove("stale");
      // Through the queue of writes (ESC c resets the terminal): after the photo, even one that
      // was not drawn yet.
      this.terminal.write("\x1bc");
    }
    this.placeholder.hidden = true;
    setText(this.placeholder, "select a session");
  }

  showEnd() {
    this.connected();
    this.current.ended = true;
    this.terminal.write("\r\n\x1b[2m[session closed]\x1b[0m\r\n");
  }

  dispose() {
    for (const url of this.imageUrls) URL.revokeObjectURL(url);
    this.observer.disconnect();
    this.letGoViews();
    this.terminal.dispose();
  }
}

function leaves(node, found = []) {
  if (node.kind === "leaf") found.push(node);
  else {
    leaves(node.first, found);
    leaves(node.second, found);
  }
  return found;
}

export class Panes {
  // `overview` is the page shown instead of the tabs at number 0, opened by the button drawn in
  // `overviewTab`; `needsOf()` how many sessions need the user there.
  constructor(container, bar, overview, { overviewTab, outbox, keyFilter, onChange, onError, titleOf, isFinished, markOf, needsOf, countsOf, onTabChosen, progressOf, changedOf, awayOf, onChangedClick, imagesOf, colorsOf, startedInOf, stampOf, sessionIdOf, onProjectArtifacts, pulls, onUncover }) {
    this.outbox = outbox;
    this.container = container;
    this.bar = bar;
    this.overview = overview;
    this.overviewTab = overviewTab;
    this.needsOf = needsOf;
    this.countsOf = countsOf;
    this.onTabChosen = onTabChosen;
    this.keyFilter = keyFilter;
    this.onChange = onChange;
    this.onError = onError;
    this.titleOf = titleOf;
    this.isFinished = isFinished;
    this.markOf = markOf;
    this.progressOf = progressOf;
    this.changedOf = changedOf;
    this.awayOf = awayOf;
    this.onChangedClick = onChangedClick;
    this.imagesOf = imagesOf;
    this.colorsOf = colorsOf;
    this.startedInOf = startedInOf;
    this.stampOf = stampOf;
    this.sessionIdOf = sessionIdOf;
    this.onProjectArtifacts = onProjectArtifacts;
    this.pulls = pulls;
    this.sessionViews = new SessionViews();
    this.onUncover = onUncover;
    // The page shown in place of the tabs and of the overview (work-pages.js), or null.
    this.covered = null;
    this.state = null;
    this.views = new Map();
    this.photos = new ScreenPhotos();
    // Tab id → its page and the shape it was built for.
    this.pages = new Map();
    this.tabDrag = false;
    this.tabDropped = -Infinity;
    // Terminals moved in the page since the last render: moving one loses what it drew.
    this.moved = [];
    // The tab on screen at the last render, null for the overview.
    this.showing = null;
    // Where the mouse was last seen in the window, or null once it left: a split puts the new
    // pane under it.
    this.pointer = null;
    document.addEventListener("mousemove", (event) => (this.pointer = { x: event.clientX, y: event.clientY }), true);
    document.documentElement.addEventListener("mouseleave", () => (this.pointer = null));
  }

  // The terminals take the colors of the theme just applied, those of a project's theme first.
  retheme() {
    for (const view of this.views.values()) view.retheme();
  }

  async load() {
    this.render(await invoke("tabs"));
  }

  // The visible tab: its `project` is null for "other".
  activeTab() {
    return this.state.tabs.find((tab) => tab.id === this.state.active);
  }

  layout() {
    return this.activeTab().layout;
  }

  // The session shown in the active pane of the visible tab, or null.
  activeSession() {
    const layout = this.layout();
    const leaf = leaves(layout.root).find((node) => node.id === layout.active);
    return leaf ? leaf.session : null;
  }

  projectName(id) {
    const tab = this.state === null ? null : this.state.tabs.find((tab) => tab.id === id);
    return tab && tab.project ? tab.project.name : null;
  }

  // No pane of `tab` shows a session.
  tabEmpty(tab) {
    return leaves(tab.layout.root).every((leaf) => leaf.session === null);
  }

  // The name of the project whose tab holds the pane `id`.
  projectOfPane(id) {
    const tab = this.state.tabs.find((tab) => leaves(tab.layout.root).some((leaf) => leaf.id === id));
    return tab.project ? tab.project.name : "other";
  }

  allLeaves() {
    return this.state.tabs.flatMap((tab) => leaves(tab.layout.root));
  }

  view(id) {
    if (!this.views.has(id)) {
      const view = new PaneView(id, this.keyFilter, { makeView: (name, session) => this.makeView(name, session), viewsOf: (session) => this.sessionViews.of(session) });
      // "N files" in the head opens the list of those files.
      view.changed.onclick = (event) => {
        event.stopPropagation();
        if (view.shown) this.onChangedClick?.(view.shown);
      };
      this.views.set(id, view);
    }
    return this.views.get(id);
  }

  makeView(name, session) {
    const startedIn = () => this.startedInOf(session);
    if (name === "terminal") return new ShellView(session, { startedIn, outbox: this.outbox, keyFilter: this.keyFilter });
    if (name === "files") return new FilesView(session, { startedIn, onError: this.onError });
    if (name === "pull") return new PullView(session, { pulls: this.pulls, onError: this.onError });
    return new ArtifactsView(session, { startedIn, sessionId: () => this.sessionIdOf(session), onProject: this.onProjectArtifacts, onError: this.onError });
  }

  active() {
    return this.view(this.layout().active);
  }

  // The pane of the visible tab that names `session`, or undefined.
  paneOf(session) {
    if (this.state === null) return undefined;
    return leaves(this.layout().root).find((leaf) => sameSession(leaf.session, session));
  }

  // What the visible tab shows of `session`: "session", "terminal", "files", "artifacts" or "pull";
  // null when no pane has it.
  viewOf(session) {
    const leaf = this.paneOf(session);
    return leaf ? this.view(leaf.id).viewName : null;
  }

  // Shows the session, or that view of it, in the pane that has it, and goes there.
  async showView(session, name) {
    const leaf = this.paneOf(session);
    if (!leaf) return;
    this.backOnScreen();
    this.view(leaf.id).showView(name);
    await this.focusPane(leaf.id);
    this.focus();
    this.onChange();
  }

  // Ctrl+T, Ctrl+Alt+F, Ctrl+Shift+A, Ctrl+Shift+R: that view of the session of the active pane, or
  // the session back.
  toggleView(name) {
    const session = this.activeSession();
    if (session === null) {
      this.onError("no session in this pane");
      return;
    }
    // Under a page of agents or of workflows, the view is asked for, not left.
    return this.showView(session, this.covered === null && this.active().viewName === name ? "session" : name);
  }

  // The pane of any tab that shows `session` with its session still running, or null.
  viewShowing(session) {
    if (this.state === null) return null;
    const leaf = this.allLeaves().find((node) => sameSession(node.session, session));
    const view = leaf ? this.view(leaf.id) : null;
    return view && view.current && !view.current.ended ? view : null;
  }

  // Whether a pane of the visible tab shows `session`: opened from another tab, it moves.
  shows(session) {
    return this.paneOf(session) !== undefined;
  }

  draw(node) {
    if (node.kind === "leaf") {
      const view = this.view(node.id);
      view.element.onmousedown = () => this.focusPane(node.id);
      // The pane under the mouse is the active one, unless a button is held (a selection, a
      // separator or a tab being dragged) or a dialog is open over the panes.
      view.element.onmouseenter = (event) => {
        if (event.buttons === 0 && !document.querySelector("dialog[open]")) this.focusPane(node.id, "hover");
      };
      return view.element;
    }
    const split = element("div", `split ${node.direction}`);
    const first = this.draw(node.first);
    const second = this.draw(node.second);
    first.style.flex = `${node.ratio} 1 0px`;
    second.style.flex = `${1 - node.ratio} 1 0px`;
    const divider = element("div", "divider");
    divider.onmousedown = (event) => this.drag(event, node, split, first, second);
    split.append(first, divider, second);
    return split;
  }

  // The page of a tab, built again only when its panes or splits change: otherwise its
  // terminals stay where they are, since moving one makes it measure and draw again.
  page(tab) {
    const shape = JSON.stringify(shapeOf(tab.layout.root));
    let built = this.pages.get(tab.id);
    if (!built || built.shape !== shape) {
      const page = built ? built.page : element("div", "tab-page");
      const root = this.draw(tab.layout.root);
      // A pane lifted to the root after a close still has the share it had in its split.
      root.style.flex = "";
      page.replaceChildren(root);
      built = { page, shape };
      this.pages.set(tab.id, built);
      this.moved.push(...leaves(tab.layout.root).map((leaf) => this.view(leaf.id)));
    }
    for (const leaf of leaves(tab.layout.root)) {
      const view = this.view(leaf.id);
      view.element.classList.toggle("active", leaf.id === tab.layout.active);
      // Emptied after its session opened (hidden, say): nothing is coming any more.
      if (leaf.session === null && view.current && view.current.generation !== null) view.connected();
      view.placeholder.hidden = view.stale || (!view.waiting && (leaf.session !== null || view.used));
    }
    built.page.hidden = tab.id !== this.state.active;
    return built.page;
  }

  // Every tab stays in the page, hidden ones with `display: none`: their terminals keep
  // receiving output.
  render(state) {
    const start = performance.now();
    this.state = state;
    const ids = new Set(this.allLeaves().map((leaf) => leaf.id));
    for (const [id, view] of this.views) {
      if (!ids.has(id)) {
        if (view.current) this.outbox.close(view.current.output);
        view.dispose();
        this.views.delete(id);
      }
    }
    const tabIds = new Set(state.tabs.map((tab) => tab.id));
    for (const id of this.pages.keys()) {
      if (!tabIds.has(id)) this.pages.delete(id);
    }
    const pages = state.tabs.map((tab) => this.page(tab));
    const shown = [...this.container.children];
    if (pages.length !== shown.length || pages.some((page, index) => page !== shown[index])) {
      this.container.replaceChildren(...pages);
    }
    // Hidden like a tab that is not visible: the terminals keep receiving output.
    this.container.hidden = state.overview || this.covered !== null;
    this.overview.hidden = !state.overview || this.covered !== null;
    // xterm measures its cells when opened, so only panes on screen are opened; every pane
    // is created in the active tab.
    if (!this.container.hidden) for (const leaf of leaves(this.layout().root)) this.view(leaf.id).openOnce();
    // Back on screen, a terminal can come back blank, and a session at rest (Codex, OpenCode) sends
    // nothing that would draw it again: those that show again are drawn from what they hold.
    const showing = this.container.hidden ? null : state.active;
    if (showing !== null && showing !== this.showing) this.moved.push(...leaves(this.layout().root).map((leaf) => this.view(leaf.id)));
    this.showing = showing;
    for (const view of new Set(this.moved)) {
      if (view.opened) view.terminal.refresh(0, view.terminal.rows - 1);
    }
    this.moved = [];
    this.renderBar();
    this.decorate();
    this.focus();
    this.onChange();
    mark("render panes", start);
  }

  // The pull request of `session` was read again: the page that shows it, if any, follows.
  redrawPull(session) {
    for (const { held } of this.views.values()) {
      if (held !== null && sameSession(held.session, session)) held.views.get("pull")?.draw();
    }
  }

  // Names the session of every pane, and marks those that finished a turn not looked at.
  decorate() {
    if (this.state === null) return;
    const corner = leaves(this.layout().root)[0].id;
    for (const leaf of this.allLeaves()) {
      const key = leaf.session;
      const title = key === null ? "" : this.titleOf(key);
      const view = this.view(leaf.id);
      const known = key !== null;
      view.label(key, this.projectOfPane(leaf.id), title, known && this.isFinished(key), known ? this.progressOf(key) : null, known ? this.changedOf(key) : null, known ? this.awayOf(key) : null);
      // Its head leaves room for the button that shows the sessions again.
      view.element.classList.toggle("corner", leaf.id === corner);
      view.paint(known ? this.colorsOf(key) : null);
      view.showImages(key === null ? [] : this.imagesOf(key));
      view.follow((name) => this.stampOf(key, name));
    }
    const held = [...this.views.values()].flatMap((view) => view.held?.session ?? []);
    const shown = [...this.allLeaves().flatMap((leaf) => leaf.session ?? []), ...held];
    this.sessionViews.keepOnly((session) => this.sessionIdOf(session) !== null || shown.some((key) => sameSession(key, session)));
  }

  // "overview" with how many sessions need the user.
  overviewButton() {
    const button = element("button", "overview-tab");
    button.append(icon("overview"), element("span", "tab-name", "overview"));
    button.title = "every session: what needs you, what works";
    const needs = this.needsOf();
    if (needs > 0) button.append(element("span", "tab-count", needText(needs)));
    button.classList.toggle("active", this.state.overview && this.covered === null);
    button.onclick = () => this.goTab(0);
    return button;
  }

  // "overview" in its own piece of the bar (ui.json may hide or move it), then, in the menu of the
  // projects, "n name" per tab: how many of its sessions need the user, with the dot of the most
  // urgent, and how many work.
  renderBar() {
    // A tab being dragged keeps the bar as it is until it is dropped.
    if (this.state === null || this.tabDrag) return;
    this.overviewTab.replaceChildren(this.overviewButton());
    const held = [...this.bar.children].indexOf(document.activeElement);
    this.bar.replaceChildren(
      ...this.state.tabs.map((tab, index) => {
        const button = element("button", "tab");
        button.append(element("span", "pos", `${index + 1}`), element("span", "tab-name", tab.project ? tab.project.name : "other"));
        button.title = tab.project ? tab.project.directory : "sessions of no project";
        if (tab.project) {
          // Read at each hover, before the tooltip shows: a zone declared since shows at once.
          button.onmouseenter = async () => {
            const memory = await invoke("memory_zone", { directory: tab.project.directory }).catch((error) => `memory not read: ${error}`);
            button.title = `${tab.project.directory}\n${memory}`;
          };
        }
        const mark = this.markOf(tab.id);
        const { need, working } = this.countsOf(tab.id);
        if (mark) button.append(tabFigure("tab-mark", mark, dotSign(mark), need));
        if (working > 0) button.append(tabFigure("tab-going", "working", "", working));
        button.classList.toggle("active", this.onScreen(tab.id));
        // The click that ends a drag is not a click on the tab.
        button.onclick = () => {
          if (performance.now() - this.tabDropped <= 300) return;
          this.onTabChosen();
          this.goTab(index + 1);
        };
        if (tab.project) button.onmousedown = (event) => this.dragTab(event, button, index);
        return button;
      }),
    );
    // Drawn again at each change of a session: the keyboard stays on its project.
    if (held !== -1) this.bar.children[held]?.focus();
  }

  focus() {
    if (document.querySelector("dialog[open]")) return;
    if (this.covered !== null) {
      // Drawn again while the user types there: the keyboard stays where it is.
      if (!this.covered.contains(document.activeElement)) this.covered.focus();
    } else if (this.state.overview) this.overview.focus();
    else this.active().focus();
  }

  // Whether the panes of the tab `id` are what the window shows.
  onScreen(id) {
    return this.covered === null && !this.state.overview && id === this.state.active;
  }

  // Shows the page `root` in place of the tabs and of the overview; null shows them again.
  cover(root) {
    if (root === this.covered) return;
    this.covered = root;
    if (this.state !== null) this.render(this.state);
  }

  // A session, a project or the overview was chosen: the page leaves its place to it, at the next
  // render.
  uncover() {
    if (this.covered === null) return;
    this.covered = null;
    this.onUncover();
  }

  // The panes before what comes in them: a terminal is measured on screen.
  backOnScreen() {
    if (this.covered === null) return;
    this.uncover();
    this.render(this.state);
  }

  // Files dropped from outside the window, at (x, y) in the page: their paths go to the session of
  // the pane under the pointer, else of the active pane, or to its terminal while that shows. One
  // paste each, so that Claude Code still recognizes an image among several files.
  async dropFiles(paths, x, y) {
    const under = document.elementFromPoint(x, y);
    const leaf = leaves(this.layout().root).find((node) => this.view(node.id).element.contains(under));
    const id = leaf?.id ?? this.layout().active;
    const view = this.view(id);
    if (view.viewName !== "terminal" && (!view.current || view.current.ended)) {
      this.onError("no session in this pane to drop files into");
      return;
    }
    if (view.typed() === null) view.showView("session");
    await this.focusPane(id);
    const terminal = view.typed();
    for (const path of paths) terminal.paste(`${escapedPath(path)} `);
    terminal.focus();
    this.onChange();
  }

  // A project follows the mouse along the menu, among the other project tabs: "other" stays
  // first. A press that does not move is a click. Rust gets the new place on release.
  dragTab(event, button, from) {
    if (event.button !== 0) return;
    const startY = event.clientY;
    let to = from;
    const move = (moved) => {
      if (!this.tabDrag && Math.abs(moved.clientY - startY) < 5) return;
      this.tabDrag = true;
      button.classList.add("dragging");
      const others = [...this.bar.children].slice(1).filter((other) => other !== button);
      const before = others.find((other) => {
        const box = other.getBoundingClientRect();
        return moved.clientY < box.top + box.height / 2;
      });
      this.bar.insertBefore(button, before ?? null);
      to = [...this.bar.children].indexOf(button);
    };
    const release = async () => {
      document.removeEventListener("mousemove", move);
      document.removeEventListener("mouseup", release);
      if (!this.tabDrag) return;
      this.tabDropped = performance.now();
      this.tabDrag = false;
      if (to === from) {
        this.renderBar();
        return;
      }
      try {
        this.render(await invoke("move_tab", { from: from + 1, to: to + 1 }));
      } catch (error) {
        this.renderBar();
        this.onError(`${error}`);
      }
    };
    document.addEventListener("mousemove", move);
    document.addEventListener("mouseup", release);
  }

  // The separator follows the mouse; Rust gets the ratio once it is released.
  drag(event, node, split, first, second) {
    event.preventDefault();
    const row = node.direction === "row";
    let ratio = node.ratio;
    const start = performance.now();
    let moves = 0;
    const move = (moved) => {
      moves += 1;
      const box = split.getBoundingClientRect();
      const offset = row ? moved.clientX - box.left : moved.clientY - box.top;
      ratio = Math.min(Math.max(offset / (row ? box.width : box.height), 0.1), 0.9);
      first.style.flex = `${ratio} 1 0px`;
      second.style.flex = `${1 - ratio} 1 0px`;
    };
    const release = async () => {
      document.removeEventListener("mousemove", move);
      document.removeEventListener("mouseup", release);
      mark(`drag split (${moves} moves)`, start);
      this.render(await invoke("resize_split", { split: node.id, ratio }));
    };
    document.addEventListener("mousemove", move);
    document.addEventListener("mouseup", release);
  }

  async focusPane(id, cause = "click") {
    if (id !== this.layout().active) await traced(`focus pane (${cause})`, async () => this.render(await invoke("focus_pane", { pane: id })));
  }

  async step(step) {
    this.render(await invoke("focus_step", { step }));
  }

  async split() {
    const box = this.active().element.getBoundingClientRect();
    const pointer = this.pointer && [this.pointer.x - box.left, this.pointer.y - box.top];
    this.render(await invoke("split_pane", { width: box.width, height: box.height, pointer }));
  }

  async close() {
    this.render(await invoke("close_pane"));
  }

  async addProject(directory) {
    const state = await invoke("add_project", { directory });
    this.uncover();
    this.render(state);
  }

  async closeTab() {
    this.render(await invoke("close_tab"));
  }

  async tabStep(step) {
    const state = await invoke("tab_step", { step });
    this.uncover();
    this.render(state);
  }

  async goTab(number) {
    const state = await invoke("go_tab", { number });
    this.uncover();
    this.render(state);
  }

  async goTabId(id) {
    const index = this.state.tabs.findIndex((tab) => tab.id === id);
    if (index >= 0 && (this.state.overview || id !== this.state.active)) await this.goTab(index + 1);
  }

  // The last screen seen of `session` at `columns` wide, or null. A pane that still shows it gives
  // the screen as it is now: opened from another tab, the session leaves that pane.
  photoOf(session, columns) {
    const showing = [...this.views.values()].find((view) => sameSession(view.shown, session));
    const photo = showing?.photo() ?? this.photos.get(session);
    return fits(photo, columns) ? photo : null;
  }

  // The view `name` of the pane that has the keys is read again, when it shows.
  readAgain(name) {
    if (this.state === null || this.state.overview || this.active().viewName !== name) return;
    this.active().views.get(name).show();
  }

  // Shows `session` in the active pane, on the view `name`, null for the one it was left on. If
  // another pane of this tab shows it already, Rust gives that pane the focus instead; a pane of
  // another tab gives it up.
  async open(session, name = null) {
    const start = performance.now();
    this.backOnScreen();
    const view = this.active();
    const request = {
      pane: view.id,
      account: session.account,
      shortId: session.short_id,
      columns: view.terminal.cols,
      rows: view.terminal.rows,
    };
    const there = this.paneOf(session);
    if (name !== null) this.sessionViews.of(session).name = name;
    if (there) {
      if (name !== null) this.view(there.id).showView(name);
      const opened = await invoke("open_session", { ...request, output: 0 });
      this.render(opened.tabs);
      return;
    }
    const photo = this.photoOf(session, view.terminal.cols);
    // Nothing of the session before stays over the one that comes.
    view.coming = session;
    view.holdViews(session);
    const leaving = view.photo();
    if (view.shown !== null && leaving !== null) this.photos.keep(view.shown, leaving);
    if (view.current) this.outbox.close(view.current.output);
    let shown = false;
    const output = this.outbox.open((bytes) => {
      if (view.current !== opening) return;
      view.connected();
      view.terminal.write(bytes, shown ? undefined : () => mark("first output shown", start));
      shown = true;
    });
    const opening = { output, generation: null, ended: false };
    view.current = opening;
    view.used = true;
    view.terminal.reset();
    if (photo === null) view.connecting(this.titleOf(session));
    else {
      view.showPhoto(photo);
      mark("photo shown", start);
    }
    let opened;
    try {
      opened = await invoke("open_session", { ...request, output });
    } catch (error) {
      if (view.coming === session) view.coming = null;
      if (view.current !== opening) return;
      view.showEnd();
      view.terminal.write(`\x1b[31m${error}\x1b[0m\r\n`);
      return;
    }
    if (view.coming === session) view.coming = null;
    // Null: another pane showed it already (this page had not seen it yet) and has the focus.
    if (opened.generation === null && view.current === opening) {
      this.outbox.close(output);
      view.current = null;
      view.connected();
    }
    opening.generation = opened.generation;
    if (view.current === opening && view.lastEnded === opening.generation) view.showEnd();
    this.render(opened.tabs);
  }

  // The shell of a session ended by itself.
  terminalEnded({ session, generation }) {
    for (const view of this.views.values()) {
      if (sameSession(view.shown, session)) view.views.get("terminal")?.ended(generation);
    }
  }

  ended({ pane, generation }) {
    const view = this.views.get(pane);
    if (!view) return;
    view.lastEnded = generation;
    if (view.current && view.current.generation === generation) view.showEnd();
  }
}
