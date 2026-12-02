// The view « marketplace » of the page of the groups: the directory of plugins Claude Code keeps,
// to search, filter by who reviewed them, and read one by one. Read only for now: adding a plugin
// to a group comes later (decision 611).

import { REVIEWS, counts, filtered, repoText, reviewText, reviewedBy, updatedText } from "./marketplace-board.js";

const { invoke } = window.__TAURI__.core;

// Cards laid at a time: the directory has thousands.
const PAGE = 60;

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export class MarketplaceView {
  constructor(section) {
    this.section = section;
    this.search = section.querySelector(".market-search");
    this.reviews = section.querySelector(".market-reviews");
    this.source = section.querySelector(".market-source");
    this.list = section.querySelector(".market-list");
    this.detail = section.querySelector(".market-detail");
    this.catalog = null;
    this.review = "everyone";
    this.shown = PAGE;
    this.picked = 0;
    this.search.addEventListener("input", () => {
      this.shown = PAGE;
      this.picked = 0;
      this.render();
    });
    section.addEventListener("keydown", (event) => this.onKey(event));
  }

  // Reads the directory once; Claude Code refreshes it, kindric only reads it.
  async show() {
    if (!this.catalog) {
      this.list.replaceChildren(element("p", "muted", "reading the plugin directory…"));
      try {
        this.catalog = await invoke("marketplace_catalog");
      } catch (error) {
        this.list.replaceChildren(element("p", "error", `${error}`));
        return;
      }
    }
    this.render();
  }

  found() {
    return filtered(this.catalog.plugins, { review: this.review, query: this.search.value });
  }

  render() {
    const plugins = this.catalog.plugins;
    const tally = counts(plugins);
    this.reviews.replaceChildren(
      ...REVIEWS.map((review) => {
        const button = element("button", "groups-view market-review", reviewText(review));
        button.type = "button";
        button.setAttribute("aria-selected", String(review === this.review));
        button.append(element("span", "market-count", String(tally[review])));
        button.addEventListener("click", () => {
          this.review = review;
          this.shown = PAGE;
          this.picked = 0;
          this.render();
        });
        return button;
      }),
    );
    this.source.textContent = `claude plugin directory · ${updatedText(this.catalog.fetchedAt)}`;
    if (this.catalog.problem) {
      this.list.replaceChildren(element("p", "muted", this.catalog.problem));
      this.detail.replaceChildren();
      return;
    }
    const found = this.found();
    this.picked = Math.min(this.picked, Math.max(found.length - 1, 0));
    const cards = found.slice(0, this.shown).map((plugin, index) => this.card(plugin, index));
    if (found.length === 0) cards.push(element("p", "muted", "No plugin matches."));
    if (found.length > this.shown) {
      const more = element("button", "market-more", `show ${Math.min(PAGE, found.length - this.shown)} more · ${this.shown} of ${found.length}`);
      more.type = "button";
      more.addEventListener("click", () => {
        this.shown += PAGE;
        this.render();
      });
      cards.push(more);
    } else if (found.length) {
      cards.push(element("p", "muted market-end", `${found.length} of ${plugins.length}`));
    }
    this.list.replaceChildren(...cards);
    this.renderDetail(found[this.picked]);
  }

  card(plugin, index) {
    const card = element("div", index === this.picked ? "market-card selected" : "market-card");
    card.setAttribute("role", "option");
    card.setAttribute("aria-selected", String(index === this.picked));
    const head = element("div", "market-card-head");
    head.append(element("strong", "", plugin.name), element("span", "market-repo", repoText(plugin)), element("span", `market-badge market-badge-${plugin.review}`, reviewText(plugin.review)));
    card.append(head, element("p", "market-summary", plugin.summary));
    card.addEventListener("click", () => {
      this.picked = index;
      this.render();
    });
    return card;
  }

  renderDetail(plugin) {
    if (!plugin) {
      this.detail.replaceChildren();
      return;
    }
    const title = element("h2", "", plugin.name);
    if (plugin.version) title.append(element("span", "muted market-version", plugin.version));
    const lines = [title];
    if (plugin.publisher) lines.push(element("p", "muted", `by ${plugin.publisher}`));
    lines.push(element("p", "market-repo", `${repoText(plugin)} · ${reviewedBy(plugin.review)} · commit ${plugin.commit.slice(0, 7)}`));
    lines.push(element("p", "", plugin.summary));
    lines.push(element("p", "muted", plugin.claudeCode ? "made for Claude Code" : "not listed for Claude Code: made for Claude's other apps"));
    lines.push(element("p", "groups-note", "The directory does not say what it holds (skills, MCP servers, hooks, commands): kindric reads it from the repository when you add it to a group, which comes next."));
    if (plugin.documentation) lines.push(element("p", "muted market-repo", `documentation: ${plugin.documentation}`));
    this.detail.replaceChildren(...lines);
  }

  // Down and Up move among the cards shown, `/` goes to the search.
  onKey(event) {
    if (this.section.hidden || !this.catalog) return;
    if (event.key === "/" && event.target !== this.search) {
      event.preventDefault();
      this.search.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const count = Math.min(this.found().length, this.shown);
    if (count === 0) return;
    event.preventDefault();
    this.picked = (this.picked + (event.key === "ArrowDown" ? 1 : count - 1)) % count;
    this.render();
    this.list.querySelector(".market-card.selected")?.scrollIntoView({ block: "nearest" });
  }
}
