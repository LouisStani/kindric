// The agents page (F6; decisions 686, 687, 848), in place of the sessions (work-pages.js). Where
// each agent goes, a column per place (agents-manage.js); a card, or « new agent », opens one agent
// in place of the columns (agents-view.js). Escape goes back one level: a menu open closes, an agent
// comes back to the columns (once more first when its changes are not saved), the columns come back
// to the sessions.

import { forPage } from "./work-pages.js";
import { AgentsManage } from "./agents-manage.js";
import { AgentsView } from "./agents-view.js";

export class AgentsPage {
  // `pages`: the pages of the window (WorkPages); `accounts()`: the accounts, `{ name, agent,
  // isolated }`, for « try it ».
  constructor(root, pages, { accounts }) {
    this.root = root;
    this.listHead = root.querySelector(".agents-list-head");
    this.manageBox = root.querySelector(".agents-manage-box");
    this.writeBox = root.querySelector(".agents-write-box");
    this.searchField = root.querySelector(".agents-search");
    this.page = pages.add(root, () => {
      this.manage.banner = "";
      this.manage.menu = null;
    });
    this.write = new AgentsView(this.writeBox, {
      accounts,
      onChange: () => this.manage.draw(),
      onBack: () => this.back(),
      onRemoved: (said) => {
        this.manage.banner = said;
        this.showList();
      },
    });
    this.manage = new AgentsManage(this.manageBox, {
      data: () => ({ agents: this.write.agents, found: this.write.found, zones: this.write.zones, folders: this.write.folders }),
      onOpen: (zone, file) => this.showAgent(zone, file),
      reload: () => this.write.load(),
    });
    root.querySelector(".agents-new").addEventListener("click", () => this.showAgent(null, null));
    this.searchField.addEventListener("input", () => {
      this.manage.search = this.searchField.value;
      this.manage.draw();
    });
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !forPage(this.page, event, document)) return;
      event.preventDefault();
      if (this.writing()) this.back();
      else if (this.manage.hasMenu()) this.manage.closeMenu();
      else this.page.close();
    });
  }

  // Whether one agent is shown, not the columns.
  writing() {
    return !this.writeBox.hidden;
  }

  // Back to the columns, unless changes are not saved: it says so first.
  back() {
    if (this.write.unsaved()) return;
    this.write.discard();
    this.showList();
  }

  showList() {
    this.writeBox.hidden = true;
    this.listHead.hidden = false;
    this.manageBox.hidden = false;
    this.manage.draw();
    this.searchField.focus();
  }

  // The agent of the file `file` in `zone`, or a new one there when `file` is null.
  showAgent(zone, file) {
    this.manage.menu = null;
    this.manage.banner = "";
    this.listHead.hidden = true;
    this.manageBox.hidden = true;
    this.writeBox.hidden = false;
    this.write.open(zone, file);
    if (file === null) this.write.focusName();
    else this.root.focus();
  }

  // F6 again, or its button, comes back to the columns. An agent left with changes not saved, by a
  // click on a session, is found as it was.
  async open() {
    if (this.page.isOpen) {
      if (this.writing()) this.back();
      return;
    }
    this.page.show();
    if (this.writing() && this.write.hasChanges()) return;
    this.showList();
    await this.write.load();
  }
}
