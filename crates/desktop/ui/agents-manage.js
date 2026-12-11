// The view « manage » of the agents page (F6, agents-page.js; decisions 686, 687): a column per
// place, all sessions then each project of the memory, and a card per agent. A column says what it
// gets of all sessions too. A card opens its agent in « write »; dragged onto another column, or
// moved from its « ⋯ », the agent goes there (agent_save with the agent it was, as a rename);
// « remove » takes it out after a second click. An agent put in a project's folder by hand or by a
// session shows there too, with « take into kindric », which moves it into kindric's agents of the
// project after a second click (decision 779); the agents of the mods are named under the place.
// Rust writes the files (agents.rs).

import { folderAgentsIn, folderLine, folderReach, givesOwnInstead, inheritedIn, modAgentsIn, modsLine, moveRefusal, placeName, reachOf, roleOf, ROLES, searchText } from "./agents-board.js";
import { reachLetters } from "./agents-view.js";
import { homeShort } from "./groups-board.js";

const { invoke } = window.__TAURI__.core;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, onClick, className) {
  const node = element("button", className, text);
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

// What an agent may do, in the words of the roles of « write ».
function roleWords(tools) {
  const role = roleOf(tools);
  if (role === "all") return "every tool";
  if (role === "custom") return "its own tools";
  return ROLES.find((found) => found.id === role).label;
}

export class AgentsManage {
  // `data()`: { agents, found, zones, folders } as « write » read them; `onOpen(zone, file)`: open an
  // agent in « write », file null for a new one there; `reload()`: read the list again.
  constructor(box, { data, onOpen, reload }) {
    this.box = box;
    this.data = data;
    this.onOpen = onOpen;
    this.reload = reload;
    this.search = "";
    // The card whose « ⋯ » is open, { zone, file }, and whether its removal waits for its yes.
    this.menu = null;
    this.confirming = false;
    // The path of the agent in a folder whose taking waits for its yes.
    this.taking = null;
    this.banner = "";
  }

  hasMenu() {
    return this.menu !== null || this.taking !== null;
  }

  closeMenu() {
    this.menu = null;
    this.confirming = false;
    this.taking = null;
    this.draw();
  }

  found(agent) {
    const text = searchText(agent).toLowerCase();
    return this.search.trim().toLowerCase().split(/\s+/).filter(Boolean).every((word) => text.includes(word));
  }

  draw() {
    const { agents, zones } = this.data();
    const scrolled = [...this.box.querySelectorAll("[data-keep]")].map((node) => [node.dataset.keep, node.scrollTop]);
    const body = element("div", "agents-manage");
    body.append(element("p", "agents-intro muted", "Where each agent goes, and what each place gets. Drag a card to another place to move its agent; a click opens it in write."));
    if (this.banner) body.append(element("p", "agents-banner", this.banner));
    const columns = element("div", "agents-columns");
    columns.dataset.keep = "columns";
    for (const zone of [null, ...zones]) columns.append(this.column(zone, agents));
    body.append(columns);
    this.box.replaceChildren(body);
    for (const [key, top] of scrolled) {
      const node = this.box.querySelector(`[data-keep="${CSS.escape(key)}"]`);
      if (node) node.scrollTop = top;
    }
  }

  column(zone, agents) {
    const { folders, found = [] } = this.data();
    const box = element("section", "agents-column");
    box.dataset.keep = `column ${zone ?? ""}`;
    const shown = agents.filter((agent) => agent.zone === zone && this.found(agent));
    const inFolder = folderAgentsIn(found, zone).filter((agent) => this.found(agent));
    const count = shown.length + inFolder.length;
    const head = element("div", "agents-column-head");
    const title = element("div", "agents-column-title");
    title.append(element("span", "agents-name", placeName(zone)), element("span", "muted agents-count", `${count} agent${count === 1 ? "" : "s"}`));
    const first = (folders.get(zone) ?? [])[0];
    const where = zone === null ? "every session, whatever its folder" : first ? homeShort(first) : "no folder: gives it to no session";
    head.append(title, element("span", "muted agents-where", where), reachLetters(reachOf({ zone })));
    box.append(head);
    if (zone !== null) {
      const inherited = inheritedIn(agents, zone).map((agent) => agent.name);
      box.append(element("p", "agents-inherited muted", inherited.length ? `also gets: ${inherited.join(", ")} (all sessions)` : "gets no agent of all sessions"));
    }
    const mods = modsLine(modAgentsIn(found, zone));
    if (mods) box.append(element("p", "agents-inherited muted", mods));
    for (const agent of shown) box.append(this.card(agent, agents));
    for (const agent of inFolder) box.append(this.folderCard(agent));
    if (!count) box.append(element("p", "agents-empty", this.search.trim() ? "none found" : "no agent yet"));
    box.append(button("+ add here", () => this.onOpen(zone, null), "agents-add-here"));
    // As the columns of the groups (groups-page.js): the card carried as JSON in text/plain.
    box.addEventListener("dragover", (event) => {
      event.preventDefault();
      box.classList.add("over");
    });
    box.addEventListener("dragleave", (event) => {
      if (!box.contains(event.relatedTarget)) box.classList.remove("over");
    });
    box.addEventListener("drop", (event) => {
      event.preventDefault();
      box.classList.remove("over");
      let dragged;
      try {
        dragged = JSON.parse(event.dataTransfer.getData("text/plain"));
      } catch {
        return;
      }
      const agent = agents.find((found) => found.zone === dragged?.agentZone && found.file === dragged?.agentFile);
      if (agent && agent.zone !== zone) this.move(agent, zone);
    });
    return box;
  }

  card(agent, agents) {
    const node = element("div", "agents-card");
    node.tabIndex = 0;
    node.draggable = true;
    const head = element("span", "agents-item-head");
    head.append(element("span", "agents-name", agent.name));
    if (agent.model) head.append(element("span", "agents-model", agent.model));
    const more = button("⋯", (event) => {
      event.stopPropagation();
      const open = this.menu && this.menu.zone === agent.zone && this.menu.file === agent.file;
      this.menu = open ? null : { zone: agent.zone, file: agent.file };
      this.confirming = false;
      this.draw();
    }, "agents-more");
    more.title = "open, move, remove";
    head.append(more);
    const description = agent.description.trim() ? element("span", "agents-card-description", agent.description) : element("span", "agents-card-description agents-bad", "no description");
    node.append(head, description, element("span", "agents-role", roleWords(agent.tools)));
    if (agent.zone !== null && agents.some((other) => other.zone === null && other.name === agent.name)) {
      node.append(element("span", "agents-instead", "given here instead of the one of all sessions"));
    }
    const replaced = givesOwnInstead(agent, agents);
    if (replaced.length) node.append(element("span", "agents-instead", `${replaced.join(", ")} ${replaced.length === 1 ? "gives its" : "give their"} own instead`));
    if (this.menu && this.menu.zone === agent.zone && this.menu.file === agent.file) node.append(this.menuOf(agent));
    node.addEventListener("click", () => this.onOpen(agent.zone, agent.file));
    node.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && event.target === node) this.onOpen(agent.zone, agent.file);
    });
    node.addEventListener("dragstart", (event) => {
      event.dataTransfer.setData("text/plain", JSON.stringify({ agentZone: agent.zone, agentFile: agent.file }));
      event.dataTransfer.effectAllowed = "move";
    });
    return node;
  }

  // An agent put in the project's folder: only the tool reading that folder gets it, and kindric
  // does not write it; « take into kindric » moves it into the project's agents.
  folderCard(agent) {
    const node = element("div", "agents-card agents-card-folder");
    const head = element("span", "agents-item-head");
    head.append(element("span", "agents-name", agent.name), element("span", "agents-model", "in the folder"));
    const description = agent.description.trim() ? element("span", "agents-card-description", agent.description) : element("span", "agents-card-description agents-bad", "no description");
    const line = element("span", "agents-role");
    line.append(reachLetters(folderReach(agent.source.folder.tool)), " ", folderLine(agent, homeShort));
    const sure = this.taking === agent.path;
    const take = button(sure ? "move it into kindric: sure?" : "take into kindric", () => this.take(agent), sure ? "agents-take danger" : "agents-take");
    take.title = "moves the file into kindric's agents of the project: Claude Code, Codex and OpenCode then get it";
    node.append(head, description, line, take);
    return node;
  }

  async take(agent) {
    if (this.taking !== agent.path) {
      this.taking = agent.path;
      this.draw();
      return;
    }
    this.taking = null;
    try {
      await invoke("agent_take", { zone: agent.zone, path: agent.path });
      this.banner = `${agent.name} taken into kindric for ${agent.zone}: Claude Code, Codex and OpenCode get it from their next start.`;
    } catch (error) {
      this.banner = `${error}`;
    }
    await this.reload();
  }

  menuOf(agent) {
    const { zones } = this.data();
    const box = element("div", "agents-menu");
    box.addEventListener("click", (event) => event.stopPropagation());
    box.append(button("open in write", () => this.onOpen(agent.zone, agent.file)));
    for (const zone of [null, ...zones].filter((zone) => zone !== agent.zone)) {
      box.append(button(`move to ${placeName(zone)}`, () => this.move(agent, zone)));
    }
    box.append(button(this.confirming ? `remove ${agent.name}: sure?` : "remove", () => this.remove(agent), this.confirming ? "danger" : ""));
    return box;
  }

  // Writes the agent in `zone` and takes it out of its place, all its fields kept.
  async move(agent, zone) {
    this.menu = null;
    const { agents } = this.data();
    const refused = moveRefusal(agent, zone, agents);
    if (refused) {
      this.banner = `${refused}: not moved.`;
      this.draw();
      return;
    }
    const input = { name: agent.name, description: agent.description, tools: agent.tools, model: agent.model ?? null, instructions: agent.instructions };
    try {
      await invoke("agent_save", { zone, previous: { zone: agent.zone, file: agent.file }, agent: input });
      this.banner = `${agent.name} moved from ${placeName(agent.zone)} to ${placeName(zone)}: sessions get it there from their next start.`;
    } catch (error) {
      this.banner = `${error}`;
    }
    await this.reload();
  }

  async remove(agent) {
    if (!this.confirming) {
      this.confirming = true;
      this.draw();
      return;
    }
    this.menu = null;
    this.confirming = false;
    try {
      await invoke("agent_remove", { zone: agent.zone, file: agent.file });
      this.banner = `${agent.name} removed from ${placeName(agent.zone)}: sessions lose it from their next start.`;
    } catch (error) {
      this.banner = `${error}`;
    }
    await this.reload();
  }
}
