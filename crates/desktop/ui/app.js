import { DirectoryField } from "./directories.js";
import { icon } from "./icons.js";
import { imageType, Panes, sameSession } from "./panes.js";
import { applyTheme, customColorsOf, nextProjectTheme, nextTheme, themeNamed, THEMES } from "./themes.js";
import { mark, note, startTrace, traced } from "./trace.js";
import { askTrust } from "./helper.js";
import { checkItems, coversOverview, toDoCount } from "./welcome.js";
import { ArtifactsWindow } from "./artifacts.js";
import { artifactsSide } from "./artifacts-board.js";
import { viewToOpen } from "./session-views.js";
import { CHECK_SIGNS, pullSide } from "./pull-board.js";
import { Pulls } from "./pulls.js";
import { sessionFolder } from "./shell-view.js";
import { keepKeyboard } from "./keyboard.js";
import { AccountList } from "./launcher.js";
import { ChangesWindow } from "./changes.js";
import { WorktreesWindow } from "./worktrees.js";
import { providerLabel, SettingsWindow } from "./settings.js";
import { AtlasWindow } from "./atlas.js";
import { expiresWithin, inHowLong, shortly, timeLeft } from "./expiry.js";
import { Overview } from "./overview.js";
import { inBar, summaryOf } from "./overview-board.js";
import { ChipTip } from "./chip-tip.js";
import { chipState, dotSign, stateWords, tabMark } from "./chips.js";
import { pickerItems } from "./picker.js";
import { HistoryWindow } from "./history.js";
import { Typing } from "./typing.js";
import { UsageWindow } from "./usage.js";
import { UpdateBadge } from "./update.js";
import { StatsWindow } from "./stats-window.js";
import { GroupsPage } from "./groups-page.js";
import { AgentsPage } from "./agents-page.js";
import { WorkPages } from "./work-pages.js";
import { WorkflowsPage } from "./workflows-page.js";
import { Outbox } from "./outbox.js";
import { applyUi } from "./ui-file.js";
import { followUiCode } from "./ui-code.js";
import { Sidebar, aboutOf, ageOf, countsOf, needText } from "./sidebar.js";
import { statusOf } from "./status.js";
import { copies, copy, imageKey, paste, plainKeys, systemClipboard } from "./clipboard.js";
import { AdditionWindow } from "./addition-window.js";
import { PageEditWindow } from "./page-edit-window.js";

const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

let lastView = { loaded: false, accounts: [], sessions: [], errors: [] };
let currentTheme = "ink";
// The colors of theme.json as last read, null without one: a project may use them.
let customColors = null;
const picker = { rows: [], selected: 0, query: 0 };
const typing = new Typing();
const chipTip = new ChipTip(document.getElementById("tip"), fillTip);
// Counts the sessions opened: an opening that waited gives way to a later one.
let openings = 0;
// `lasting`: a notice that stays until the settings are opened (a login to renew).
const status = { notice: "", timer: null, lasting: "" };
// The welcome list, null until checked; what it was checked for; one check at a time, and
// one more after it when asked meanwhile.
const welcome = { lines: null, checkedFor: "", running: false, again: false };

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function elsewhere(session) {
  return `"${session.label}" runs in another terminal: it cannot be opened here`;
}

// A notice goes after 8 s. Errors of the list come first and stay as long as they last; the
// lasting notice shows again once both are gone.
function setStatus(text) {
  clearTimeout(status.timer);
  status.notice = text;
  if (text) status.timer = setTimeout(() => setStatus(""), 8000);
  renderStatus();
}

// What lasts (an error, a login to renew) shows at the bottom of the column, above its buttons; a
// notice shows over the session, so that the column keeps its room (status.js).
function renderStatus() {
  const node = document.getElementById("status");
  const { text, kind } = statusOf(lastView.errors, status.notice, status.lasting);
  node.className = kind;
  node.hidden = !text;
  node.title = text;
  node.replaceChildren(element("span", "status-text", text));
  renderSidebar();
}

function directoryField(formId) {
  const form = document.getElementById(formId);
  return new DirectoryField(form.elements.directory, form.querySelector(".suggestions"));
}

// The sessions of the bar: those of the visible tab, its project's or, in "other", those of
// no project; on the overview, those of the tab left. Rust sorts them, most urgent first.
function barSessions() {
  if (panes.state === null) return [];
  const tab = panes.activeTab();
  return lastView.sessions.filter((session) => inBar(session) && session.tab === tab.id);
}

// The dot of a tab: its most urgent session, if that one needs you.
function markOf(tabId) {
  return tabMark(lastView.sessions.find((row) => row.tab === tabId && inBar(row)));
}

// The user said they are away from `session` and the time has not passed.
function awayNow(session) {
  return Boolean(session.away_until) && session.away_until * 1000 > Date.now();
}

// A session of Ctrl+P; `when` says when it was last active.
function sessionItem(session, when) {
  const item = element("li", "session");
  const title = element("div", "title");
  title.append(element("span", "name", session.label));
  if (session.unread > 0) title.append(element("span", "badge", `${session.unread} msg`));
  if (session.finished) title.append(element("span", "done", "done"));
  if (when) title.append(element("span", "when", when));
  const detail = [session.account, session.state];
  if (session.isolated) detail.push("isolated");
  const project = panes.projectName(session.tab);
  if (project) detail.push(project);
  if (session.hidden) detail.push("hidden");
  if (awayNow(session)) detail.push(`away until ${clockOf(session.away_until)}`);
  item.append(title, element("div", "detail", detail.join(" · ")));
  if (session.progress) item.append(element("div", "detail progress", session.progress));
  return item;
}

function chip(session, index) {
  const state = chipState(session);
  const item = element("li", `chip ${state}`);
  item.append(element("span", "dot", dotSign(state)));
  item.append(element("span", "chip-title", session.label));
  if (session.unread > 0) {
    const badge = element("span", "badge", `${session.unread}`);
    badge.title = "read the messages";
    badge.addEventListener("click", (event) => {
      event.stopPropagation();
      openMessages(session);
    });
    item.append(badge);
  }
  const kept = overview.artifactsOf(session.session_id);
  if (kept.length > 0) {
    const badge = element("span", "badge kept", `◆ ${kept.length}`);
    badge.title = `kept for you: ${kept.map((artifact) => artifact.name).join(", ")}`;
    badge.addEventListener("click", (event) => {
      event.stopPropagation();
      openKept(session, kept[0].project);
    });
    item.append(badge);
  }
  item.append(element("span", "chip-age", ageOf(session.last_active, Date.now())));
  item.append(element("span", "chip-about", aboutOf(session)));
  item.append(element("span", "pos", index < 9 ? `${index + 1}` : ""));
  if (panes.onScreen(panes.state.active) && panes.shows(session)) item.classList.add("open");
  item.addEventListener("click", () => traced("chip click", () => openSession(session)));
  chipTip.add(item, session);
  return item;
}

// Under a session a pane shows: the session itself, its terminal, its files, its artifacts,
// its pull request (decision 845). The one chosen takes the pane.
const SESSION_VIEWS = [
  { name: "session", what: "the session itself" },
  { name: "terminal", key: "terminal", what: "a terminal of your own in its folder" },
  { name: "files", key: "files", what: "the files of its folder, and what it changed" },
  { name: "artifacts", key: "artifacts", what: "what it kept for you, and no other session" },
  { name: "pull", label: "pull request", key: "pull", what: "its pull request: checks, reviews, commits" },
];

// What a line says on its right, in a node; null when there is nothing to say.
function viewSide(session, name) {
  if (name === "pull") {
    const side = pullSide(pulls.of(session)?.answer);
    if (side === null) return null;
    const node = element("span", "view-side", side.text);
    if (side.checks !== null) {
      const sign = element("span", `pull-sign ${side.checks}`, CHECK_SIGNS[side.checks]);
      sign.title = `checks: ${side.checks}`;
      node.append(sign);
    }
    return node;
  }
  const text = viewText(session, name);
  return text ? element("span", "view-side", text) : null;
}

function viewText(session, name) {
  if (name === "files" && session.changed > 0) return `${session.changed} changed`;
  if (name === "artifacts") return artifactsSide(overview.keptCount(session.session_id), overview.artifactsOf(session.session_id).length);
  return "";
}

function sessionViews(session, shown) {
  const item = element("li", "session-views");
  for (const { name, label, key, what } of SESSION_VIEWS) {
    const button = element("button", "session-view");
    button.type = "button";
    button.dataset.view = name;
    button.title = key ? `${what} (${keyText(key)})` : what;
    button.append(icon(name), element("span", "view-name", label ?? name));
    const side = viewSide(session, name);
    if (side) button.append(side);
    if (name === shown) button.setAttribute("aria-current", "true");
    button.addEventListener("click", () => traced(`view ${name}`, () => panes.showView({ account: session.account, short_id: session.short_id }, name)));
    item.append(button);
  }
  return item;
}

