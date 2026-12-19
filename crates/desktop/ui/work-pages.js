// The pages that take the place of the sessions in the window: agents (F6) and workflows (F7). One
// at a time. A page stays until the user goes back to the sessions (Escape at its first level) or
// chooses a session, a project or the overview in the column (panes.js, `uncover`).

export class WorkPages {
  // `onShown(root)`: the page now in place of the sessions, or null for none.
  constructor({ onShown }) {
    this.onShown = onShown;
    this.current = null;
  }

  // Makes `root`, a section of #work, one of the pages. `onLeft()`: it was left, whatever the way.
  add(root, onLeft = () => {}) {
    const pages = this;
    return {
      root,
      onLeft,
      get isOpen() {
        return pages.current === this;
      },
      show() {
        pages.show(this);
      },
      close() {
        if (this.isOpen) pages.leave();
      },
    };
  }

  // Shown before it is told: what the page draws next can be measured and get the focus.
  show(page) {
    if (this.current === page) return;
    const left = this.current;
    this.current = page;
    page.root.hidden = false;
    if (left) {
      left.root.hidden = true;
      left.onLeft();
    }
    this.onShown(page.root);
  }

  // Back to the sessions.
  leave() {
    const left = this.current;
    if (!left) return;
    this.current = null;
    left.root.hidden = true;
    left.onLeft();
    this.onShown(null);
  }
}

// Whether a page gets `event`, a key pressed anywhere in the window: not while a window is over it,
// nor for the column, whose menu closes with Escape too. A row drawn again leaves the focus on the
// body: the key is then the page's.
export function forPage(page, event, document) {
  if (!page.isOpen || event.defaultPrevented || document.querySelector("dialog[open]")) return false;
  return event.target === document.body || page.root.contains(event.target);
}
