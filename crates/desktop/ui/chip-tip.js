// The tip of a session's chip, shown while the pointer is on it. The bar makes its chips again at
// each change of a session, which happens all the time while one works: the tip follows the place
// of the pointer rather than a chip, so that it stays shown meanwhile.

// Where to start, from `start`, for `size` to stay inside `room` with a little margin.
function inside(start, size, room) {
  return Math.max(Math.min(start, room - size - 8), 8);
}

export class ChipTip {
  // `fill(session, tip)` writes the tip of `session` in its element `tip`.
  constructor(tip, fill) {
    this.tip = tip;
    this.fill = fill;
    this.sessions = new WeakMap();
    this.shownFor = null;
    this.pointer = null;
    // On the whole page: a chip replaced under the pointer never says that the pointer left it.
    for (const kind of ["mouseover", "mousemove"]) document.addEventListener(kind, (event) => this.follow(event));
    document.documentElement.addEventListener("mouseleave", () => this.leave());
  }

  // Gives `chip` the tip of `session`.
  add(chip, session) {
    this.sessions.set(chip, session);
  }

  follow(event) {
    this.pointer = { x: event.clientX, y: event.clientY };
    const chip = this.chipOf(event.target);
    if (chip !== this.shownFor) this.show(chip);
  }

  leave() {
    this.pointer = null;
    this.show(null);
  }

  // To call once the chips are made again and laid out.
  redraw() {
    if (this.pointer) this.show(this.chipOf(document.elementFromPoint(this.pointer.x, this.pointer.y)));
  }

  // The chip that holds `node`, null when it has no tip.
  chipOf(node) {
    const chip = node?.closest?.(".chip") ?? null;
    return this.sessions.has(chip) ? chip : null;
  }

  show(chip) {
    this.shownFor = chip;
    if (!chip) {
      this.tip.hidden = true;
      return;
    }
    this.fill(this.sessions.get(chip), this.tip);
    // Shown before it is placed: a hidden element has no width.
    this.tip.hidden = false;
    const box = chip.getBoundingClientRect();
    this.tip.style.left = `${inside(box.right + 6, this.tip.offsetWidth, window.innerWidth)}px`;
    this.tip.style.top = `${inside(box.top, this.tip.offsetHeight, window.innerHeight)}px`;
  }
}
