// A press of the mouse on a page drawn again whole: a button replaced between the press and the
// release gets no click, and nothing says so. The page waits for the release to draw again.

export class Press {
  // `box` holds what is pressed; `redraw` draws the page again after the release, when a draw was
  // put off. `outside` hears the release, which can be anywhere.
  constructor(box, redraw, outside = document) {
    this.redraw = redraw;
    this.held = false;
    this.late = false;
    box.addEventListener("pointerdown", () => (this.held = true), true);
    // A drag takes the pointer away: `pointercancel` comes instead of the release.
    for (const name of ["pointerup", "pointercancel"]) outside.addEventListener(name, () => this.release(), true);
  }

  // Whether to leave the page as it is now; it is drawn again after the release.
  putsOff() {
    if (this.held) this.late = true;
    return this.held;
  }

  release() {
    if (!this.held) return;
    this.held = false;
    // The click comes after `pointerup`, in the same task: the page is drawn again once it is done.
    setTimeout(() => {
      if (!this.late || this.held) return;
      this.late = false;
      this.redraw();
    }, 0);
  }
}
