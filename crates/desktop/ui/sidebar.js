// The column of sessions: what each line says, the menu that chooses the project, and whether the
// column is folded. The lines themselves are drawn by app.js, the projects by panes.js.

import { stateWords, tabMark } from "./chips.js";

// How long ago `seconds` (Unix) was, as short as it gets; "" when not known.
export function ageOf(seconds, now) {
  if (seconds === null || seconds === undefined) return "";
  const minutes = Math.floor(Math.max(now / 1000 - seconds, 0) / 60);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  if (minutes < 24 * 60) return `${Math.floor(minutes / 60)}h`;
  return `${Math.floor(minutes / (24 * 60))}d`;
}

// The second line of a session: what it asks, else its account and what it does.
export function aboutOf(session) {
  if (!session.short_id) return `${session.account} · in another terminal`;
  if (session.asks) return session.waiting_for ? `asks: ${session.waiting_for}` : "asks you";
  return `${session.account} · ${(!session.finished && session.progress) || stateWords(session)}`;
}

// How many sessions of a project need the user, and how many work.
export function countsOf(sessions) {
  return {
    need: sessions.filter((session) => tabMark(session) !== null).length,
    working: sessions.filter((session) => session.short_id && tabMark(session) === null && session.state === "working").length,
  };
}

// "2 need you", as the overview's line says it.
export function needText(count) {
  return `${count} ${count === 1 ? "needs" : "need"} you`;
}

// A narrow window folds the column whatever was chosen, until it is opened there. `state`:
// `chosen` (kept in settings.json), `narrow`, `openedNarrow`.
export function isFolded({ chosen, narrow, openedNarrow }) {
  return narrow ? !openedNarrow : chosen;
}

// `state` once the user folds the column or opens it. What is done in a narrow window is not a
// choice for the wide ones.
export function toggled(state) {
  return state.narrow ? { ...state, openedNarrow: !state.openedNarrow } : { ...state, chosen: !state.chosen };
}

// Below this width, the column would leave too little to the session.
const NARROW = "(max-width: 900px)";

export class Sidebar {
  // `onChosen(folded)` keeps the choice; `onFolded()` follows the column folded or opened;
  // `onLeave()` gives the keyboard back to the session.
  constructor({ onChosen, onFolded, onLeave }) {
    this.onChosen = onChosen;
    this.onFolded = onFolded;
    this.onLeave = onLeave;
    this.show = document.getElementById("bar-show");
    this.place = document.getElementById("project-place");
    this.select = document.getElementById("project-select");
    this.name = document.getElementById("project-name");
    this.menu = document.getElementById("project-menu");
    const narrow = window.matchMedia(NARROW);
    this.state = { chosen: false, narrow: narrow.matches, openedNarrow: false };
    narrow.addEventListener("change", () => this.set({ ...this.state, narrow: narrow.matches, openedNarrow: false }));
    this.show.addEventListener("click", () => this.toggle());
    this.select.addEventListener("click", () => (this.menu.hidden ? this.openMenu() : this.leaveMenu()));
    this.place.addEventListener("keydown", (event) => this.onMenuKey(event));
    document.addEventListener("mousedown", (event) => {
      if (!this.place.contains(event.target)) this.closeMenu();
    });
    this.set(this.state);
  }

  // What settings.json kept, at start.
  restore(chosen) {
    this.set({ ...this.state, chosen });
  }

  set(state) {
    this.state = state;
    const folded = isFolded(state);
    document.body.classList.toggle("bar-folded", folded);
    this.show.hidden = !folded;
    if (folded) this.closeMenu();
    this.onFolded();
  }

  toggle() {
    const before = this.state;
    this.set(toggled(before));
    if (this.state.chosen !== before.chosen) this.onChosen(this.state.chosen);
    this.onLeave();
  }

  // The project shown, and what a folded column must not hide: that something waits for the user
  // (`waits`, in words, else "").
  render(name, waits) {
    this.name.textContent = name;
    this.show.classList.toggle("waits", Boolean(waits));
    this.show.title = waits ? `show the sessions: ${waits}` : "show the sessions";
  }

  openMenu() {
    this.menu.hidden = false;
    this.select.setAttribute("aria-expanded", "true");
    (this.menu.querySelector(".tab.active") ?? this.menu.querySelector("button")).focus();
  }

  closeMenu() {
    this.menu.hidden = true;
    this.select.setAttribute("aria-expanded", "false");
  }

  leaveMenu() {
    this.closeMenu();
    this.onLeave();
  }

  onMenuKey(event) {
    if (this.menu.hidden) return;
    if (event.key === "Escape") {
      event.preventDefault();
      this.leaveMenu();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const choices = [...this.menu.querySelectorAll("button")];
      const step = event.key === "ArrowDown" ? 1 : -1;
      const at = choices.indexOf(document.activeElement);
      const next = at === -1 ? (step > 0 ? 0 : choices.length - 1) : (at + step + choices.length) % choices.length;
      choices[next].focus();
    }
  }
}