function fillTip(session, tip) {
  const state = [stateWords(session)];
  if (session.isolated) state.push("isolated");
  if (awayNow(session)) state.push(`away until ${clockOf(session.away_until)}`);
  const head = element("div");
  head.append(element("b", "", session.title), element("span", `tip-state ${chipState(session)}`, state.join(" · ")));
  const unread = session.unread > 0 ? ` · ${session.unread} unread` : "";
  tip.replaceChildren(
    head,
    element("div", "", `${session.account} · ${session.directory}`),
    element("div", "", `${session.short_id ?? "another terminal"}${unread}`),
  );
  if (session.progress) tip.append(element("div", "progress", session.progress));
}

function renderChips(view) {
  const sessions = barSessions();
  const lines = sessions.flatMap((session, index) => {
    const shown = panes.state === null || panes.state.overview ? null : panes.viewOf(session);
    return shown === null ? [chip(session, index)] : [chip(session, index), sessionViews(session, panes.covered === null ? shown : null)];
  });
  if (!view.loaded) lines.push(element("li", "chip-note", "loading…"));
  else if (sessions.length === 0) lines.push(element("li", "chip-note", `no sessions here · ${keyText("new-session")} starts one`));
  document.getElementById("chips").replaceChildren(...lines);
  chipTip.redraw();
}

// The name of the project shown, and what waits for the user while the column is folded.
function renderSidebar() {
  if (panes.state === null) return;
  const project = panes.activeTab().project;
  const { text, kind } = statusOf(lastView.errors, status.notice, status.lasting);
  const need = needsCount();
  const waits = [need > 0 ? needText(need) : "", kind === "notice" ? "" : text].filter(Boolean).join(" · ");
  sidebar.render(project ? project.name : "other", waits);
}

function needsCount() {
  return summaryOf(lastView.sessions.filter(inBar), overview.requests).need;
}

function render(view) {
  const start = performance.now();
  lastView = view;
  renderChips(view);
  renderStatus();
  panes.renderBar();
  renderSidebar();
  panes.decorate();
  renderOverview();
  followPulls();
  mark("render sessions", start);
  restoreTab();
  if (document.getElementById("messages").open) loadMessages();
  // An account or a session more or less can tick a line of the welcome list.
  const checkFor = JSON.stringify([view.accounts, view.sessions.length]);
  if (view.loaded && checkFor !== welcome.checkedFor) {
    welcome.checkedFor = checkFor;
    checkSetup();
  }
  placeWelcome();
}

// The checks run two programs: one at a time.
async function checkSetup() {
  if (welcome.running) {
    welcome.again = true;
    return;
  }
  welcome.running = true;
  try {
    welcome.lines = await invoke("welcome_checks");
  } catch (error) {
    setStatus(`${error}`);
  } finally {
    welcome.running = false;
  }
  drawChecks();
  placeWelcome();
  if (welcome.again) {
    welcome.again = false;
    checkSetup();
  }
}

// Drawn again only when checked again, so that a "copied" or a selection stays meanwhile.
function drawChecks() {
  if (welcome.lines === null) return;
  for (const id of ["welcome-list", "help-checks"]) {
    document.getElementById(id).replaceChildren(...checkItems(welcome.lines, { onStart: startFromChecks, onAdd: addMessagesServer }));
  }
}

// The list comes back checked again; sessions already running do not get the server.
async function addMessagesServer() {
  try {
    welcome.lines = await invoke("add_messages_server");
  } catch (error) {
    return `${error}`;
  }
  drawChecks();
  placeWelcome();
  return null;
}

// The tabs as the control center names them, with their project.
function overviewTabs() {
  return panes.state.tabs.map((tab) => ({
    id: tab.id,
    name: tab.project ? tab.project.name : "other",
    directory: tab.project ? tab.project.directory : null,
    project: tab.project,
    inAll: !tab.project?.out_of_all,
  }));
}

// The sessions of the bar, of every tab: a paused one leaves the control center at once, and is
// found with Ctrl+P (decision 497).
function overviewRows() {
  return lastView.sessions.filter(inBar);
}

function renderOverview() {
  if (!panes.state?.overview) return;
  overview.render(lastView, overviewRows(), overviewTabs(), lastView.accounts, keyText("new-session"));
}

// The limits of the accounts, the context of the sessions and what each kept, read every 5 s
// while the control center shows: the status lines write them, no refresh brings them.
async function readControlFigures() {
  if (!panes.state?.overview) return;
  const rows = overviewRows();
  const accounts = [...new Set([...lastView.accounts, ...rows.map((row) => row.account)])];
  const sessions = rows.map((row) => ({ account: row.account, session_id: row.session_id }));
  try {
    if (!overview.setFigures(await invoke("control_figures", { accounts, sessions }))) return;
  } catch (error) {
    setStatus(`figures of the control center not read: ${error}`);
    return;
  }
  renderOverview();
}

// The answer to a `kindric ask` of `row`, typed as the user's message with its question: in the
// pane of this window that shows the session, else by kindric without a pane (`type_answer`).
function typeAnswer(row, request, text) {
  return typing.during(row, async () => {
    const view = panes.viewShowing({ account: row.account, short_id: row.short_id });
    if (!view) {
      await invoke("type_answer", { account: row.account, shortId: row.short_id, sessionId: request.session_id, id: request.id, text });
      return;
    }
    const words = await invoke("answer_words", { sessionId: request.session_id, id: request.id, text });
    if (!view.say(words)) throw new Error("the pane of this session has ended: open it again");
    await invoke("settle_request", { sessionId: request.session_id, id: request.id });
  });
}

// A prompt from the control center, typed as the user's message: in the pane of this window that
// shows the session, else by kindric without a pane (`type_prompt`).
function typePrompt(row, text) {
  return typing.during(row, async () => {
    const view = panes.viewShowing({ account: row.account, short_id: row.short_id });
    if (!view) {
      await invoke("type_prompt", { account: row.account, shortId: row.short_id, text });
      return;
    }
    if (!view.say(text)) throw new Error("the pane of this session has ended: open it again");
  });
}

// What the sessions ask, read every second: a hook writes a request at any time. The count in
// the bar follows on every tab, the cards on the overview.
async function readRequests() {
  try {
    if (!overview.setRequests(await invoke("overview_requests"))) return;
  } catch (error) {
    setStatus(`requests of the overview not read: ${error}`);
    return;
  }
  panes.renderBar();
  renderOverview();
}

// What sessions ask to add with the `add` tool (729), read every second: kindric's window shows
// the oldest while its session waits.
async function readAdditions() {
  try {
    await additionWindow.setRequests(await invoke("additions_pending"));
  } catch (error) {
    setStatus(`requests to add not read: ${error}`);
  }
}

// The pages sessions show with the `edit_page` tool (821), read every second: kindric's window
// opens the oldest while its session waits.
async function readPageEdits() {
  try {
    await pageEditWindow.setRequests(await invoke("page_edits_pending"));
  } catch (error) {
    setStatus(`page to change not shown: ${error}`);
  }
}

// The files sessions kept for the user and not yet seen (346), read every second too: a session
// keeps one at any time. Its chip and its card show them.
async function readNewArtifacts() {
  let artifacts;
  try {
    artifacts = await invoke("new_artifacts");
  } catch (error) {
    setStatus(`new artifacts not read: ${error}`);
    return;
  }
  if (!overview.setArtifacts(artifacts)) return;
  forgetThumbnails([...artifacts.files, ...overview.keptShown()]);
  if (panes.state !== null) panes.decorate();
  renderChips(lastView);
  renderOverview();
}

// Thumbnails of the control center, by "project/group/name": read once while the file is new or
// in the detail of the session picked.
const thumbnails = new Map();

function thumbnailKey(artifact) {
  return `${artifact.project ?? ""}/${artifact.group ?? ""}/${artifact.name}`;
}

function thumbnailOf(artifact) {
  const key = thumbnailKey(artifact);
  if (!thumbnails.has(key)) {
    const args = { project: artifact.project, group: artifact.group, name: artifact.name };
    thumbnails.set(
      key,
      invoke("artifact_bytes", args).then(
        (bytes) => URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: imageType(artifact.name) })),
        () => null,
      ),
    );
  }
  return thumbnails.get(key);
}

function forgetThumbnails(artifacts) {
  const still = new Set(artifacts.map(thumbnailKey));
  for (const [key, url] of thumbnails) {
    if (still.has(key)) continue;
    thumbnails.delete(key);
    url.then((address) => address && URL.revokeObjectURL(address));
  }
}

// The closed group of a session's account, whose artifacts are kept apart; null for the others.
// `session` is a session or its key (`account`, `short_id`), as a pane keeps it.
async function closedGroupOf(session) {
  if (!session || !session.account) return null;
  try {
    return await invoke("closed_group", { account: session.account });
  } catch (error) {
    setStatus(String(error));
    return null;
  }
}

