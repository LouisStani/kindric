// What the pull request of a session says (pull-view.js, and its line in the column), without the
// page: the words, the times, and when to read GitHub again. `answer` is what Rust's
// `session_pull` gives (pull.rs).

import { ageText } from "./overview-board.js";

// Between two readings, in milliseconds: while something runs or the page is looked at, and else.
const SOON = 30_000;
const LATER = 120_000;
// The session changes state several times in a row.
const APART = 10_000;

const CHECK_WORDS = ["failed", "running", "waiting", "passed", "skipped"];
export const CHECK_SIGNS = { failed: "✕", running: "", waiting: "", passed: "✓", skipped: "–" };
const REVIEW_WORDS = { approved: "approved", changes_requested: "asked for changes", commented: "commented", dismissed: "dismissed" };

// Whether the pull request of a session a pane shows is to be read again. `entry` is what was read
// (pulls.js), `stamp` changes when the session may have changed it, `looked` while its page shows.
export function due(entry, { stamp, looked, working }, now) {
  if (!entry) return true;
  if (entry.reading || now - entry.at < APART) return false;
  if (entry.stamp !== stamp) return true;
  const { type, pull } = entry.answer;
  // The user installs gh or signs in, then asks again.
  if (type === "missing" || type === "signed_out") return false;
  if (type === "no_pull") return (looked || working) && now - entry.at >= (looked ? SOON : LATER);
  if (type === "found" && settled(pull)) return false;
  const runs = type === "found" && pull.checks.some((check) => check.state === "running" || check.state === "waiting");
  return now - entry.at >= (looked || runs ? SOON : LATER);
}

export function settled(pull) {
  return pull.state === "merged" || pull.state === "closed";
}

// One word for all its checks: the first that needs a look; null without checks.
export function checksState(pull) {
  return CHECK_WORDS.find((state) => state !== "skipped" && pull.checks.some((check) => check.state === state)) ?? null;
}

// What its line in the column says: its number, with how its checks go, or how it ended.
export function pullSide(answer) {
  if (answer?.type !== "found") return null;
  const { pull } = answer;
  return settled(pull) ? { text: `#${pull.number} ${pull.state}`, checks: null } : { text: `#${pull.number}`, checks: checksState(pull) };
}

export function headText(pull) {
  return `${pull.state} · #${pull.number} · ${pull.branch} into ${pull.base}`;
}

export function counted(count, name) {
  return `${count} ${name}${count === 1 ? "" : "s"}`;
}

// "1 failed · 2 passed"
export function checksText(checks) {
  const counts = CHECK_WORDS.map((state) => [checks.filter((check) => check.state === state).length, state]);
  return counts.filter(([count]) => count > 0).map(([count, state]) => `${count} ${state}`).join(" · ");
}

// The name of a check, after the one of its workflow when another has the same name.
export function checkName(check, checks) {
  const twice = checks.some((other) => other !== check && other.name === check.name && other.workflow !== check.workflow);
  return twice && check.workflow ? `${check.workflow} / ${check.name}` : check.name;
}

export function reviewsText(pull) {
  const said = (state) => pull.reviews.filter((review) => review.state === state).length;
  const parts = [
    [pull.threads.length, "to answer"],
    [said("changes_requested"), said("changes_requested") === 1 ? "asks for changes" : "ask for changes"],
    [said("approved"), "approved"],
  ];
  return parts.filter(([count]) => count > 0).map(([count, text]) => `${count} ${text}`).join(" · ");
}

export function reviewHead(review) {
  return `${review.author} ${REVIEW_WORDS[review.state] ?? review.state}`;
}

export function threadPlace(thread) {
  return thread.line === null ? thread.path : `${thread.path}:${thread.line}`;
}

// How long ago an ISO date was, at `now` (milliseconds).
export function agoText(date, now) {
  return ageText(Date.parse(date) / 1000, now / 1000);
}

// How long a check took, or has been running; "" when GitHub does not say.
export function tookText(check, now) {
  const start = Date.parse(check.started ?? "");
  const end = check.ended ? Date.parse(check.ended) : check.state === "running" ? now : NaN;
  if (Number.isNaN(start) || Number.isNaN(end) || check.state === "skipped") return "";
  const seconds = Math.max(Math.round((end - start) / 1000), 0);
  const two = (number) => `${number}`.padStart(2, "0");
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes}m ${two(seconds % 60)}s` : `${Math.floor(minutes / 60)}h ${two(minutes % 60)}m`;
}

// Why there is no pull request to show: a sentence, then what to run, if anything can be done.
export function absence(answer) {
  if (answer.type === "missing") {
    const install = answer.install.startsWith("https://") ? { link: answer.install } : { command: answer.install };
    return {
      text: "Pull requests are read with gh, GitHub's own program. It is not installed.",
      steps: [{ name: "install it", ...install }, { name: "sign in", command: "gh auth login" }],
    };
  }
  if (answer.type === "signed_out") return { text: "gh is installed, but not signed in to GitHub.", steps: [{ name: "sign in", command: "gh auth login" }] };
  if (answer.type === "failed") return { text: `GitHub could not be read: ${answer.message}`, steps: [] };
  const where = answer.branch === null ? "" : ` for the branch ${answer.branch}`;
  return { text: `No pull request${where} yet. Once the session opens one, it shows here.`, steps: [] };
}
