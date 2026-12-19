// The canvas of a blueprint (decision 796-3): its nodes where the blueprint puts them, its edges
// with the fields they carry, a loop drawn dashed. It pans and zooms; when editable, a node is
// dragged, and an edge is drawn from the dot under a node to another node. The editor
// (workflows-editor.js) owns the blueprint: the canvas only tells it what the hand did. The
// read-only canvas of a run uses it too, with the state of each node.

import { icon } from "./icons.js";
import { KIND_ICONS } from "./workflows-board.js";
import { GRID, KIND_NAMES, NODE_WIDTH, edgeLabel, edgePath, fit, goesBack, guidesOf, nodeLine, onGrid } from "./workflows-graph.js";
import { edgePassed } from "./workflows-run-state.js";

const SVG = "http://www.w3.org/2000/svg";
const MIN_SCALE = 0.3;
const MAX_SCALE = 2;
// Below this many pixels, a press is a click, not a drag.
const DRAG_FROM = 4;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function svg(tag, attributes) {
  const node = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  return node;
}

// The same edge: edges have no id, only their ends and branch.
export function sameEdge(one, other) {
  return Boolean(one && other) && one.from === other.from && one.to === other.to && (one.branch ?? null) === (other.branch ?? null);
}

export class WorkflowCanvas {
  // `root`: the element the canvas fills. `on`: { select(selection), moved(), connect(from, to),
  // flip(edge) }, called on what the hand did; `editable`: whether nodes move and edges are drawn.
  constructor(root, { editable, on }) {
    this.root = root;
    this.editable = editable;
    this.on = on;
    this.view = { scale: 1, x: 40, y: 40 };
    this.world = element("div", "wf-world");
    this.lines = svg("svg", { class: "wf-lines" });
    this.labels = element("div", "wf-labels");
    this.nodes = element("div", "wf-nodes");
    this.world.append(this.lines, this.labels, this.nodes);
    root.append(this.world);
    this.blueprint = { nodes: [], edges: [] };
    this.state = { order: [], problems: new Map(), selected: null, states: null };
    root.addEventListener("pointerdown", (event) => this.press(event));
    root.addEventListener("wheel", (event) => this.wheel(event), { passive: false });
  }

  // Draws `blueprint`. `state`: { order, problems (Map node → messages), selected ({ node } or
  // { edge }), states (node → { mark, className, pass }) for a run }.
  draw(blueprint, state) {
    this.blueprint = blueprint;
    this.state = { ...this.state, ...state };
    const { order, problems, selected, states } = this.state;
    const at = new Map(blueprint.nodes.map((node) => [node.id, node]));
    this.lines.replaceChildren();
    this.labels.replaceChildren();
    for (const edge of blueprint.edges ?? []) {
      const from = at.get(edge.from);
      const to = at.get(edge.to);
      if (!from || !to) continue;
      const back = goesBack(order, edge);
      const path = edgePath(from, to, back);
      const chosen = sameEdge(selected?.edge, edge);
      const passed = states && edgePassed(states, edge);
      const className = ["wf-line", back && "back", chosen && "chosen", passed && "passed"].filter(Boolean).join(" ");
      const hit = svg("path", { d: path.d, class: "wf-hit" });
      hit.addEventListener("pointerdown", (event) => {
        event.stopPropagation();
        this.on.select?.({ edge });
      });
      this.lines.append(svg("path", { d: path.d, class: className }), svg("circle", { cx: path.end.x, cy: path.end.y, r: 3.5, class: `wf-tip ${className}` }), hit);
      const text = edgeLabel(blueprint, edge);
      if (!text) continue;
      const label = element("div", ["wf-label", edge.branch, chosen && "chosen"].filter(Boolean).join(" "), text);
      label.style.left = `${path.label.x}px`;
      label.style.top = `${path.label.y}px`;
      if (edge.branch && this.editable) {
        label.title = "click: swap « yes » and « no »";
        label.addEventListener("pointerdown", (event) => {
          event.stopPropagation();
          this.on.flip?.(edge);
        });
      }
      this.labels.append(label);
    }
    this.nodes.replaceChildren(...blueprint.nodes.map((node) => this.nodeBox(node, problems.get(node.id), selected?.node === node.id, states?.[node.id])));
    this.place();
  }

  nodeBox(node, problems, chosen, state) {
    const box = element("div", ["wf-node", chosen && "chosen", problems && "wrong", state?.className].filter(Boolean).join(" "));
    box.dataset.id = node.id;
    box.dataset.kind = node.kind;
    box.style.left = `${node.x}px`;
    box.style.top = `${node.y}px`;
    box.style.width = `${NODE_WIDTH}px`;
    const kind = element("div", "wf-node-kind");
    kind.append(icon(KIND_ICONS[node.kind] ?? "command"), element("span", "", KIND_NAMES[node.kind] ?? node.kind));
    if (state?.pass > 1) kind.append(element("span", "wf-node-pass", ` · pass ${state.pass}`));
    box.append(kind, element("div", "wf-node-title", node.title), element("div", "wf-node-line", nodeLine(node)));
    if (state?.mark) box.append(element("span", "wf-node-mark", state.mark));
    if (problems) {
      const flag = element("span", "wf-node-flag", "▲");
      flag.title = problems.join("\n");
      box.append(flag);
    }
    if (this.editable && node.kind !== "notify") box.append(element("span", "wf-port"));
    return box;
  }