// What a session kept, from its chip or its card: in its pane, else (it runs in another terminal,
// or `session` is only a tab) in the artifacts window of `project`.
function openKept(session, project) {
  return session.short_id ? openSession(session, "artifacts") : openArtifactsOf(session, project);
}

// The artifacts window of `project` (a folder, null for "other").
async function openArtifactsOf(session, project) {
  return artifactsWindow.open(project, panes.projectName(session.tab) ?? "other", await closedGroupOf(session));
}

// The welcome screen covers the panes while something is left to do and no pane of the visible
// tab shows a session; it covers the overview only while there is no session at all, else the
// overview says on one line how many things are left (452).
function placeWelcome() {
  const tab = panes.state === null ? null : panes.activeTab();
  const onOverview = panes.state?.overview ?? false;
  const empty = tab !== null && panes.tabEmpty(tab);
  const sessions = lastView?.sessions.length ?? 0;
  const welcoming = onOverview ? coversOverview(welcome.lines, sessions) : toDoCount(welcome.lines) > 0 && empty;
  overview.setSetup(sessions === 0 ? 0 : toDoCount(welcome.lines), keyText("help"));
  const covered = panes.covered !== null;
  document.getElementById("welcome").hidden = !welcoming || covered;
  placeTabLaunch(tab, empty && !welcoming && !onOverview && !covered);
}

// A project's tab with no session shows the list of accounts over its panes, once the sessions
// are known and the tab is not about to open the one it showed last.
function placeTabLaunch(tab, empty) {
  const section = document.getElementById("quick");
  const shown = empty && tab.project && !tab.restore && lastView.loaded && lastView.accounts.length > 0;
  section.hidden = !shown;
  if (!shown) {
    tabLaunch.forget();
    return;
  }
  document.getElementById("quick-title").textContent = `start a session · ${tab.project.name}`;
  tabLaunch.show(tab.project, lastView.accounts);
  // The keys go to the list rather than to the empty pane under it.
  const active = document.activeElement;
  if (!document.querySelector("dialog[open]") && (!active || active === document.body || active.closest("#panes"))) section.focus();
}

function startFromChecks() {
  document.getElementById("help").close();
  openNewSessionForm();
}

// Back from a terminal where a command of the list was run: check again.
function checkOnReturn() {
  if (!document.getElementById("welcome").hidden || document.getElementById("help").open) checkSetup();
}

// Tabs whose session is being opened again, so that a render meanwhile does not open it twice.
const restoring = new Set();

// The first visit of a tab since launch opens the session it showed last, once the list
// is known, if it is still there and still belongs to this tab; otherwise the tab stops
// waiting for it.
async function restoreTab() {
  const tab = panes.state === null || panes.state.overview ? null : panes.activeTab();
  if (!tab || !tab.restore || !lastView.loaded || restoring.has(tab.id) || !panes.tabEmpty(tab)) return;
  restoring.add(tab.id);
  try {
    const session = rowOf(tab.restore);
    // A stopped one is not started again by a launch: only by choosing it in Ctrl+P.
    if (session && session.short_id && inBar(session) && session.tab === tab.id) await openSession(session);
    else panes.render(await invoke("drop_restore"));
  } catch (error) {
    setStatus(`${error}`);
  } finally {
    restoring.delete(tab.id);
  }
}

// Claude finished a turn in this session and it has not been looked at since.
function isFinished(key) {
  return lastView.sessions.some((row) => row.finished && row.account === key.account && row.short_id === key.short_id);
}

function rowOf(key) {
  return lastView.sessions.find((row) => row.account === key.account && row.short_id === key.short_id);
}

// The name of a session shown in a pane, for its head.
function titleOf(key) {
  const session = rowOf(key);
  return session ? session.label : key.short_id;
}

// A session opens in the tab of its project, "other" for no project. A
// session just started is not in the list yet: it opens where it was started. `name` is the view
// asked for, null for the one it was left on.
async function openSession(session, name = null) {
  if (!session.short_id) {
    setStatus(elsewhere(session));
    return;
  }
  const fromOverview = panes.state.overview;
  const active = !fromOverview && sameSession(panes.activeSession(), session);
  const view = name ?? viewToOpen({ fromOverview, asks: Boolean(session.asks), active });
  openings += 1;
  const opening = openings;
  if (typing.busy(session)) {
    setStatus("sending the message first…");
    await typing.over(session);
    if (opening !== openings) return;
  }
  setStatus("");
  if (session.tab !== undefined) await panes.goTabId(session.tab);
  await panes.open(session, view);
}

function showNumber(number) {
  const session = barSessions()[number - 1];
  if (!session) {
    setStatus(`no session #${number}`);
    return;
  }
  return openSession(session);
}

// The session `step` places away from `key` among those that can open here, round the
// end; from an empty pane, the first or the last. Null when there is nothing else to open.
export function neighbour(sessions, key, step) {
  const openable = sessions.filter((session) => session.short_id);
  const at = key === null ? -1 : openable.findIndex((session) => sameSession(key, session));
  if (at === -1) return openable.length === 0 ? null : openable[step > 0 ? 0 : openable.length - 1];
  if (openable.length === 1) return null;
  return openable[(at + step + openable.length) % openable.length];
}

// Alt+H / Alt+L: the previous or next chip of the bar, in the active pane.
function stepSession(step) {
  const session = neighbour(barSessions(), panes.activeSession(), step);
  if (!session) {
    setStatus("no other session here");
    return;
  }
  return openSession(session);
}

// The session whose messages are shown, and the last request, as answers can cross.
const messagesView = { session: null, request: 0 };

function age(sentAt) {
  const minutes = Math.floor(Math.max(Date.now() / 1000 - sentAt, 0) / 60);
  if (minutes === 0) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 48 * 60) return `${Math.floor(minutes / 60)} h ago`;
  return `${Math.floor(minutes / (24 * 60))} d ago`;
}

function messageItem(row) {
  const item = element("li", "message");
  const head = element("div", "message-head");
  head.append(element("span", "message-who", `${row.incoming ? "← from" : "→ to"} ${row.other}`));
  if (row.account) head.append(element("span", "", row.account));
  head.append(element("span", "", age(row.sent_at)));
  if (row.unread) head.append(element("span", "message-unread", "unread"));
  item.append(head, element("p", "message-text", row.text));
  return item;
}

// Read only: the session still gets its messages from read_messages.
async function loadMessages() {
  const request = ++messagesView.request;
  let rows;
  try {
    rows = await invoke("messages", { sessionId: messagesView.session.session_id });
  } catch (error) {
    rows = `${error}`;
  }
  if (request !== messagesView.request) return;
  const list = document.getElementById("messages-list");
  if (typeof rows === "string") list.replaceChildren(element("li", "muted", rows));
  else if (rows.length === 0) list.replaceChildren(element("li", "muted", "no messages"));
  else list.replaceChildren(...rows.map(messageItem));
  list.scrollTop = list.scrollHeight;
}

function openMessages(session) {
  messagesView.session = session;
  document.getElementById("messages-title").textContent = `messages · ${session.label}`;
  document.getElementById("messages-list").replaceChildren();
  document.getElementById("messages").showModal();
  return loadMessages();
}

// Ctrl+Shift+A: what the session of the active pane kept, in its pane, or the session back; with no
// session there, the artifacts of the whole project.
function toggleArtifacts() {
  if (!panes.state.overview && panes.activeSession() !== null) return panes.toggleView("artifacts");
  return openArtifacts();
}

// What sessions kept for the user in the project of the visible tab.
async function openArtifacts() {
  const project = panes.activeTab().project;
  const closed = await closedGroupOf(panes.activeSession());
  return artifactsWindow.open(project ? project.directory : null, project ? project.name : "other", closed);
}

// F3: the limits and the tokens of every account.
function openUsage() {
  return usageWindow.open();
}

// F4: the figures of every account, for the pleasure of it.
function openStats() {
  return statsWindow.open();
}

// F5: what kindric gives a session, by its groups, projects and memory.
function openGroups() {
  return groupsPage.open();
}

// Ctrl+Shift+B: the worktrees of the project of the visible tab.
function openWorktrees() {
  const project = panes.activeTab().project;
  return worktreesWindow.open(project ? project.directory : null, project ? project.name : "other");
}

// Ctrl+Shift+M: the messages of the session of the active pane.
function openActiveMessages() {
  const key = panes.activeSession();
  const session = key && rowOf(key);
  if (!session) {
    setStatus("no session in this pane to read messages of");
    return;
  }
  return openMessages(session);
}

// Ctrl+Shift+G, or a click on "N files" in a pane's head: the files the session changed.
function openChanges(key) {
  if (!key) {
    setStatus("no session in this pane");
    return;
  }
  return changesWindow.open(key.account, key.short_id, titleOf(key));
}

// The colors of theme `name`; custom ones are read from theme.json each time.
async function themeColors(name) {
  if (name !== "custom") return THEMES[name] ?? THEMES.ink;
  const colors = await invoke("custom_theme");
  customColors = colors;
  if (!colors) throw new Error("no theme.json");
  return customColorsOf(colors);
}

