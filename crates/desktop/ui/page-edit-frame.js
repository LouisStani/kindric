// Runs inside the page a session shows with `edit_page` (decision 821), added by Rust after the
// page (artifact_page.rs): selects its elements and changes them as kindric's window asks
// (page-edit-window.js). The page lives in a sandboxed frame: the two only exchange messages, and
// what comes from here is shown to the user before anything is sent to the session.

// "rgb(34, 34, 34)" → "#222222"; a color that shows nothing → "transparent".
export function readable(value) {
  const found = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/.exec(value);
  if (!found) return value;
  if (found[4] !== undefined) return Number(found[4]) === 0 ? "transparent" : value;
  return `#${found.slice(1, 4).map((part) => Number(part).toString(16).padStart(2, "0")).join("")}`;
}

// The address of an element in the file as the session wrote it: from the nearest element with an
// id of its own, the steps down. `placeOf(element)` gives what it was when the page opened:
// {parent, tag, id, index}, null for one a script added since.
export function selectorOf(element, placeOf, escape = (id) => id) {
  const steps = [];
  for (let node = element; node; ) {
    const place = placeOf(node);
    if (!place) return null;
    if (place.id) {
      steps.unshift(`#${escape(place.id)}`);
      break;
    }
    if (place.tag === "body" || place.tag === "html") {
      steps.unshift(place.tag);
      break;
    }
    steps.unshift(`${place.tag}:nth-child(${place.index})`);
    node = place.parent;
  }
  return steps.join(" > ");
}

// One line of at most `most` characters.
export function short(text, most = 40) {
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > most ? `${line.slice(0, most - 1)}…` : line;
}

export const STYLES = ["color", "background-color", "font-size", "width", "height", "padding", "margin", "gap"];

// The keys kindric's window acts on, while the page holds the keyboard. None sends anything.
const KEYS = new Set(["F2", "Escape", "Delete", "Backspace", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "z", "Z"]);

