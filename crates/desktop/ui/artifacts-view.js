// The artifacts of one session, in its pane in place of the session (decision 845): the files it
// kept for the user and no other, each session with its own list, file open and place in it. The
// window of Ctrl+Shift+A in an empty pane, or "whole project" here, shows those of every session.

import { element } from "./artifact-dom.js";
import { groupsOfSession } from "./artifacts-board.js";
import { ArtifactsBoard } from "./artifacts.js";

const { invoke } = window.__TAURI__.core;

function link(className, text, title) {
  const node = element("button", `view-link ${className}`, text);
  node.type = "button";
  node.title = title;
  return node;
}

export class ArtifactsView extends ArtifactsBoard {
  // `session` is `{ account, short_id }`, `startedIn()` the folder it started in and `sessionId()`
  // its id, or null; `onProject(session, project)` shows the artifacts of the whole project.
  constructor(session, { startedIn, sessionId, onProject, onError }) {
    const root = element("div", "view artifacts-view");
    root.tabIndex = -1;
    const whole = link("artifacts-whole", "whole project", "what every session of the project kept");
    const add = link("artifacts-add-here", "add", "add files to the artifacts of this session");
    const bar = element("div", "view-bar");
    bar.append(element("span", "value", "kept by this session"), whole, add);
    const body = element("div", "artifacts-body");
    const hint = element("p", "artifacts-hint muted");
    root.append(bar, body, hint);
    super({ root, body, hint, add }, { onError });
    this.element = root;
    this.session = session;
    this.startedIn = startedIn;
    this.sessionId = sessionId;
    this.empty = "nothing kept yet: ask this session for a file to keep, or press a to add one";
    // The id the list was read for: /clear gives the session another one.
    this.readFor = null;
    // Answers can cross: only the last one asked for counts.
    this.reading = 0;
    whole.onclick = () => onProject(session, this.project);
    // What came while the user was in another window is seen when they are back.
    this.onBack = () => this.markSeen();
    window.addEventListener("focus", this.onBack);
  }

  // Kept with its session: the file open and the place in the list come back with it.
  get stays() {
    return true;
  }

  args(extra) {
    return { ...super.args(extra), session: { account: this.session.account, session_id: this.readFor } };
  }

  groupsShown(blocks) {
    return groupsOfSession(blocks, this.made);
  }

  // Read again each time: the session keeps files meanwhile. A file open, or a step over the
  // list, is left as it is: the list is read once back on it.
  async show() {
    if (this.mode !== "list") {
      this.late = true;
      return;
    }
    const reading = ++this.reading;
    const id = this.sessionId();
    const directory = this.startedIn();
    if (id === null || directory === null) {
      this.say("this session is not known yet: try again in a moment");
      return;
    }
    let place;
    try {
      place = await invoke("session_artifacts", { session: { account: this.session.account, session_id: id }, directory });
    } catch (error) {
      if (reading === this.reading) this.say(`${error}`);
      return;
    }
    if (reading !== this.reading) return;
    if (this.mode !== "list") {
      this.late = true;
      return;
    }
    this.project = place.project;
    this.closed = place.closed;
    this.readFor = id;
    await this.reload(this.current());
    await this.markSeen();
  }

  readAgain() {
    return this.show();
  }

  say(text) {
    this.body.replaceChildren(element("p", "muted artifacts-empty", text));
  }

  // Nothing is seen while another view, another session or another window is in front.
  async markSeen() {
    if (this.element.isConnected && !this.element.hidden && document.hasFocus()) await super.markSeen();
  }

  // The list is read again by itself: the keys are taken only when no one else has them.
  takeKeys() {
    const active = document.activeElement;
    if (!active || active === document.body || this.element.contains(active)) super.takeKeys();
  }

  focus() {
    (this.body.querySelector(".artifact-naming input") ?? this.element).focus({ preventScroll: true });
  }

  // What was new is not any more the next time it shows.
  hide() {
    this.fresh = new Set();
  }

  // No terminal here: the theme reaches it through the pane's variables.
  paint() {}

  dispose() {
    window.removeEventListener("focus", this.onBack);
    this.reading += 1;
    this.request += 1;
    this.previews?.disconnect();
    this.leaveViewer();
    this.forgetThumbnails();
    this.element.remove();
  }
}
