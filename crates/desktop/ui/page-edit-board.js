// What the user changed on a page a session shows (decision 821), in the order it was done, and
// the lines the session gets. What comes from the page's frame is checked here: the page is not
// kindric's.

const LONGEST = 2000;

const clipped = (value, most = LONGEST) => (typeof value === "string" ? value.slice(0, most) : "");
const whole = (value) => (Number.isInteger(value) ? value : -1);

// The element the frame says is selected, with only what the panel uses; null for none.
export function elementFrom(data) {
  if (!data || !Number.isInteger(data.id)) return null;
  const styles = Object.entries(data.styles ?? {}).map(([name, value]) => [name, clipped(value, 200)]);
  return {
    id: data.id,
    name: clipped(data.name, 80),
    where: clipped(data.where, 600),
    text: typeof data.text === "string" ? clipped(data.text) : null,
    styles: Object.fromEntries(styles),
    earlier: data.earlier === true,
    later: data.later === true,
    removable: data.removable === true,
    path: (Array.isArray(data.path) ? data.path : []).slice(0, 4).map((step) => ({ id: whole(step?.id), name: clipped(step?.name, 80) })),
  };
}

// The colors the frame offers, each once: [{value, color}].
export function paletteFrom(data) {
  const seen = new Set();
  return (Array.isArray(data) ? data : [])
    .map((entry) => ({ value: clipped(entry?.value, 100), color: clipped(entry?.color, 100) }))
    .filter(({ value, color }) => value && color && !seen.has(value) && seen.add(value))
    .slice(0, 24);
}

export class Edits {
  constructor() {
    this.done = [];
    this.count = 0;
    // The numbers asked: the frame answers later, maybe once the user is already further.
    this.asked = new Set();
    // The field being typed in: its changes are one.
    this.typing = null;
  }

  // The number of a change about to be asked: the same while the user types in one field.
  next(act, id, property = "") {
    const field = `${act} ${id} ${property}`;
    if (this.typing?.field === field) return this.typing.n;
    this.count += 1;
    this.asked.add(this.count);
    this.typing = act === "style" || act === "text" || act === "comment" ? { field, n: this.count } : null;
    return this.count;
  }

  // The user left the field: typing in it again is another change.
  settle() {
    this.typing = null;
  }

  // A change the frame made, at its place by number. One already there changes where it went.
  add(data) {
    const change = {
      n: data.n,
      act: data.act,
      id: data.id,
      where: clipped(data.where, 600),
      property: clipped(data.property, 40),
      from: typeof data.from === "number" ? data.from : clipped(data.from),
      to: clipped(data.to),
      at: whole(data.at),
      parent: whole(data.parent),
      inside: Array.isArray(data.inside) ? data.inside.filter(Number.isInteger) : [],
    };
    if (!this.asked.has(change.n)) return;
    const index = this.done.findIndex((other) => other.n >= change.n);
    if (index < 0) this.done.push(change);
    else if (this.done[index].n === change.n) this.done[index] = { ...change, where: this.done[index].where, from: this.done[index].from };
    else this.done.splice(index, 0, change);
  }

  comment(element, text) {
    const from = this.commentOf(element.id);
    this.add({ n: this.next("comment", element.id), act: "comment", id: element.id, where: element.where, from, to: text });
  }

  commentOf(id) {
    return this.done.findLast((change) => change.act === "comment" && change.id === id)?.to ?? "";
  }

  // Takes the last change back and gives it, null without one.
  undo() {
    this.settle();
    const last = this.done.pop() ?? null;
    if (last) this.asked.delete(last.n);
    return last;
  }

  // The changes that count, in the order to make them: several of one thing are one, what was put
  // back as it was is none, and nothing is said of what is inside a removed element.
  kept() {
    const kept = [];
    for (const change of this.done) {
      if (change.act === "remove") {
        const gone = new Set(change.inside);
        for (let index = kept.length - 1; index >= 0; index -= 1) {
          const other = kept[index];
          if (gone.has(other.id) || (other.id === change.id && other.act !== "comment")) kept.splice(index, 1);
        }
        kept.push(change);
        continue;
      }
      const same = (other) => other.act === change.act && other.id === change.id && other.property === change.property;
      let index = kept.findLastIndex(same);
      // Each place is told from a neighbour: a move stays apart from the one before it once
      // another element of the same parent moved or went in between.
      if (change.act === "move" && kept.slice(index + 1).some((other) => other.act === "remove" || (other.act === "move" && other.parent === change.parent))) index = -1;
      if (index < 0) {
        kept.push(change);
        continue;
      }
      const merged = { ...change, where: kept[index].where, from: kept[index].from };
      kept.splice(index, 1);
      if (change.act === "move" ? merged.at !== merged.from : merged.to !== merged.from) {
        if (change.act === "move") kept.push(merged);
        else kept.splice(index, 0, merged);
      }
    }
    return kept.filter((change) => change.act === "remove" || change.act === "move" || change.to !== change.from);
  }

  lines() {
    return this.kept().map(lineOf);
  }
}

// A change as the session reads it, on one line.
export function lineOf(change) {
  const what = {
    style: () => `${change.property} ${change.from} → ${change.to}`,
    text: () => `text « ${change.from} » → « ${change.to} »`,
    move: () => `moved ${change.to}`,
    remove: () => "removed",
    comment: () => `comment « ${change.to} »`,
  }[change.act];
  return `${change.where}: ${what()}`.replace(/\s*\n\s*/g, " ");
}

// A change in the window's list: what was touched, then what became of it.
export function rowOf(change) {
  const line = lineOf(change);
  const label = /« .* »$/.exec(change.where)?.[0];
  return { title: label ?? change.where, detail: line.slice(change.where.length + 2) };
}

// "12px" one step up or down: "13px"; null when it is not one number.
export function nudged(value, step) {
  const found = /^(-?\d+(?:\.\d+)?)([a-z%]*)$/.exec(value.trim());
  if (!found) return null;
  const fine = found[2] === "em" || found[2] === "rem" ? 0.1 : 1;
  return `${Number((Number(found[1]) + step * fine).toFixed(3))}${found[2]}`;
}

// What the window sends: the last changes go with the approval too.
export function outcomeOf(kind, edits, note) {
  return kind === "closed" ? { kind } : { kind, changes: edits.lines(), note: note.trim() };
}

// Who shows the page: the session, its account and the file.
export function pageLine(request, sessions) {
  const id = sessions.find((row) => row.session_id === request.session_id)?.short_id ?? request.session_id.slice(0, 8);
  return `session ${id} · ${request.account} · ${request.path.split(/[\\/]/).at(-1)}`;
}
