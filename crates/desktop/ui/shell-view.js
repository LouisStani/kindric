// The terminal of a session: a shell of the user's own in the folder the session works in, shown
// in its pane in place of the session (decision 845). Rust runs it and keeps what it printed
// (terminals.rs), so it goes on while another view shows, and comes back as it was.

import { homeShort } from "./addition-board.js";
import { element } from "./artifact-dom.js";
import { loadUnicode11, loadWebgl, terminalOptions, terminalTheme } from "./panes.js";
import { workFolders } from "./session-files.js";

const { invoke } = window.__TAURI__.core;

// After Enter, the branch is read again: the command may have changed it.
const BRANCH_AFTER = 1000;

// Where `session` works now: the working copy it last changed, else `started`, the folder it started
// in (null while it is not known).
export async function sessionFolder({ account, short_id }, started) {
  const blocks = await invoke("session_changes", { account, shortId: short_id }).catch(() => []);
  const { folders, chosen } = workFolders(blocks, started);
  if (folders.length === 0) throw new Error("the folder of this session is not known yet: try again in a moment");
  return folders[chosen].directory;
}

export class ShellView {
  // `session` is `{ account, short_id }`, `startedIn()` the folder it started in, or null.
  constructor(session, { startedIn, outbox, keyFilter }) {
    this.session = session;
    this.startedIn = startedIn;
    this.outbox = outbox;
    // The shell shown: the number of its output, its generation once Rust gave it, its end.
    this.current = null;
    // A shell can end before `open_terminal` has answered.
    this.lastEnded = null;
    // While what it printed before is drawn again, the terminal's answers to it are not typed.
    this.replaying = false;
    this.directory = null;
    this.opened = false;

    this.element = element("div", "view shell-view");
    this.place = element("span", "value");
    this.branch = element("span", "view-branch");
    this.restartButton = element("button", "view-link", "restart");
    this.restartButton.title = "stop this shell and start another";
    this.restartButton.onclick = () => this.restart();
    const bar = element("div", "view-bar");
    bar.append(this.place, this.branch, this.restartButton);
    this.screen = element("div", "shell");
    this.element.append(bar, this.screen);

    this.terminal = new Terminal(terminalOptions());
    loadUnicode11(this.terminal);
    this.fit = new FitAddon.FitAddon();
    this.terminal.loadAddon(this.fit);
    this.terminal.attachCustomKeyEventHandler(keyFilter);
    this.terminal.onData((data) => this.typed(data));
    this.terminal.onResize(({ cols, rows }) => this.send("resize_terminal", { columns: cols, rows }));
    this.observer = new ResizeObserver(() => this.fit.fit());
  }

  // xterm measures its cells when opened: the view is in the page by then.
  show() {
    if (this.opened) {
      this.terminal.refresh(0, this.terminal.rows - 1);
      this.readBranch();
      return;
    }
    this.opened = true;
    this.terminal.open(this.screen);
    loadWebgl(this.terminal);
    this.observer.observe(this.screen);
    this.fit.fit();
    this.start();
  }

  focus() {
    this.terminal.focus();
  }

  paint(colors) {
    this.terminal.options.theme = terminalTheme(colors);
  }

  // Starts the shell, or takes back the one that runs with what it printed.
  async start() {
    const starting = { output: null, generation: null, ended: false, early: [] };
    this.leave();
    this.current = starting;
    starting.output = this.outbox.open((bytes) => {
      if (this.current !== starting) return;
      if (starting.early) starting.early.push(bytes);
      else this.terminal.write(bytes);
    });
    let opened;
    let size;
    try {
      const directory = await sessionFolder(this.session, this.startedIn());
      if (this.current !== starting) return;
      size = { columns: this.terminal.cols, rows: this.terminal.rows };
      opened = await invoke("open_terminal", { session: this.session, directory, ...size, output: starting.output });
    } catch (error) {
      if (this.current === starting) this.end(`${error instanceof Error ? error.message : error}`);
      return;
    }
    if (this.current !== starting) return;
    starting.generation = opened.generation;
    this.directory = opened.directory;
    this.place.textContent = homeShort(opened.directory ?? "");
    this.place.title = `${opened.directory ?? ""}\nwhere this shell started`;
    this.replaying = true;
    this.terminal.write(opened.kept, () => (this.replaying = false));
    for (const bytes of starting.early) this.terminal.write(bytes);
    starting.early = null;
    if (this.lastEnded === starting.generation) this.end();
    // The pane changed size while the shell started.
    if (size.columns !== this.terminal.cols || size.rows !== this.terminal.rows) this.send("resize_terminal", { columns: this.terminal.cols, rows: this.terminal.rows });
    this.readBranch();
  }

  async restart() {
    this.leave();
    this.current = null;
    this.terminal.reset();
    this.terminal.focus();
    await invoke("close_terminal", { session: this.session }).catch((error) => console.error(error));
    await this.start();
  }

  typed(data) {
    if (this.replaying) return;
    if (this.current?.ended) {
      if (data === "\r") this.restart();
      return;
    }
    this.send("terminal_input", { data });
    if (!data.includes("\r")) return;
    clearTimeout(this.branchTimer);
    this.branchTimer = setTimeout(() => this.readBranch(), BRANCH_AFTER);
  }

  send(command, args) {
    if (!this.current || this.current.generation === null || this.current.ended) return;
    invoke(command, { session: this.session, ...args }).catch((error) => console.error(error));
  }

  async readBranch() {
    if (this.directory === null) return;
    const branch = await invoke("folder_branch", { directory: this.directory }).catch(() => null);
    this.branch.textContent = branch ?? "";
  }

  ended(generation) {
    this.lastEnded = generation;
    if (this.current && this.current.generation === generation) this.end();
  }

  end(reason = null) {
    this.current.ended = true;
    this.current.early = null;
    if (reason !== null) this.terminal.write(`\x1b[31m${reason}\x1b[0m\r\n`);
    else this.terminal.write("\r\n\x1b[2m[the shell ended]\x1b[0m\r\n");
    this.terminal.write(`\x1b[2menter starts ${reason === null ? "another" : "it again"}\x1b[0m\r\n`);
  }

  // The output that still comes goes nowhere; the shell itself runs on.
  leave() {
    if (this.current) this.outbox.close(this.current.output);
  }

  dispose() {
    this.leave();
    this.current = null;
    clearTimeout(this.branchTimer);
    this.observer.disconnect();
    this.terminal.dispose();
    this.element.remove();
  }
}
