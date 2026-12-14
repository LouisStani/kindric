// What the Workflows page (F7, workflows-page.js) says of blueprints and runs, with no DOM: how a
// blueprint starts, its nodes in a row, a run's global stage (decision 795: never its sessions),
// and the history of the last 30 days. Read from the commands of crates/desktop/src/flows.rs.

export const VIEWS = ["blueprints", "running", "history"];

// The short name of each kind of node (Kind of crates/flows/src/blueprint.rs), in a row of chips.
export const KIND_LABELS = { start: "start", agent: "agent", api: "api", command: "cmd", condition: "if", notify: "notify", git: "git" };

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const DAY_NAMES = { mon: "Mon", tue: "Tue", wed: "Wed", thu: "Thu", fri: "Fri", sat: "Sat", sun: "Sun" };

function two(number) {
  return String(number).padStart(2, "0");
}

// The last folder of a path, for a project.
export function folderName(path) {
  const parts = String(path ?? "").split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? "";
}

// « today 08:00 », « yesterday 22:41 », « Dec 7 07:00 », in local time; `seconds` since the epoch.
export function when(seconds, now = Date.now()) {
  const date = new Date(seconds * 1000);
  const time = `${two(date.getHours())}:${two(date.getMinutes())}`;
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const day = new Date(date);
  day.setHours(0, 0, 0, 0);
  const days = Math.round((today - day) / 86400000);
  if (days === 0) return `today ${time}`;
  if (days === 1) return `yesterday ${time}`;
  return `${MONTHS[date.getMonth()]} ${date.getDate()} ${time}`;
}

// « 41 min », « 3 h 10 », « 2 d »; « under a minute » below 60 s.
export function duration(seconds) {
  const minutes = Math.floor(Math.max(seconds, 0) / 60);
  if (minutes < 1) return "under a minute";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return minutes % 60 ? `${hours} h ${two(minutes % 60)}` : `${hours} h`;
  return `${Math.floor(hours / 24)} d`;
}

function kindOf(node) {
  return node?.kind in KIND_LABELS ? node.kind : "command";
}

// The Start node of a blueprint, or null.
export function startOf(blueprint) {
  return (blueprint?.nodes ?? []).find((node) => node.kind === "start") ?? null;
}

// The nodes of a checked blueprint ({ blueprint, order }) in the order a run meets them.
export function chain(checked) {
  const nodes = checked?.blueprint?.nodes ?? [];
  const order = checked?.order ?? nodes.map((node) => node.id);
  return order.map((id) => nodes.find((node) => node.id === id)).filter(Boolean).map((node) => ({ id: node.id, title: node.title, kind: kindOf(node) }));
}

function daysText(days) {
  const sorted = DAYS.filter((day) => days.includes(day));
  if (sorted.length === 7) return "every day";
  if (sorted.join() === "mon,tue,wed,thu,fri") return "weekdays";
  if (sorted.join() === "sat,sun") return "weekends";
  return sorted.map((day) => DAY_NAMES[day]).join(", ");
}

// « weekdays 08:00 », « every 15 min ».
export function scheduleText(schedule) {
  const every = schedule?.when ?? {};
  if (every.every === "minutes") return `every ${every.minutes} min`;
  return `${daysText(every.days ?? [])} ${(every.times ?? []).join(", ")}`.trim();
}

const EVENTS = { session_done: "a session's turn ends", pr_opened: "PR opened" };

// How a blueprint starts, in two lines: `line` (its schedules, its events, else by hand) and
// `detail` (what happens to a missed schedule, the projects listened to, else its inputs).
export function startsOf(blueprint) {
  const start = startOf(blueprint);
  const schedules = start?.schedules ?? [];
  const events = start?.events ?? [];
  const inputs = (start?.inputs ?? []).map((input) => input.name);
  const parts = [];
  const details = [];
  if (schedules.length) {
    parts.push(scheduleText(schedules[0]) + (schedules.length > 1 ? ` +${schedules.length - 1}` : ""));
    details.push(schedules[0].missed === "skip" ? "missed: skipped" : "missed: runs once at next start");
  }
  if (events.length) {
    parts.push(`event: ${[...new Set(events.map((listen) => EVENTS[listen.on] ?? listen.on))].join(", ")}`);
    details.push([...new Set(events.map((listen) => folderName(listen.project)))].join(", "));
  }
  if (!parts.length) {
    return { line: "by hand or by an agent", detail: inputs.length ? `inputs: ${inputs.join(", ")}` : "no inputs" };
  }
  return { line: parts.join(" · "), detail: details.join(" · ") };
}