// The colors of theme `name` as last read, for a project; null for none, or for "custom" when
// theme.json did not load.
function colorsNow(saved) {
  const name = themeNamed(saved);
  if (name === null) return null;
  if (name === "custom") return customColors ? customColorsOf(customColors) : null;
  return THEMES[name] ?? null;
}

// The colors of the theme of the project the session `key` belongs to; null when it has none.
function projectColorsOf(key) {
  const row = rowOf(key);
  const tab = row && panes.state?.tabs.find((tab) => tab.id === row.tab);
  return colorsNow(tab?.project?.theme ?? null);
}

function projectsNow() {
  return (panes.state?.tabs ?? []).flatMap((tab) => (tab.project ? [tab.project] : []));
}

async function showTheme(name) {
  applyTheme(name, await themeColors(name));
  panes.retheme();
  followClaudeTheme();
}

// Claude Code draws for the background of the terminals shown: kindric's, and that of each
// project with a theme of its own (Rust, claude_theme.rs).
function followClaudeTheme() {
  const background = getComputedStyle(document.documentElement).getPropertyValue("--terminal").trim();
  const projects = projectsNow().map((project) => ({
    directory: project.directory,
    background: colorsNow(project.theme ?? null)?.terminal ?? background,
  }));
  invoke("follow_claude_theme", { background, projects }).catch((error) => setStatus(`${error}`));
}

// A project added, removed or given a theme: the Claude Code themes follow, once per change.
let followedProjects = null;
function followProjects() {
  const projects = JSON.stringify(projectsNow().map((project) => [project.directory, project.theme ?? null]));
  if (projects === followedProjects) return;
  followedProjects = projects;
  followClaudeTheme();
}

