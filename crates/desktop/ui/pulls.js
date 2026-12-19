// The pull requests of the sessions, read by Rust with `gh`: what was last read of each, shared by
// its line in the column and its page. Kept in memory only.

import { due } from "./pull-board.js";

function keyOf({ account, short_id }) {
  return `${account}/${short_id}`;
}

export class Pulls {
  // `read(session, wanted)` gives the answer of `session_pull`, `onChange(session)` is told when
  // what is kept of it changed.
  constructor({ read, onChange, now = Date.now }) {
    this.read = read;
    this.onChange = onChange;
    this.now = now;
    this.entries = new Map();
  }

  // `{ answer, at, stamp, reading, wanted, problem }`, or undefined before the first reading.
  // `problem` is why the last reading failed, when `answer` is an earlier one.
  of(session) {
    return this.entries.get(keyOf(session));
  }

  // Reads those that are due among `shown`: `{ session, stamp, looked, working }`.
  follow(shown) {
    for (const { session, ...state } of shown) {
      if (due(this.of(session), state, this.now())) this.refresh(session, state.stamp);
    }
  }

  // Shows another pull request of the session, from its address.
  choose(session, url) {
    const entry = this.of(session);
    if (!entry) return;
    entry.wanted = url;
    // The one being read is not the one wanted any more.
    entry.asked += 1;
    entry.reading = false;
    this.refresh(session);
  }

  async refresh(session, stamp = this.of(session)?.stamp) {
    const key = keyOf(session);
    let entry = this.entries.get(key);
    if (entry?.reading) return;
    if (!entry) {
      entry = { session: { account: session.account, short_id: session.short_id }, answer: null, at: 0, wanted: null, problem: null, asked: 0 };
      this.entries.set(key, entry);
    }
    entry.stamp = stamp;
    entry.reading = true;
    entry.at = this.now();
    const asked = ++entry.asked;
    this.onChange(session);
    let answer;
    try {
      answer = await this.read(session, entry.wanted);
    } catch (error) {
      answer = { type: "failed", message: `${error instanceof Error ? error.message : error}` };
    }
    if (asked !== entry.asked) return;
    entry.reading = false;
    entry.at = this.now();
    // Offline for a moment: what was read stays.
    const kept = answer.type === "failed" && entry.answer?.type === "found";
    entry.problem = kept ? answer.message : null;
    if (!kept) entry.answer = answer;
    this.onChange(session);
  }

  // Forgets the sessions `needed(session)` refuses.
  keepOnly(needed) {
    for (const [key, { session }] of this.entries) if (!needed(session)) this.entries.delete(key);
  }
}