// The run rows of one blueprint, latest first, as `workflow_runs` gives them.
export function runsOf(runs, id) {
  return (runs ?? []).filter((row) => row.blueprint === id);
}

// How many runs of a blueprint go, or wait for the service to start them.
export function runningCount(listing, id) {
  const going = runsOf(listing?.runs, id).filter((row) => !row.ended).length;
  return going + (listing?.waiting ?? []).filter((launch) => launch.blueprint === id).length;
}

// How many runs go or wait: the badge of the bar.
export function goingCount(listing) {
  return (listing?.runs ?? []).filter((row) => !row.ended).length + (listing?.waiting ?? []).length;
}

// The state of one node of a run, for its box: done, running, waiting, stopped, or none (not
// reached yet).
export function boxState(stage) {
  return stage?.state?.state ?? "none";
}

// A run's global stage, as a line of the « running » view shows it: a box per node in the order
// the run meets them, `head` (« 3/7 · Fix the top issue »), and badges: the pass of a node met
// again, an agent waiting (its account at its limit) and when it resumes, a node that sent the run
// back for what it lacked. No « failed », no « waits for you » (decisions 792, 793).
export function stage(row, now = Date.now()) {
  const nodes = row?.nodes ?? [];
  const boxes = nodes.map((node) => ({ id: node.id, title: node.title, state: boxState(node), pass: node.pass }));
  const done = boxes.filter((box) => box.state === "done").length;
  const count = `${done}/${nodes.length}`;
  const badges = [];
  if (row?.ended) return { boxes, done, total: nodes.length, head: `${count} · ${endText(row.ended)}`, badges };
  const current = nodes.filter((node) => ["running", "waiting"].includes(boxState(node)));
  for (const node of nodes) {
    if (node.missing) badges.push({ kind: "back", text: `${node.title} lacks ${node.missing}` });
  }
  for (const node of current) {
    if (node.pass > 1) badges.push({ kind: "pass", text: current.length > 1 ? `${node.title} pass ${node.pass}` : `pass ${node.pass}` });
    if (node.state.state === "waiting") badges.push({ kind: "waiting", text: `${node.state.why} · resumes ${when(node.state.until, now)}` });
  }
  const where = current.length ? current.map((node) => node.title).join(", ") : nodes.some((node) => node.pass > 0) ? "moving on" : "starting";
  return { boxes, done, total: nodes.length, head: `${count} · ${where}`, badges };
}

// Who or what started a run, in a few words.
export function startedByText(by) {
  switch (by?.by) {
    case "hand":
      return "by hand";
    case "session":
      return `session ${String(by.session).slice(0, 8)}`;
    case "schedule":
      return by.late ? "schedule · missed, ran at start" : "schedule";
    case "event":
      return `event: ${by.what}`;
    default:
      return "";
  }
}

export function endText(ended) {
  if (!ended) return "going";
  return ended.end === "stopped" ? "stopped by you" : "finished";
}

// How long a run took, or has gone for.
export function lasted(row, now = Date.now()) {
  const end = row?.ended ? row.ended.at : Math.floor(now / 1000);
  return duration(end - row.started);
}

// What a run gave, in one line: its fields, last node first, at most `most`.
export function gaveText(row, most = 3) {
  const gave = [...(row?.gave ?? [])].reverse();
  const shown = gave.slice(0, most).map((one) => `${one.name} ${one.value.replace(/\s+/g, " ")}`);
  if (gave.length > most) shown.push(`+${gave.length - most}`);
  return shown.join(" · ");
}

export const HISTORY_DAYS = 30;

// The runs that ended in the last 30 days, latest first: the history (decision 796-10).
export function history(listing, now = Date.now()) {
  const since = Math.floor(now / 1000) - HISTORY_DAYS * 86400;
  return (listing?.runs ?? []).filter((row) => row.ended && row.ended.at >= since);
}

// The projects of some rows, by folder name, sorted, once each: the filter of a view.
export function projectsOf(rows) {
  return [...new Set(rows.map((row) => row.project))].sort((one, other) => folderName(one).localeCompare(folderName(other)));
}

// The last run of a blueprint (going or ended), or null.
export function lastRun(listing, id) {
  return runsOf(listing?.runs, id)[0] ?? null;
}

// Rows matching a search, by the blueprint's name or description.
export function matching(blueprints, search) {
  const words = String(search ?? "").toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return blueprints;
  return blueprints.filter((checked) => {
    const text = `${checked.blueprint.name} ${checked.blueprint.description ?? ""}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}
