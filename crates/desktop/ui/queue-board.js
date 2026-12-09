// What needs the user, one request at a time in the middle of the control center (decisions 741,
// 743, 745): the order they come in, the round being handled, what an answer said. No DOM here.

import { permissionText } from "./overview-board.js";

// How long an answer waits in the page before it leaves, so that z takes it back.
export const UNDO_SECONDS = 5;

// How long the keys that answer wait (decision 748): after the request in the middle changed by
// itself (answered in its session, its hook gone), and after an answer sent, so that a key typed
// twice does not answer the next request.
export const KEYS_QUIET_MS = { changed: 1000, sent: 300 };

// `requests` (overview.rs's Request) oldest first, those put off with « later » (`later`, request
// ids in the order they were put off) at the end.
export function queueOf(requests, later = []) {
  const rank = (request) => later.indexOf(request.id);
  return [...requests].sort((a, b) => {
    const putOff = rank(a) - rank(b);
    if (rank(a) >= 0 || rank(b) >= 0) {
      if (rank(a) < 0) return -1;
      if (rank(b) < 0) return 1;
      return putOff;
    }
    return a.asked_at - b.asked_at || a.id.localeCompare(b.id);
  });
}

// The requests of the round being handled: every one seen since nothing waited, in the order
// they came, the new ones of `waiting` added. An empty queue ends the round.
export function nextRound(round, waiting) {
  if (waiting.length === 0) return [];
  const known = new Set(round.map((request) => request.id));
  return [...round, ...waiting.filter((request) => !known.has(request.id))];
}

// The requests of `round` no longer waiting: handled, here or in their session.
export function handledOf(round, waiting) {
  const still = new Set(waiting.map((request) => request.id));
  return round.filter((request) => !still.has(request.id));
}

// What an answer says, short, for the line that can take it back and for « then ».
export function saidOf(answer) {
  switch (answer.kind) {
    case "allow":
      return "allowed";
    case "deny":
      return "denied";
    case "choices":
      return Object.values(answer.answers ?? {})
        .map((value) => (Array.isArray(value) ? value.join(", ") : `${value}`))
        .join(" · ");
    case "text":
      return answer.text ?? "";
    default:
      return "";
  }
}

// What a request asks, in one line: its question, or the command it wants to run.
export function askedLine(request) {
  if (request.kind === "permission") {
    const { text } = permissionText(request);
    return `wants to run ${text}`;
  }
  if (request.kind === "question") {
    const first = Array.isArray(request.questions) ? request.questions[0] : null;
    return first?.question ?? "asks a question";
  }
  return request.question ?? "";
}

// Whether « not a question » may set `request` aside: only one no hook waits for (a question taken
// from a reply, or a `kindric ask`); a permission or an AskUserQuestion would leave its hook stuck.
export function canSetAside(request) {
  return request.kind === "ask";
}

// What a digit key picks in `request`, an AskUserQuestion of one question: `key` "1" is the first
// option, the digit after the last one « Other… » (`{ question, other: true }`); none for another
// key, another kind, or several questions (picked with the mouse).
export function choiceOfKey(request, key) {
  if (request.kind !== "question" || !Array.isArray(request.questions) || request.questions.length !== 1) return null;
  const number = Number.parseInt(key, 10);
  const question = request.questions[0];
  const options = question.options ?? [];
  if (!Number.isInteger(number) || `${number}` !== key || number < 1 || number > options.length + 1) return null;
  if (number === options.length + 1) return { question: question.question, other: true };
  return { question: question.question, label: options[number - 1].label, multiSelect: Boolean(question.multiSelect) };
}