// Ctrl+Alt+E: the next theme of the project of the active tab, then kindric's again. Its
// sessions show in it, Claude Code too.
async function cycleProjectTheme() {
  const project = panes.activeTab().project;
  if (!project) {
    setStatus('"other" is not a project: open a project tab first');
    return;
  }
  customColors = await invoke("custom_theme").catch(() => null);
  const theme = nextProjectTheme(themeNamed(project.theme ?? null), customColors !== null);
  try {
    panes.render(await invoke("set_project_theme", { theme }));
  } catch (error) {
    setStatus(`${error}`);
    return;
  }
  setStatus(`${project.name}: ${theme ?? `kindric's theme (${currentTheme})`}`);
}

// ui.json, at start and each time it or ui.js changes (ui-file.js). A file that does not load
// leaves the page as it was and says why, so that whoever wrote it sees what to fix. "applied"
// is said only when the arrangement changed: the same letter comes for ui.js.
let appliedUi = null;
const uiSheet = new CSSStyleSheet();
document.adoptedStyleSheets = [...document.adoptedStyleSheets, uiSheet];
async function readUi(changed = true) {
  try {
    const ui = await invoke("ui_settings");
    applyUi(ui, uiSheet);
    const text = JSON.stringify(ui);
    if (changed && text !== appliedUi) setStatus("ui.json applied");
    appliedUi = text;
  } catch (error) {
    setStatus(`${error}`);
  }
  await followCode();
}

// Ctrl+Shift+E: the next theme, kept for the next launch. A theme.json that does not load
// is reported and skipped at the next press.
async function cycleTheme() {
  let custom;
  try {
    custom = await invoke("custom_theme");
  } catch (error) {
    custom = error;
  }
  const name = nextTheme(currentTheme, custom !== null);
  currentTheme = name;
  try {
    await showTheme(name);
  } catch (error) {
    setStatus(`${error}`);
    return;
  }
  try {
    await invoke("set_theme", { name });
  } catch (error) {
    setStatus(`${error}`);
    return;
  }
  setStatus(`theme: ${name}`);
}

// Each of `accounts` with how much of its limits it used, from the last figures its status line
// wrote down: "lystriq · 5h 34% · week 16%", and how old they are past 10 minutes.
// And "· login 3d" when its login must be renewed within a week.
async function accountLabels(accounts) {
  let usages = [];
  try {
    usages = await invoke("account_usage", { accounts });
  } catch (error) {
    setStatus(`usage of the accounts: ${error}`);
  }
  const now = Date.now();
  const labels = new Map();
  for (const name of accounts) {
    const usage = usages.find((candidate) => candidate.name === name);
    const status = accountStatuses.find((candidate) => candidate.name === name);
    labels.set(name, accountLabel(name, usage, status, now));
  }
  return labels;
}

function accountLabel(name, usage, status, now) {
  const parts = [name];
  const provider = status ? providerLabel(status) : null;
  if (provider) parts.push(provider);
  else if (usage) {
    parts.push(`5h ${Math.round(usage.five_hour)}%`, `week ${Math.round(usage.seven_day)}%`);
    const age = now / 1000 - usage.updated_at;
    if (age > 600) parts.push(ago(age));
  }
  if (status && expiresWithin(status, 7, now)) parts.push(`login ${shortly(timeLeft(status, now))}`);
  return parts.join(" · ");
}

// The accounts as kindric-accounts last told them: login state, plan, when the login expires.
// Read once at startup, then each time the settings read them.
let accountStatuses = [];

// At startup: says which accounts must renew their login within 3 days, and where.
async function readAccountStatuses() {
  try {
    accountStatuses = await invoke("account_statuses");
  } catch (error) {
    note(`account statuses: ${error}`);
    return;
  }
  const soon = accountStatuses.filter((account) => expiresWithin(account, 3));
  if (soon.length === 0) return;
  const said = soon.map((account) => `${account.name}: login expires ${inHowLong(timeLeft(account))}`);
  status.lasting = `${said.join(" · ")} · ${keyText("settings")} to renew`;
  renderStatus();
}

function ago(seconds) {
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
  if (seconds < 172800) return `${Math.floor(seconds / 3600)}h ago`;
  return `${Math.floor(seconds / 86400)}d ago`;
}

// `directory` instead of the tab's folder; the message that waits for the session is dropped.
function openNewSessionForm(directory = null) {
  const form = document.getElementById("new-form");
  const fields = form.elements;
  const project = panes.activeTab().project;
  pendingPrompt = null;
  newAccount.forget();
  newAccount.show(project, lastView.accounts);
  fields.directory.value = directory ?? (project ? project.directory : "~");
  sessionDirectory.reset();
  fields.name.value = "";
  document.getElementById("new-message").textContent = "";
  form.querySelector("button").disabled = false;
  document.getElementById("new-session").showModal();
  document.getElementById("new-account").focus();
}

// In a project: the list of its accounts (launcher.js). Elsewhere, or with no account: the form.
// In `project`: that of the tab shown unless the control center names one.
function openNewSession(project = panes.activeTab().project) {
  if (!project || lastView.accounts.length === 0) {
    openNewSessionForm();
    return;
  }
  const dialog = document.getElementById("quick-launch");
  document.getElementById("quick-launch-title").textContent = `new session · ${project.name}`;
  dialogLaunch.forget();
  dialog.showModal();
  dialog.focus();
  dialogLaunch.show(project, lastView.accounts);
}

function openFormFromList() {
  document.getElementById("quick-launch").close();
  openNewSessionForm();
}

// A session of `account` in the project's folder, with no name; throws what new_session refused.
async function startInProject(account, project) {
  const created = await invoke("new_session", { account, directory: project.directory, name: "" });
  document.getElementById("quick-launch").close();
  tabLaunch.forget();
  await openSession(created);
  if (created.warnings.length > 0) setStatus(created.warnings.join(" · "));
}

// Claude Code refused a folder the account has not trusted yet: it asks, in its own window, and
// the form is sent again once that window is closed.
function offerTrust(message, account, directory) {
  const trust = document.createElement("button");
  trust.type = "button";
  trust.textContent = "trust it";
  trust.addEventListener("click", () => askTrust(outbox, account, directory, () => document.getElementById("new-form").requestSubmit()));
  message.replaceChildren(`${account} has not trusted this folder yet.`, trust);
}

async function startNewSession(event) {
  event.preventDefault();
  const form = event.target;
  const fields = form.elements;
  const dialog = document.getElementById("new-session");
  const message = document.getElementById("new-message");
  const account = newAccount.picked();
  if (!account) {
    message.textContent = "no accounts: kindric-accounts add <name>";
    return;
  }
  const button = form.querySelector("button");
  button.disabled = true;
  message.textContent = `starting a session on ${account}…`;
  let created;
  try {
    created = await invoke("new_session", { account, directory: fields.directory.value, name: fields.name.value });
  } catch (error) {
    const text = error.message ?? `${error}`;
    // Escape may have closed the form while the session was starting.
    if (!dialog.open) setStatus(text);
    else if (error.trust) offerTrust(message, account, fields.directory.value);
    else message.textContent = text;
    button.disabled = false;
    return;
  }
  dialog.close();
  const prompt = pendingPrompt;
  pendingPrompt = null;
  await openSession(created);
  if (created.warnings.length > 0) setStatus(created.warnings.join(" · "));
  if (prompt) sayOnceDrawn(created, prompt).catch((error) => setStatus(`${error.message ?? error}`));
}

// « fix them all with Claude » from the atlas (decision 596): the form of a new session in the
// memory's folder, and the message typed into it once it runs.
let pendingPrompt = null;

function delegateToClaude({ directory, prompt }) {
  openNewSessionForm(directory);
  pendingPrompt = prompt;
  document.getElementById("new-message").textContent = "once started, the session is asked to fix the problems of the memory";
}

// Types `text` into a session just started, once its pane shows it drawn: typed earlier, Claude
// Code would not be there yet to read it.
async function sayOnceDrawn(session, text) {
  const key = { account: session.account, short_id: session.short_id };
  for (let tries = 0; tries < 60; tries += 1) {
    const view = panes.viewShowing(key);
    if (view && !view.waiting) {
      await new Promise((done) => setTimeout(done, 1500));
      return typePrompt(key, text);
    }
    await new Promise((done) => setTimeout(done, 500));
  }
  throw new Error("the new session did not show: its message was not sent");
}

function openProjectForm() {
  const form = document.getElementById("project-form");
  form.elements.directory.value = "~";
  projectDirectory.reset();
  document.getElementById("project-message").textContent = "";
  document.getElementById("new-project").showModal();
  form.elements.directory.focus();
}

async function addProject(event) {
  event.preventDefault();
  const dialog = document.getElementById("new-project");
  try {
    await panes.addProject(event.target.elements.directory.value);
  } catch (error) {
    document.getElementById("project-message").textContent = `${error}`;
    return;
  }
  dialog.close();
}

async function closeTab() {
  try {
    await panes.closeTab();
  } catch (error) {
    setStatus(`${error}`);
  }
}

function openRenameForm() {
  const key = panes.activeSession();
  const session = key && rowOf(key);
  if (!session) {
    setStatus("no session in this pane to name");
    return;
  }
  const form = document.getElementById("rename-form");
  form.dataset.account = session.account;
  form.dataset.shortId = session.short_id;
  form.elements.label.value = session.given ?? "";
  document.getElementById("rename-message").textContent = "";
  document.getElementById("rename").showModal();
  form.elements.label.focus();
}

// The local time `seconds` (Unix) stands for, "14:05".
function clockOf(seconds) {
  return new Date(seconds * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

// Ctrl+Shift+Y: the user is away from the session of the active pane for some minutes; it keeps
// working until then instead of stopping to wait for an approval (Rust, away.rs).
function openAwayForm() {
  const key = panes.activeSession();
  const session = key && rowOf(key);
  if (!session) {
    setStatus("no session in this pane");
    return;
  }
  const form = document.getElementById("away-form");
  form.dataset.sessionId = session.session_id;
  const away = session.away_until && session.away_until * 1000 > Date.now();
  form.elements.minutes.value = away ? "0" : "60";
  document.getElementById("away-note").textContent = away
    ? `away until ${clockOf(session.away_until)} · 0: back now, or new minutes from now`
    : "it keeps working until then without waiting for you, told so by a message in your name; only sessions started since kindric was installed have it";
  document.getElementById("away-message").textContent = "";
  document.getElementById("away").showModal();
  form.elements.minutes.select();
}

async function setAway(event) {
  event.preventDefault();
  const form = event.target;
  const minutes = Number.parseInt(form.elements.minutes.value, 10);
  if (!Number.isInteger(minutes) || minutes < 0) {
    document.getElementById("away-message").textContent = "minutes: a whole number, 0 for back";
    return;
  }
  let away;
  try {
    away = await invoke("set_away", { sessionId: form.dataset.sessionId, minutes });
  } catch (error) {
    document.getElementById("away-message").textContent = `${error}`;
    return;
  }
  document.getElementById("away").close();
  // Typed in the user's name: the session takes it from them, not from the Stop hook (away.rs).
  const key = panes.activeSession();
  const shown = key && rowOf(key);
  const said = shown?.session_id === form.dataset.sessionId && panes.active().say(away.words);
  const state = away.until ? `away until ${clockOf(away.until)}` : "back: the session may stop again";
  setStatus(said ? state : `${state} · not told: the pane no longer shows it`);
}

async function renameSession(event) {
  event.preventDefault();
  const form = event.target;
  try {
    await invoke("rename_session", { account: form.dataset.account, shortId: form.dataset.shortId, name: form.elements.label.value });
  } catch (error) {
    document.getElementById("rename-message").textContent = `${error}`;
    return;
  }
  document.getElementById("rename").close();
}

function renderPicker() {
  const results = document.getElementById("picker-results");
  if (picker.rows.length === 0) {
    results.replaceChildren(element("li", "muted", "no match"));
    return;
  }
  // By day of last activity (decision 376): Rust gives the order, pickerItems the heads.
  results.replaceChildren(
    ...pickerItems(picker.rows, new Date()).map((entry) => {
      if (entry.head !== undefined) return element("li", "picker-day", entry.head);
      const session = picker.rows[entry.index];
      const item = sessionItem(session, entry.when);
      item.dataset.index = `${entry.index}`;
      if (session.short_id) item.classList.add("openable");
      if (entry.index === picker.selected) item.classList.add("selected");
      item.addEventListener("click", () => choose(session));
      return item;
    }),
  );
  // The first row brings its day's head into view with it.
  if (picker.selected === 0) results.scrollTop = 0;
  else results.querySelector(`[data-index="${picker.selected}"]`)?.scrollIntoView({ block: "nearest" });
}

async function filterPicker() {
  // Answers can come back out of order: only the last query counts.
  const query = ++picker.query;
  const rows = await invoke("filter_sessions", { tab: panes.state.active, query: document.getElementById("picker-query").value });
  if (query !== picker.query) return;
  picker.rows = rows;
  picker.selected = 0;
  renderPicker();
}

function openHistory() {
  historyWindow.open(panes.state === null || panes.state.overview ? "every session" : "this tab");
}

function openPicker() {
  document.getElementById("picker-query").value = "";
  document.getElementById("picker").showModal();
  filterPicker();
}

// A hidden session chosen here comes back to the bar first.
async function choose(session) {
  document.getElementById("picker").close();
  if (session.hidden) {
    try {
      await invoke("show_session", { account: session.account, shortId: session.short_id });
    } catch (error) {
      setStatus(`${error}`);
      return;
    }
  }
  openSession(session);
}

// Asks before stopping and hiding the session of the active pane.
function confirmHide() {
  const key = panes.activeSession();
  const session = key && rowOf(key);
  if (!session) {
    setStatus("no session in this pane to hide");
    return;
  }
  const form = document.getElementById("hide-form");
  form.dataset.account = session.account;
  form.dataset.shortId = session.short_id;
  document.getElementById("hide-question").textContent =
    `Stop "${session.label}" and hide it from the bar? Its conversation is kept; ${keyText("find-session")} brings it back.`;
  document.getElementById("confirm-hide").showModal();
  form.querySelector("button[type=submit]").focus();
}

// Stops the session and hides it; Ctrl+P brings it back.
async function hideSession(event) {
  event.preventDefault();
  document.getElementById("confirm-hide").close();
  const form = event.target;
  const session = rowOf({ account: form.dataset.account, short_id: form.dataset.shortId });
  if (!session) return;
  setStatus(`stopping ${session.label}…`);
  try {
    panes.render(await invoke("hide_session", { account: session.account, shortId: session.short_id }));
  } catch (error) {
    setStatus(`${error}`);
    return;
  }
  setStatus(`${session.label} hidden · ${keyText("find-session")} brings it back`);
}

function onPickerKey(event) {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    picker.selected = Math.min(Math.max(picker.selected + step, 0), Math.max(picker.rows.length - 1, 0));
    renderPicker();
  } else if (event.key === "Enter") {
    event.preventDefault();
    const session = picker.rows[picker.selected];
    if (session) choose(session);
  }
}

// Ctrl+Shift+C: the selection of the active pane, to the clipboard. Ctrl+C stays with
// Claude Code, which interrupts with it; on Windows, and in the terminal of a session, it copies
// a selection first (`copies`).
async function copySelection(options) {
  // Over the files there is no terminal: what is selected in the page.
  const terminal = panes.active().typed() ?? { getSelection: () => `${getSelection() ?? ""}`, clearSelection: () => getSelection()?.empty() };
  try {
    const copied = await copy(terminal, CLIPBOARD, options);
    if (!copied && !options?.clear) setStatus("nothing selected in this pane");
  } catch (error) {
    setStatus(`cannot copy: ${error}`);
  }
}

// Ctrl+Shift+V: text from the clipboard, as a paste into the session of the active pane, or into
// its terminal while that shows.
// Ctrl+V stays with Claude Code, which reads images from the clipboard itself; in the terminal of
// a session it pastes too, and on Windows everywhere: the text, else the agent is asked for the image.
async function pasteText({ orImage = false } = {}) {
  const view = panes.active();
  const session = view.viewName === "session";
  if (session ? !view.current || view.current.ended : view.typed() === null) {
    setStatus(session ? "no session in this pane to paste into" : "nothing to paste into here");
    return;
  }
  const key = panes.activeSession();
  const agent = (key && rowOf(key)?.agent) ?? "claude-code";
  try {
    await paste(view.typed(), CLIPBOARD, { image: orImage && session ? imageKey(agent) : null });
  } catch (error) {
    setStatus(`cannot paste: ${error}`);
  }
}

// A Mac takes Cmd for the app and leaves Ctrl to the terminal.
const MAC =/Mac/.test(navigator.platform || navigator.userAgent);
const WINDOWS = /Win/.test(navigator.platform || navigator.userAgent);
const LINUX = /Linux/.test(navigator.platform || navigator.userAgent);
const CLIPBOARD = systemClipboard(navigator.clipboard, LINUX, invoke);
const plain = () => plainKeys(panes.active().viewName, WINDOWS);
const IN_TERMINAL = WINDOWS ? "" : "in a terminal: ";

// Keys the app keeps for itself, like `command_for` in the terminal interface; F1 lists
// them from here, so the help cannot drift. "ctrl" is Cmd on a Mac, "#" a digit from 1 to 9,
// which `run` gets; `mac` replaces keys a Mac keeps for itself (Cmd+H hides the app).
// `pane` keys act only from a pane: elsewhere, in a form, the field gets them. `id` names a
// shortcut in `settings.json`, where the keys changed in the settings are kept. With `when`, the
// terminal gets the key unless it says yes.
const SHORTCUTS = [
  { group: "sessions", id: "new-session", keys: "ctrl+n", help: "start a new session", run: openNewSession },
  { group: "sessions", id: "find-session", keys: "ctrl+p", help: "find a session of this tab", run: openPicker },
  { group: "sessions", id: "search-history", keys: "ctrl+shift+f", help: "search what was said in the sessions of this tab", run: openHistory },
  { group: "sessions", id: "open-chip", keys: "alt+#", help: "open chip n of the bar", run: (digit) => showNumber(digit) },
  { group: "sessions", id: "previous-chip", keys: "alt+h", help: "open the previous chip", run: () => stepSession(-1) },
  { group: "sessions", id: "next-chip", keys: "alt+l", help: "open the next chip", run: () => stepSession(1) },
  { group: "sessions", id: "rename", keys: "f2", help: "give a short name", run: openRenameForm },
  { group: "sessions", id: "hide", keys: "ctrl+shift+k", help: () => `stop and hide (${keyText("find-session")} brings it back)`, run: confirmHide },
  { group: "sessions", id: "messages", keys: "ctrl+shift+m", help: "read its messages", run: openActiveMessages },
  { group: "sessions", id: "changes", keys: "ctrl+shift+g", help: "files it changed", run: () => openChanges(panes.activeSession()) },
  { group: "sessions", id: "terminal", keys: "ctrl+t", help: "show or hide its terminal", run: () => panes.toggleView("terminal") },
  { group: "sessions", id: "files", keys: "ctrl+alt+f", help: "show or hide its files", run: () => panes.toggleView("files") },
  { group: "sessions", id: "pull", keys: "ctrl+shift+r", help: "show or hide its pull request", run: () => panes.toggleView("pull") },
  { group: "sessions", id: "away", keys: "ctrl+shift+y", help: "you are away: it keeps working until then", run: openAwayForm },
  { group: "panes", id: "split", keys: "ctrl+shift+d", help: "split the pane", run: () => panes.split() },
  { group: "panes", id: "close-pane", keys: "ctrl+shift+w", help: "close the pane (the session keeps running)", run: () => panes.close() },
  { group: "panes", id: "previous-pane", keys: "ctrl+h", mac: "ctrl+bracketleft", help: "previous pane", run: () => panes.step(-1) },
  { group: "panes", id: "next-pane", keys: "ctrl+l", mac: "ctrl+bracketright", help: "next pane", run: () => panes.step(1) },
  { group: "panes", id: "copy", keys: "ctrl+shift+c", mac: "ctrl+c", pane: true, help: "copy the selection", run: () => copySelection() },
  { group: "panes", id: "paste", keys: "ctrl+shift+v", mac: "ctrl+v", pane: true, help: WINDOWS ? "paste text" : "paste text (ctrl+v: an image, for Claude Code)", run: () => pasteText() },
  // As in Windows Terminal (`plainKeys`). A Mac has Cmd+C and Cmd+V.
  ...(!MAC
    ? [
        { group: "panes", id: "copy-or-interrupt", keys: "ctrl+c", pane: true, when: (event) => plain() && panes.active().typed() !== null && copies(panes.active().typed(), event), help: `${IN_TERMINAL}copy the selection, else interrupt`, run: () => copySelection({ clear: true }) },
        { group: "panes", id: "paste-any", keys: "ctrl+v", pane: true, when: plain, help: `${IN_TERMINAL}paste text${WINDOWS ? ", else the image" : ""}`, run: () => pasteText({ orImage: true }) },
      ]
    : []),
  { group: "tabs", id: "add-project", keys: "ctrl+shift+t", help: "add a project", run: openProjectForm },
  { group: "tabs", id: "remove-project", keys: "ctrl+shift+x", help: "remove this project (its sessions keep running)", run: closeTab },
  { group: "tabs", id: "previous-tab", keys: "ctrl+shift+h", help: "previous tab", run: () => panes.tabStep(-1) },
  { group: "tabs", id: "next-tab", keys: "ctrl+shift+l", help: "next tab", run: () => panes.tabStep(1) },
  { group: "tabs", id: "tab-n", keys: "ctrl+shift+#", help: "tab n", run: (digit) => panes.goTab(digit) },
  { group: "tabs", id: "overview", keys: "ctrl+shift+0", help: "overview: every session, what needs you", run: () => panes.goTab(0) },
  { group: "app", id: "artifacts", keys: "ctrl+shift+a", help: "artifacts of the session, or of the project", run: toggleArtifacts },
  { group: "app", id: "worktrees", keys: "ctrl+shift+b", help: "worktrees of this project: merged or not, remove", run: openWorktrees },
  { group: "app", id: "atlas", keys: "ctrl+shift+o", help: "atlas of the memory", run: () => atlasWindow.open() },
  { group: "app", id: "settings", keys: "ctrl+comma", help: "settings: accounts, memory, sessions, shortcuts", run: openSettings },
  { group: "app", id: "usage", keys: "f3", help: "usage: weekly limits, tokens by project and session", run: openUsage },
  { group: "app", id: "stats", keys: "f4", help: "stats: big numbers, graphs, records", run: openStats },
  { group: "app", id: "groups", keys: "f5", help: "groups and projects: what kindric gives a session", run: openGroups },
  { group: "app", id: "agents", keys: "f6", help: "agents: where each goes, and write them", run: () => agentsPage.open() },
  { group: "app", id: "workflows", keys: "f7", help: "workflows: blueprints, runs going, the last 30 days", run: () => workflowsPage.open() },
  { group: "app", id: "next-theme", keys: "ctrl+shift+e", help: "next theme", run: cycleTheme },
  { group: "app", id: "project-theme", keys: "ctrl+alt+e", help: "theme of this project: the next, then kindric's", run: cycleProjectTheme },
  { group: "app", id: "fold-bar", keys: "ctrl+shift+s", help: "hide the column of sessions, or show it", run: () => sidebar.toggle() },
  { group: "app", id: "help", keys: "f1", help: "what is left to set up, and these shortcuts", run: openHelp },
];
// Shortcut id → keys, for those changed in the settings.
let changedKeys = {};

// The keys a shortcut has before any change, on this system.
function defaultKeysOf(shortcut) {
  return MAC ? (shortcut.mac ?? shortcut.keys) : shortcut.keys;
}

// The keys of `shortcut` now.
function keysOf(shortcut) {
  return changedKeys[shortcut.id] ?? defaultKeysOf(shortcut);
}

function shortcutById(id) {
  return SHORTCUTS.find((shortcut) => shortcut.id === id);
}

// How the keys of the shortcut `id` are shown now: "Ctrl+P".
function keyText(id) {
  return shownKeys(keysOf(shortcutById(id)));
}

function helpOf(shortcut) {
  return typeof shortcut.help === "function" ? shortcut.help() : shortcut.help;
}

let SHORTCUT_KEYS = new Map();

function indexShortcuts() {
  SHORTCUT_KEYS = new Map(SHORTCUTS.map((shortcut) => [keysOf(shortcut), shortcut]));
}
// The default keys until settings.json is read.
indexShortcuts();

// What the settings window needs to show and change the shortcuts.
const shortcutSettings = {
  list: () =>
    SHORTCUTS.map((shortcut) => ({
      id: shortcut.id,
      group: shortcut.group,
      help: helpOf(shortcut),
      keys: keysOf(shortcut),
      shown: shownKeys(keysOf(shortcut)),
      changed: shortcut.id in changedKeys,
      fixed: keysOf(shortcut).includes("#"),
      isDefault: (keys) => keys === defaultKeysOf(shortcut),
    })),
  nameOf: (event) => shortcutName(event),
  shown: (keys) => shownKeys(keys),
  mac: MAC,
  // Saved first: a key that cannot be saved does not change.
  async set(id, keys) {
    await invoke("set_key", { id, keys });
    if (keys === null) delete changedKeys[id];
    else changedKeys[id] = keys;
    indexShortcuts();
  },
};

// How `event` is named in SHORTCUTS, Cmd playing Ctrl on a Mac; null when it holds the
// modifier left to the terminal (Ctrl on a Mac, Super elsewhere).
function shortcutName(event) {
  if (MAC ? event.ctrlKey : event.metaKey) return null;
  const control = MAC ? event.metaKey : event.ctrlKey;
  const modifiers = [control && "ctrl", event.shiftKey && "shift", event.altKey && "alt"].filter(Boolean);
  return [...modifiers, event.code.replace(/^(Key|Digit)/, "").toLowerCase()].join("+");
}

// The shortcut of `event`, its digit given to `run`; null for keys the terminal gets.
export function shortcutFor(event) {
  const name = shortcutName(event);
  if (name === null) return null;
  const digit = /\+([1-9])$/.exec(name);
  const shortcut = SHORTCUT_KEYS.get(digit ? name.replace(/[1-9]$/, "#") : name);
  if (!shortcut || (shortcut.when && !shortcut.when(event))) return null;
  return { ...shortcut, run: () => shortcut.run(digit ? Number(digit[1]) : undefined) };
}

const SHOWN = { "#": "1..9", ctrl: MAC ? "Cmd" : "Ctrl", bracketleft: "[", bracketright: "]", comma: "," };

// "ctrl+shift+#" → "Ctrl+Shift+1..9", "Cmd+Shift+1..9" on a Mac.
function shownKeys(keys) {
  return keys
    .split("+")
    .map((part) => SHOWN[part] ?? (part.length === 1 ? part.toUpperCase() : part[0].toUpperCase() + part.slice(1)))
    .join("+");
}

function openHelp() {
  const sections = [...new Set(SHORTCUTS.map((shortcut) => shortcut.group))].map((group) => {
    const section = element("section", "help-group");
    section.append(element("h2", "", group));
    for (const shortcut of SHORTCUTS.filter((entry) => entry.group === group)) {
      section.append(element("kbd", "", shownKeys(keysOf(shortcut))), element("span", "", helpOf(shortcut)));
    }
    return section;
  });
  document.getElementById("help-list").replaceChildren(...sections);
  if (welcome.lines === null) document.getElementById("help-checks").replaceChildren(element("li", "muted", "checking…"));
  document.getElementById("help").showModal();
  checkSetup();
}

// "ctrl+shift+t", "alt+3", "f2": how a shortcut is named in the trace.
function keyName(event) {
  const modifiers = [event.ctrlKey && "ctrl", event.metaKey && "meta", event.shiftKey && "shift", event.altKey && "alt"].filter(Boolean);
  const key = event.code.replace(/^(Key|Digit)/, "").toLowerCase();
  return [...modifiers, key].join("+");
}

function onKey(event) {
  const shortcut = shortcutFor(event);
  if (!shortcut) return;
  // A field of a pane ("find a file") copies and pastes by itself.
  if (shortcut.pane && (!document.activeElement?.closest("#panes") || document.activeElement.matches("input, select"))) return;
  event.preventDefault();
  if (document.querySelector("dialog[open]")) return;
  // The panes are not on screen: nothing to split or to close there.
  if (panes.covered !== null && shortcut.group === "panes") return;
  traced(`key ${keyName(event)}`, shortcut.run);
}

// A list of accounts asks Claude Code to trust a folder in the helper's window.
function trustFromList(account, directory, onClosed) {
  return askTrust(outbox, account, directory, onClosed);
}

// Before the panes: their first change already places the list of a project with no session.
const dialogLaunch = new AccountList(document.getElementById("quick-launch"), {
  labelsOf: accountLabels,
  onStart: startInProject,
  onForm: openFormFromList,
  onTrust: trustFromList,
});
const tabLaunch = new AccountList(document.getElementById("quick"), {
  labelsOf: accountLabels,
  onStart: startInProject,
  onForm: () => openNewSessionForm(),
  onTrust: trustFromList,
});
// The account of the full form: picked only, the session starts when the form is sent.
const newAccount = new AccountList(document.getElementById("new-account"), {
  labelsOf: accountLabels,
  onEnter: () => document.getElementById("new-form").requestSubmit(),
});

const overview = new Overview(document.getElementById("overview"), {
  onOpen: openSession,
  onAnswer: (request, answer) => invoke("answer_request", { sessionId: request.session_id, id: request.id, answer }),
  onType: typeAnswer,
  onPrompt: typePrompt,
  onDetail: (row) => invoke("session_detail", { account: row.account, sessionId: row.session_id }),
  onOpenFile: (file) => invoke("open_artifact", { project: file.project, group: file.group, name: file.name }).catch(setStatus),
  onProjectFigures: (tab) => invoke("project_figures", { project: tab.directory }),
  onChanges: (row) => changesWindow.open(row.account, row.short_id, row.label),
  onWorktrees: (tab) => worktreesWindow.open(tab.directory, tab.name),
  onArtifacts: openKept,
  thumbnailOf,
  onNewSession: (project) => openNewSession(project),
  onAddProject: openProjectForm,
  onSetInAll: (tab, shown) =>
    invoke("set_in_all", { tab: tab.id, inAll: shown })
      .then((state) => panes.render(state))
      .catch(setStatus),
  onSetup: openHelp,
  onSetAside: (request) => invoke("settle_request", { sessionId: request.session_id, id: request.id }),
});

// ui.js, the user's additions, run once approved (ui-code.js).
const followCode = followUiCode({ invoke, convertFileSrc, say: setStatus });

// Terminal output and the list of sessions, kept by Rust until taken (outbox.rs).
const outbox = new Outbox(() => invoke("take_outbox"), (view) => render(view), 1000, readUi);
const pulls = new Pulls({
  read: async (session, wanted) => {
    const directory = await sessionFolder(session, rowOf(session)?.directory ?? null);
    return invoke("session_pull", { account: session.account, shortId: session.short_id, directory, wanted });
  },
  onChange: (session) => {
    renderChips(lastView);
    panes.redrawPull(session);
  },
});

const panes = new Panes(document.getElementById("panes"), document.getElementById("tabs"), document.getElementById("overview"), {
  overviewTab: document.getElementById("overview-tab"),
  outbox,
  keyFilter: (event) => shortcutFor(event) === null,
  onChange: () => {
    render(lastView);
    followProjects();
    readControlFigures();
  },
  onError: setStatus,
  titleOf,
  isFinished,
  markOf,
  needsOf: needsCount,
  countsOf: (tabId) => countsOf(lastView.sessions.filter((row) => row.tab === tabId && inBar(row))),
  onTabChosen: () => sidebar.closeMenu(),
  progressOf: (key) => rowOf(key)?.progress ?? null,
  changedOf: (key) => rowOf(key)?.changed ?? null,
  awayOf: (key) => {
    const row = rowOf(key);
    return row && awayNow(row) ? `away until ${clockOf(row.away_until)}` : null;
  },
  onChangedClick: openChanges,
  imagesOf: (key) => rowOf(key)?.images ?? [],
  colorsOf: projectColorsOf,
  startedInOf: (key) => rowOf(key)?.directory ?? null,
  sessionIdOf: (key) => rowOf(key)?.session_id ?? null,
  // Another value when what the view `name` of the session shows may have changed.
  stampOf: (key, name) => {
    const row = rowOf(key);
    if (!row) return null;
    if (name === "files") return `${row.changed} ${row.state}`;
    if (name !== "artifacts") return "";
    const fresh = overview.artifactsOf(row.session_id).map((artifact) => artifact.name);
    return JSON.stringify([row.session_id, overview.keptCount(row.session_id), fresh]);
  },
  onProjectArtifacts: (key, project) => openArtifactsOf(rowOf(key) ?? key, project),
  pulls,
  onUncover: () => workPages.leave(),
});

// agents and workflows, shown in place of the sessions; the button of the one open is marked.
const workPages = new WorkPages({
  onShown: (root) => {
    for (const button of document.querySelectorAll("#bar [data-run]")) {
      if (root !== null && button.dataset.run === root.id) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
    }
    panes.cover(root);
  },
});

// Another value when the session may have done something to its pull request: at each change of
// state and, while it does not work, when it was last active, for a turn too short to be seen.
function pullStamp({ state, last_active }) {
  return state === "working" ? state : `${state} ${last_active}`;
}

// The pull requests of the sessions the panes of the tab show, read again when they are due.
function followPulls() {
  if (panes.state === null || !lastView.loaded) return;
  pulls.keepOnly((session) => rowOf(session) !== undefined || panes.viewOf(session) !== null);
  if (panes.state.overview || document.hidden) return;
  const shown = lastView.sessions.filter((row) => row.short_id && panes.viewOf(row) !== null);
  pulls.follow(shown.map((row) => ({ session: row, stamp: pullStamp(row), looked: panes.covered === null && panes.viewOf(row) === "pull", working: row.state === "working" })));
}

const sidebar = new Sidebar({
  onChosen: (folded) => invoke("set_bar_folded", { folded }).catch((error) => setStatus(`${error}`)),
  onFolded: () => chipTip.redraw(),
  onLeave: () => panes.state !== null && panes.focus(),
});

const artifactsWindow = new ArtifactsWindow(document.getElementById("artifacts"), {
  onError: setStatus,
  // Files moved or deleted there may be of the session shown.
  onClose: () => panes.readAgain("artifacts"),
});
const changesWindow = new ChangesWindow(document.getElementById("changes"));
const worktreesWindow = new WorktreesWindow(document.getElementById("worktrees"));
const atlasWindow = new AtlasWindow(document.getElementById("atlas"), { onError: setStatus, onDelegate: delegateToClaude });
// From the overview, every session is searched; from a tab, its sessions.
const historyWindow = new HistoryWindow(document.getElementById("history"), {
  search: (query, search) => invoke("search_history", { tab: panes.state === null || panes.state.overview ? null : panes.state.active, query, search }),
  sessionItem,
  choose,
});
// The name of a session of the list, null for one that is not there any more.
const labelOf = (account, session) => lastView.sessions.find((row) => row.account === account && row.session_id === session)?.label ?? null;
const usageWindow = new UsageWindow(document.getElementById("usage"), { labelOf });
const statsWindow = new StatsWindow(document.getElementById("stats"), { labelOf });
const groupsPage = new GroupsPage(document.getElementById("groups"), { view: () => ({ accounts: lastView.accounts, sessions: lastView.sessions }) });
const agentsPage = new AgentsPage(document.getElementById("agents"), workPages, { accounts: () => accountStatuses });
const workflowsPage = new WorkflowsPage(document.getElementById("workflows"), workPages, document.getElementById("workflows-going"), () => ({
  accounts: lastView.accounts,
  project: panes.state === null || panes.state.overview ? null : (panes.activeTab()?.project?.directory ?? null),
  labels: accountLabels,
}));
workflowsPage.start();
const additionWindow = new AdditionWindow(document.getElementById("addition"), { context: () => ({ accounts: lastView.accounts, sessions: lastView.sessions }) });
const pageEditWindow = new PageEditWindow(document.getElementById("page-edit"), {
  context: () => ({ sessions: lastView.sessions, covered: document.getElementById("addition").open }),
});
const settingsWindow = new SettingsWindow(document.getElementById("settings"), {
  outbox,
  shortcuts: shortcutSettings,
  onAccounts: (accounts) => (accountStatuses = accounts),
  onAtlas: () => atlasWindow.open((account, id) => lastView.sessions.find((row) => row.account === account && row.session_id === id)?.title ?? null),
  onUsage: openUsage,
  onStats: openStats,
  onGroups: openGroups,
  onTabs: (tabs) => panes.render(tabs),
});

// The settings show which logins to renew: the lasting notice has said what it had to.
function openSettings() {
  status.lasting = "";
  renderStatus();
  settingsWindow.open();
}

const sessionDirectory = directoryField("new-form");
const projectDirectory = directoryField("project-form");

const quick = document.getElementById("quick");
const projectMenu = document.getElementById("project-menu");
keepKeyboard(window, {
  shown: () => panes.state !== null && panes.onScreen(panes.state.active) && !document.querySelector("dialog[open]"),
  // The list of accounts of a project with no session, the menu of the projects, and the terminal,
  // the files or the artifacts shown in place of the session.
  holders: () => [quick, projectMenu, panes.active().openView()].filter((holder) => holder !== null && !holder.hidden),
  give: () => (quick.hidden ? panes.focus() : quick.focus()),
});
document.addEventListener("keydown", onKey);
window.addEventListener("focus", checkOnReturn);
// Each button of the column runs a shortcut, and names its keys: read at each hover, as they can
// change in the settings.
for (const button of document.querySelectorAll("#bar [data-run]")) {
  const shortcut = shortcutById(button.dataset.run);
  button.addEventListener("click", () => shortcut.run());
  button.addEventListener("mouseenter", () => (button.title = `${button.getAttribute("aria-label") ?? button.textContent} (${keyText(shortcut.id)})`));
}
document.getElementById("add-project").addEventListener("click", () => sidebar.closeMenu());
document.getElementById("new-form").addEventListener("submit", startNewSession);
document.getElementById("project-form").addEventListener("submit", addProject);
document.getElementById("rename-form").addEventListener("submit", renameSession);
document.getElementById("away-form").addEventListener("submit", setAway);
document.getElementById("hide-form").addEventListener("submit", hideSession);
document.getElementById("hide-cancel").addEventListener("click", () => document.getElementById("confirm-hide").close());
document.getElementById("helper-done").addEventListener("click", () => document.getElementById("helper").close());
document.getElementById("picker-query").addEventListener("input", filterPicker);
document.getElementById("picker-query").addEventListener("keydown", onPickerKey);
for (const dialog of document.querySelectorAll("dialog")) {
  dialog.addEventListener("close", () => {
    panes.focus();
    placeWelcome();
  });
}

// A key pressed in a dialog that closes it (Escape, Enter in its form) gives the keyboard back to
// the pane at once, and WebKitGTK then sends the key's keypress there: xterm would pass it on to
// Claude Code, and an Escape stops its turn. That keypress stays out of the terminal. Seen in the
// trace: keydown in the dialog, keypress on the pane's textarea. The menu of the projects and the
// pages of #work close the same way.
let pressedIn = null;
document.addEventListener(
  "keydown",
  (event) => {
    const place = event.target instanceof Element ? event.target.closest("dialog, #project-place, .page") : null;
    // A page drawn again leaves the focus on the body.
    pressedIn = place ?? (event.target === document.body ? panes.covered : null);
  },
  true,
);
document.addEventListener(
  "keypress",
  (event) => {
    if (pressedIn && !pressedIn.contains(event.target)) {
      event.preventDefault();
      event.stopPropagation();
      note(`keypress ${event.key} from ${pressedIn.id} kept out of ${event.target.closest?.(".pane") ? "a pane" : "the page"}`);
    }
  },
  true,
);

// xterm measures its cells with the font it is given: it must be loaded first.
await Promise.all([document.fonts.load('400 13px "JetBrains Mono"'), document.fonts.load('700 13px "JetBrains Mono"')]);
await startTrace();
// Before the first terminal, which takes its colors when created.
const savedSettings = await invoke("settings");
currentTheme = themeNamed(savedSettings.theme) ?? "ink";
changedKeys = savedSettings.keys ?? {};
indexShortcuts();
sidebar.restore(savedSettings.bar_folded ?? false);
// A project may show in the custom theme even when the window does not.
customColors = await invoke("custom_theme").catch(() => null);
try {
  await showTheme(currentTheme);
} catch (error) {
  setStatus(`theme ${currentTheme}: ${error}`);
}
await readUi(false);
await listen("pane-ended", (event) => panes.ended(event.payload));
await listen("terminal-ended", (event) => panes.terminalEnded(event.payload));
await listen("tabs", (event) => panes.render(event.payload));
// Rust rings once until the outbox is taken from: what it rang for before this line is taken here.
window.kindricOutbox = () => outbox.collect();
outbox.collect();
// Tauri takes files dropped on the window itself and gives their paths here, at a place in
// physical pixels.
await listen("tauri://drag-drop", ({ payload }) => {
  if (document.querySelector("dialog[open]") || panes.covered !== null || !payload.paths?.length) return;
  const ratio = window.devicePixelRatio || 1;
  panes.dropFiles(payload.paths, payload.position.x / ratio, payload.position.y / ratio);
});
await panes.load();
new UpdateBadge(document.getElementById("update"), document.getElementById("brand"), document.getElementById("update-list")).start();
render(await invoke("current_list"));
// The ages of the sessions.
setInterval(() => renderChips(lastView), 60000);
setInterval(readRequests, 1000);
setInterval(readAdditions, 1000);
setInterval(readPageEdits, 1000);
setInterval(readNewArtifacts, 1000);
setInterval(readControlFigures, 5000);
setInterval(followPulls, 5000);
readNewArtifacts();
readAccountStatuses();
// Since the page started loading.
mark("page ready", 0);