  place() {
    const { scale, x, y } = this.view;
    this.world.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
    // A dot is in the middle of its tile: half a step back, the dots are the points of the grid.
    const step = GRID * scale;
    this.root.style.backgroundPosition = `${x - step / 2}px ${y - step / 2}px`;
    this.root.style.backgroundSize = `${step}px ${step}px`;
    this.root.dataset.zoom = `${Math.round(scale * 100)}%`;
    this.on.zoomed?.(scale);
  }

  // Every node in view, out of the `room` kept on each side (see fit in workflows-graph.js).
  fit(room) {
    const { width, height } = this.root.getBoundingClientRect();
    this.view = fit(this.blueprint.nodes, width, height, room);
    this.place();
  }

  // Zooms by `factor` around a point of the canvas (its centre by default).
  zoom(factor, around) {
    const box = this.root.getBoundingClientRect();
    const px = around ? around.x - box.left : box.width / 2;
    const py = around ? around.y - box.top : box.height / 2;
    const scale = Math.min(MAX_SCALE, Math.max(MIN_SCALE, this.view.scale * factor));
    const ratio = scale / this.view.scale;
    this.view = { scale, x: px - (px - this.view.x) * ratio, y: py - (py - this.view.y) * ratio };
    this.place();
  }

  actualSize() {
    this.zoom(1 / this.view.scale);
  }

  // Where a point of the screen falls on the canvas.
  toCanvas(clientX, clientY) {
    const box = this.root.getBoundingClientRect();
    return { x: (clientX - box.left - this.view.x) / this.view.scale, y: (clientY - box.top - this.view.y) / this.view.scale };
  }

  // The middle of what is in view, on the canvas.
  middle() {
    const box = this.root.getBoundingClientRect();
    return this.toCanvas(box.left + box.width / 2, box.top + box.height / 3);
  }

  wheel(event) {
    event.preventDefault();
    this.zoom(event.deltaY < 0 ? 1.1 : 1 / 1.1, { x: event.clientX, y: event.clientY });
  }

  press(event) {
    if (event.button !== 0) return;
    const port = event.target.closest(".wf-port");
    const box = event.target.closest(".wf-node");
    if (port && box && this.editable) return this.drawEdge(event, box.dataset.id);
    if (box) return this.dragNode(event, box);
    if (event.target.closest(".wf-label, .wf-floating")) return;
    this.pan(event);
  }

  // Follows the pointer until it is released; `move(dx, dy)` in screen pixels, `done(moved, last)`.
  follow(event, move, done) {
    const startX = event.clientX;
    const startY = event.clientY;
    let moved = false;
    this.root.setPointerCapture(event.pointerId);
    const onMove = (next) => {
      const dx = next.clientX - startX;
      const dy = next.clientY - startY;
      if (!moved && Math.hypot(dx, dy) < DRAG_FROM) return;
      moved = true;
      move(dx, dy, next);
    };
    const onUp = (last) => {
      this.root.removeEventListener("pointermove", onMove);
      this.root.removeEventListener("pointerup", onUp);
      this.root.removeEventListener("pointercancel", onUp);
      done(moved, last);
    };
    this.root.addEventListener("pointermove", onMove);
    this.root.addEventListener("pointerup", onUp);
    this.root.addEventListener("pointercancel", onUp);
  }

  pan(event) {
    const from = { ...this.view };
    this.follow(
      event,
      (dx, dy) => {
        this.view = { ...from, x: from.x + dx, y: from.y + dy };
        this.place();
      },
      (moved) => {
        if (!moved) this.on.select?.(null);
      },
    );
  }

  dragNode(event, box) {
    const node = this.blueprint.nodes.find((one) => one.id === box.dataset.id);
    if (!node) return;
    this.on.select?.({ node: node.id });
    if (!this.editable) return;
    const from = { x: node.x, y: node.y };
    this.follow(
      event,
      (dx, dy) => {
        const x = onGrid(from.x + dx / this.view.scale);
        const y = onGrid(from.y + dy / this.view.scale);
        if (x === node.x && y === node.y) return;
        node.x = x;
        node.y = y;
        this.draw(this.blueprint, {});
        for (const guide of guidesOf(this.blueprint.nodes, node)) this.lines.prepend(svg("line", { ...guide, class: "wf-guide" }));
      },
      () => {
        for (const guide of this.lines.querySelectorAll(".wf-guide")) guide.remove();
        if (node.x !== from.x || node.y !== from.y) this.on.moved?.();
      },
    );
  }

  // A line from the dot under node `from` to the pointer; released on another node, an edge.
  drawEdge(event, from) {
    event.stopPropagation();
    const node = this.blueprint.nodes.find((one) => one.id === from);
    const start = { x: node.x + NODE_WIDTH / 2, y: node.y + this.nodes.querySelector(`[data-id="${CSS.escape(from)}"]`).offsetHeight };
    const line = svg("path", { class: "wf-line drawing" });
    this.lines.append(line);
    this.follow(
      event,
      (dx, dy, next) => {
        const end = this.toCanvas(next.clientX, next.clientY);
        line.setAttribute("d", `M${start.x} ${start.y} C${start.x} ${start.y + 40},${end.x} ${end.y - 40},${end.x} ${end.y}`);
      },
      (moved, last) => {
        line.remove();
        if (!moved) return;
        const target = document.elementFromPoint(last.clientX, last.clientY)?.closest(".wf-node");
        if (target && this.nodes.contains(target)) this.on.connect?.(from, target.dataset.id);
      },
    );
  }
}
