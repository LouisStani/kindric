// The agents page (F6; decisions 686, 687): its own window, out of the settings, with two views as
// the page F5 has. « manage » (agents-manage.js) shows where each agent goes and moves or removes
// them; « write » (agents-view.js) writes one. A card of « manage » opens its agent in « write ».
// Escape goes back one level: a menu open closes, « write » comes back to « manage » (once more
// first when changes are not saved), « manage » closes the window. F6 in the page shows the other
// view.

import { namesShown, stepAmong } from "./ui-file.js";
import { AgentsManage } from "./agents-manage.js";
import { AgentsView } from "./agents-view.js";

const VIEWS = ["manage", "write"];

export class AgentsPage {
  // `accounts()`: the accounts, `{ name, agent, isolated }`, for « try it ».
  constructor(dialog, { accounts }) {
    this.dialog = dialog;
    this.tabs = [...dialog.querySelectorAll(".agents-view-tab")];
    this.manageBox = dialog.querySelector(".agents-manage-box");
    this.writeBox = dialog.querySelector(".agents-write-box");
    this.searchField = dialog.querySelector(".agents-search");
    this.viewName = "manage";
    this.write = new AgentsView(this.writeBox, { accounts, onChange: () => this.manage.draw() });
    this.manage = new AgentsManage(this.manageBox, {
      data: () => ({ agents: this.write.agents, found: this.write.found, zones: this.write.zones, folders: this.write.folders }),
      onOpen: (zone, file) => {
        this.write.open(zone, file);
        this.switchTo("write");
      },
      reload: () => this.write.load(),
    });
    for (const tab of this.tabs) tab.addEventListener("click", () => this.switchTo(tab.dataset.view));
    this.searchField.addEventListener("input", () => {
      this.write.search = this.searchField.value;
      this.manage.search = this.searchField.value;
      if (this.viewName === "write") this.write.draw();
      else this.manage.draw();
    });
    // On the document, not the dialog: a card or button drawn again leaves the focus on the body.
    // Escape in keydown, not in cancel: a dialog lets its cancel be stopped only once between two
    // clicks, so a second Escape would close it.
    document.addEventListener("keydown", (event) => {
      if (!dialog.open) return;
      if (event.key === "F6") {
        event.preventDefault();
        this.switchTo(stepAmong(this.shownViews(), this.viewName, 1));
        return;
      }
      if (event.key !== "Escape") return;
      if (this.manage.hasMenu()) {
        event.preventDefault();
        this.manage.closeMenu();
      } else if (this.viewName === "write") {
        event.preventDefault();
        if (!this.write.unsaved()) {
          this.write.discard();
          this.switchTo("manage");
        }
      }
    });
    dialog.addEventListener("close", () => {
      this.manage.banner = "";
      this.manage.menu = null;
    });
  }

  // The views whose tab ui.json leaves shown (ui-file.js).
  shownViews() {
    return namesShown(VIEWS, (view) => this.tabs.find((tab) => tab.dataset.view === view));
  }

  switchTo(name) {
    this.viewName = name;
    for (const tab of this.tabs) tab.setAttribute("aria-selected", String(tab.dataset.view === name));
    this.manageBox.hidden = name !== "manage";
    this.writeBox.hidden = name !== "write";
    if (name === "write") {
      this.write.warned = false;
      if (this.write.draft) this.write.draw();
    } else {
      this.manage.draw();
    }
  }

  async open() {
    this.dialog.showModal();
    this.searchField.focus();
    const shown = this.shownViews();
    this.switchTo(shown.includes("manage") ? "manage" : shown[0] ?? "manage");
    await this.write.load();
  }
}
