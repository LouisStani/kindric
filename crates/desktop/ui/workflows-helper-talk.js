// What the Helper panel of the editor shows of a talk with a blueprint's helper (decision 811):
// pure, so that node --test reads it. The panel itself is workflows-helper.js.

// Each message of `talk` as the panel writes it: who speaks, and what. The account is the one
// chosen under the talk: a message does not keep the account it was said on.
export function talkLines(talk) {
  return (talk?.messages ?? []).map((message) => ({
    from: message.from,
    who: message.from === "user" ? null : message.from,
    text: message.text,
  }));
}

// The account the helper works on: the one of the talk when it still exists, else the first.
export function accountFor(talk, accounts) {
  if (talk?.account && accounts.includes(talk.account)) return talk.account;
  return accounts[0] ?? "";
}

// The names of the accounts of the bar's view, in its order, each once.
export function accountNames(accounts) {
  return [...new Set((accounts ?? []).map((account) => (typeof account === "string" ? account : account?.name)).filter(Boolean))];
}

// The line under the head: what the helper does now, or what the last check found.
export function helperState(view, failed) {
  if (failed) return { text: failed, wrong: true };
  if (view?.working) return { text: "answering… the blueprint is locked until it is done", wrong: false };
  const problems = view?.talk?.problems ?? [];
  if (problems.length > 0) return { text: `last check: ${problems.length} problem${problems.length === 1 ? "" : "s"}`, wrong: true };
  return { text: "", wrong: false };
}

// Whether the blueprint saved differs from the one in the editor, places of nodes included.
export function differs(shown, saved) {
  return JSON.stringify(shown) !== JSON.stringify(saved);
}

// What a change of account means: a new session, said before the next message.
export function switchNote(talk, account) {
  if (!talk?.session || !talk.account || talk.account === account) return "";
  return `On ${account}, the helper starts a new session: it does not see this talk.`;
}
