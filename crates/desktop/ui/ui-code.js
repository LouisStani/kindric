// The user's additions to the page, in ui.js (ui_code.rs). kindric runs only the version the
// user approved: a new or changed ui.js is shown first, with its text (decision 638). A module
// cannot be taken back once it ran, so a version approved after another one runs at next start.

// What to do with `code` (as ui_code gives it) on this page: `seen` holds whether a version
// already ran here and the text the user put off with "not now".
export function nextStep(code, seen) {
  return {
    load: code.runs && !seen.ran,
    ask: code.waiting && code.text !== seen.putOff,
  };
}

// What the dialog says above the text.
export function aboutText(code) {
  // A last line break does not make a line.
  const lines = code.text.trimEnd().split("\n").length;
  const what = code.runs ? "changed" : "is new";
  return `${code.path} ${what} (${lines} line${lines === 1 ? "" : "s"}). It runs inside kindric with all of it: it can read your sessions and type in them. Run this version?`;
}

// The address of the approved copy, a new one each time so that nothing cached is run.
export function moduleAddress(convertFileSrc) {
  return `${convertFileSrc("", "kdui")}ui.js?at=${Date.now()}`;
}

// Wires ui.js to the page: `follow()` is called at start and each time ui.json or ui.js changes.
export function followUiCode({ invoke, convertFileSrc, say, root = document }) {
  const seen = { ran: false, putOff: null };
  const dialog = root.getElementById("ui-code");
  let shown = "";

  async function load() {
    seen.ran = true;
    try {
      await import(moduleAddress(convertFileSrc));
    } catch (error) {
      say(`ui.js did not run: ${error}`);
    }
  }

  async function follow() {
    let code;
    try {
      code = await invoke("ui_code");
    } catch (error) {
      say(`${error}`);
      return;
    }
    const step = nextStep(code, seen);
    if (step.load) await load();
    if (step.ask && !dialog.open) {
      shown = code.text;
      root.getElementById("ui-code-about").textContent = aboutText(code);
      root.getElementById("ui-code-text").textContent = code.text;
      dialog.showModal();
    }
  }

  root.getElementById("ui-code-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    dialog.close();
    try {
      await invoke("ui_code_approve", { shown });
    } catch (error) {
      say(`${error}`);
      return follow();
    }
    if (seen.ran) say("ui.js approved: it runs at the next start of kindric");
    else {
      say("ui.js approved");
      await load();
    }
  });
  const putOff = () => {
    seen.putOff = shown;
    say("ui.js not run: it is asked again when it changes");
  };
  root.getElementById("ui-code-later").addEventListener("click", () => {
    dialog.close();
    putOff();
  });
  dialog.addEventListener("cancel", putOff);
  return follow;
}