function start() {
  const say = (message) => parent.postMessage({ ...message, by: "kindric:page" }, "*");

  // What each element was when the page opened: the selectors stay those of the file.
  const places = new WeakMap();
  const ids = new Map();
  for (const element of document.querySelectorAll("*")) if (element.id) ids.set(element.id, (ids.get(element.id) ?? 0) + 1);
  for (const element of document.querySelectorAll("*")) {
    places.set(element, {
      parent: element.parentElement,
      tag: element.localName,
      id: ids.get(element.id) === 1 ? element.id : "",
      index: element.parentElement ? [...element.parentElement.children].indexOf(element) + 1 : 1,
    });
  }

  const numbers = new WeakMap();
  const elements = new Map();
  const numberOf = (element) => {
    if (!numbers.has(element)) {
      numbers.set(element, elements.size + 1);
      elements.set(elements.size + 1, element);
    }
    return numbers.get(element);
  };

  const host = document.createElement("div");
  const set = (element, styles) => {
    for (const [name, value] of Object.entries(styles)) element.style.setProperty(name, value, "important");
  };
  set(host, { all: "initial", position: "fixed", inset: "0", width: "100%", height: "100%", "max-width": "none", "max-height": "none", margin: "0", padding: "0", border: "0", background: "transparent", overflow: "hidden", cursor: "default", "z-index": "2147483647", display: "none" });
  const shadow = host.attachShadow({ mode: "closed" });
  const box = (styles) => {
    const made = document.createElement("div");
    set(made, { position: "absolute", display: "none", "box-sizing": "border-box", "pointer-events": "none", ...styles });
    shadow.append(made);
    return made;
  };
  // White and black: seen on any page.
  const hovered = box({ outline: "1px dashed #ffffff", "box-shadow": "0 0 0 2px #000000" });
  const chosen = box({ outline: "2px solid #ff2a2a", "box-shadow": "0 0 0 3px #ffffff" });

  let editing = false;
  let selected = null;
  let over = null;
  // What takes each change back, the last at the end.
  const undos = [];

  const place = (made, element) => {
    const area = element?.isConnected ? element.getBoundingClientRect() : null;
    if (!area) return set(made, { display: "none" });
    set(made, { display: "block", left: `${area.left}px`, top: `${area.top}px`, width: `${area.width}px`, height: `${area.height}px` });
  };
  const draw = () => {
    if (!editing) return;
    place(chosen, selected);
    place(hovered, over === selected ? null : over);
  };

  // An icon is one thing: its inner shapes are not chosen one by one.
  const whole = (element) => {
    let svg = element.closest("svg");
    while (svg?.parentElement?.closest("svg")) svg = svg.parentElement.closest("svg");
    return svg ?? element;
  };
  const at = (event) => {
    const found = document.elementsFromPoint(event.clientX, event.clientY).find((element) => element !== host);
    return found ? whole(found) : null;
  };

  const visibleText = (element) => short(element.innerText ?? element.textContent ?? "") || short(element.getAttribute("aria-label") ?? element.getAttribute("placeholder") ?? element.getAttribute("alt") ?? "");
  // The text it had when it was first named: what the file says, as the selector.
  const labels = new WeakMap();
  const labelOf = (element) => {
    if (!labels.has(element)) labels.set(element, visibleText(element));
    const text = labels.get(element);
    return text ? `« ${text} »` : "";
  };
  const kindOf = (element) => [element.localName, ...[...element.classList].slice(0, 2)].join(".");
  const where = (element) => [selectorOf(element, (node) => places.get(node), CSS.escape) ?? `${kindOf(element)} (made by a script of the page)`, labelOf(element)].filter(Boolean).join(" ");

  // The text the user can change: the only one the element holds itself.
  const textOf = (element) => {
    const texts = [...element.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE && node.data.trim());
    return texts.length === 1 && !["script", "style", "textarea"].includes(element.localName) ? texts[0] : null;
  };
  const neighbours = (element) => [...(element.parentElement?.children ?? [])].filter((node) => node !== host && !["SCRIPT", "STYLE", "LINK"].includes(node.tagName));
  const fixed = (element) => element === document.body || element === document.documentElement || !element.parentElement;
  const styleOf = (element, name) => {
    const value = getComputedStyle(element).getPropertyValue(name);
    return readable(value === "normal" && name === "gap" ? "0px" : value);
  };

  const describe = (element) => {
    const near = fixed(element) ? [] : neighbours(element);
    const index = near.indexOf(element);
    const path = [];
    for (let node = element.parentElement; node && node !== document.documentElement && path.length < 4; node = node.parentElement) path.unshift({ id: numberOf(node), name: kindOf(node) });
    const flows = /flex|grid/.test(getComputedStyle(element).display);
    return {
      id: numberOf(element),
      name: kindOf(element),
      where: where(element),
      text: textOf(element)?.data.trim() ?? null,
      styles: Object.fromEntries(STYLES.filter((name) => name !== "gap" || flows).map((name) => [name, styleOf(element, name)])),
      earlier: index > 0,
      later: index >= 0 && index < near.length - 1,
      removable: !fixed(element),
      path,
    };
  };

  const select = (element) => {
    selected = element && element !== document.documentElement ? element : null;
    draw();
    say({ kind: "selected", element: selected ? describe(selected) : null });
  };

  // The colors of the page: its variables first, then those it shows the most.
  const palette = () => {
    const root = getComputedStyle(document.documentElement);
    const named = new Map();
    for (const sheet of document.styleSheets) {
      let rules = [];
      try {
        rules = [...sheet.cssRules];
      } catch {
        // A style sheet of its own file: this frame has no origin and may not read it.
      }
      for (const rule of rules) {
        if (!/(^|,)\s*(:root|html|body)\s*(,|$)/.test(rule.selectorText ?? "")) continue;
        for (const name of rule.style) {
          const value = name.startsWith("--") ? root.getPropertyValue(name).trim() : "";
          if (value && CSS.supports("color", value)) named.set(name, value);
        }
      }
    }
    const counts = new Map();
    for (const element of [...document.body.querySelectorAll("*")].slice(0, 2000)) {
      if (element === host) continue;
      for (const name of ["color", "background-color"]) {
        const value = styleOf(element, name);
        if (value !== "transparent") counts.set(value, (counts.get(value) ?? 0) + 1);
      }
    }
    const shown = [...counts].sort((a, b) => b[1] - a[1]).slice(0, 8);
    return [...[...named].slice(0, 16).map(([name, color]) => ({ value: `var(${name})`, color })), ...shown.map(([color]) => ({ value: color, color }))];
  };

  // A change numbered `n`: the same number again (typing in a field) keeps what the first took away.
  const keep = (n, undo) => {
    if (undos.at(-1)?.n !== n) undos.push({ n, undo });
  };
  const changes = {
    style({ n, property, value }, element) {
      if (!STYLES.includes(property) || (value && !CSS.supports(property, value))) return null;
      const [before, priority, from] = [element.style.getPropertyValue(property), element.style.getPropertyPriority(property), styleOf(element, property)];
      keep(n, () => (before ? element.style.setProperty(property, before, priority) : element.style.removeProperty(property)));
      element.style.setProperty(property, value, "important");
      return { property, from, to: value };
    },
    text({ n, value }, element) {
      const node = textOf(element);
      if (!node || !value.trim()) return null;
      const before = node.data;
      keep(n, () => (node.data = before));
      // The spaces around the words are the file's.
      node.data = `${/^\s*/.exec(before)[0]}${value}${/\s*$/.exec(before)[0]}`;
      return { from: before.trim(), to: value };
    },
    move({ n, step }, element) {
      if (fixed(element)) return null;
      const near = neighbours(element);
      const index = near.indexOf(element);
      const other = near[index + step];
      if (Math.abs(step) !== 1 || !other) return null;
      const after = element.nextSibling;
      const parentNode = element.parentNode;
      keep(n, () => parentNode.insertBefore(element, after));
      if (step < 0) other.before(element);
      else other.after(element);
      return { parent: numberOf(parentNode), from: index, at: index + step, to: `${step < 0 ? "before" : "after"} ${where(other)}` };
    },
    remove({ n }, element) {
      if (fixed(element)) return null;
      const after = element.nextSibling;
      const parentNode = element.parentNode;
      const inside = [...elements].filter(([, other]) => other !== element && element.contains(other)).map(([id]) => id);
      keep(n, () => parentNode.insertBefore(element, after));
      element.remove();
      return { inside };
    },
  };

  const setEditing = (wanted) => {
    editing = wanted;
    over = null;
    if (host.matches(":popover-open")) host.hidePopover();
    if (!editing) return set(host, { display: "none" });
    // A dialog of the page open over the rest makes everything outside it deaf: kindric's layer goes
    // inside, and above it as a popover.
    const dialogs = document.querySelectorAll("dialog:modal");
    (dialogs[dialogs.length - 1] ?? document.documentElement).append(host);
    set(host, { display: "block" });
    host.popover = "manual";
    host.showPopover?.();
    draw();
  };

  host.addEventListener("pointermove", (event) => {
    over = at(event);
    draw();
  });
  host.addEventListener("pointerleave", () => {
    over = null;
    draw();
  });
  host.addEventListener("click", (event) => select(at(event)));
  host.addEventListener("dblclick", () => selected && say({ kind: "write" }));
  host.addEventListener("wheel", (event) => {
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : 1;
    const [x, y] = [event.deltaX * unit, event.deltaY * unit];
    const moves = (node) => {
      const style = getComputedStyle(node);
      const [left, top] = [node.scrollLeft, node.scrollTop];
      if (/auto|scroll/.test(style.overflowY)) node.scrollTop += y;
      if (/auto|scroll/.test(style.overflowX)) node.scrollLeft += x;
      return node.scrollLeft !== left || node.scrollTop !== top;
    };
    for (let node = at(event); node && node !== document.body && node !== document.documentElement; node = node.parentElement) if (moves(node)) return;
    scrollBy(x, y);
  }, { passive: false });
  addEventListener("scroll", draw, true);
  addEventListener("resize", draw);

  addEventListener("keydown", (event) => {
    if (!editing && event.key !== "F2") return;
    const undo = event.key.toLowerCase() === "z" && (event.ctrlKey || event.metaKey);
    if (!KEYS.has(event.key) || (event.key.toLowerCase() === "z" && !undo)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    say({ kind: "key", key: undo ? "undo" : event.key });
  }, true);
  // The page stays: a link to another one would lose what was changed.
  addEventListener("click", (event) => {
    const link = event.target.closest?.("a[href]");
    if (link && !link.getAttribute("href").startsWith("#")) event.preventDefault();
  });
  addEventListener("submit", (event) => event.preventDefault());

  addEventListener("message", ({ source, data }) => {
    if (source !== parent || data?.to !== "kindric:page") return;
    if (data.act === "mode") return setEditing(Boolean(data.editing));
    if (data.act === "select") return select(elements.get(data.id) ?? null);
    if (data.act === "undo") {
      if (undos.at(-1)?.n === data.n) undos.pop().undo();
      return select(selected?.isConnected ? selected : null);
    }
    const element = elements.get(data.id);
    const made = element?.isConnected && Object.hasOwn(changes, data.act) ? { where: where(element), change: changes[data.act](data, element) } : null;
    if (!made?.change) return say({ kind: "refused", n: data.n });
    say({ kind: "changed", n: data.n, act: data.act, id: data.id, where: made.where, ...made.change });
    // While the user types, the panel stays as it is.
    if (data.act === "move" || data.act === "remove") select(element.isConnected ? element : null);
    else draw();
  });

  say({ kind: "ready", palette: palette() });
}

if (typeof document !== "undefined") start();
