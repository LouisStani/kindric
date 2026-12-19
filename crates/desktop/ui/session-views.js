// What a pane shows of a session (decision 845): the session itself, its terminal, its files, its
// artifacts or its pull request. Each session has its own: which one is open and where it was in it stay with the
// session while its pane shows another one, and come back with it. Kept in memory only.

// A view is drawn by its module (shell-view.js, files-view.js, artifacts-view.js,
// pull-view.js): `element`, show(), focus(), paint(colors), dispose(), and hide() when it has to know it is left. With `stays`,
// it is kept as it is while no pane shows its session.

function keyOf({ account, short_id }) {
  return `${account}/${short_id}`;
}

export class SessionViews {
  constructor() {
    this.sessions = new Map();
  }

  // The same object each time for one session: `name` is the view open, `views` those made,
  // `stamps` what each was last read for.
  of(session) {
    const key = keyOf(session);
    if (!this.sessions.has(key)) {
      this.sessions.set(key, { session: { account: session.account, short_id: session.short_id }, name: "session", views: new Map(), stamps: new Map() });
    }
    return this.sessions.get(key);
  }

  // Lets go of the sessions `needed(session)` refuses: gone from the list, and from the panes.
  keepOnly(needed) {
    for (const [key, { session, views }] of this.sessions) {
      if (needed(session)) continue;
      for (const view of views.values()) view.dispose();
      this.sessions.delete(key);
    }
  }
}

// Whether `stamp` says that what the view `name` shows may have changed since it was last told.
export function moved(kept, name, stamp) {
  const before = kept.stamps.get(name);
  kept.stamps.set(name, stamp);
  return before !== undefined && before !== stamp;
}

// The view a session opens on: itself when it is opened from the overview, when it asks something,
// and when its pane already has the keys (its chip is the way back); else null, the one it was left on.
export function viewToOpen({ fromOverview, asks, active }) {
  return fromOverview || asks || active ? "session" : null;
}

// A node taken out of the page loses its place: gives back a function that puts every part of
// `element` where it was scrolled to.
export function followScroll(element) {
  const places = new Map();
  element.addEventListener("scroll", ({ target }) => places.set(target, [target.scrollLeft, target.scrollTop]), true);
  return () => {
    for (const [node, [left, top]] of places) {
      if (!element.contains(node)) places.delete(node);
      else {
        node.scrollLeft = left;
        node.scrollTop = top;
      }
    }
  };
}
