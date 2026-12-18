// Runs inside a kept HTML page, in its sandboxed frame (artifact_page.rs adds it): the keys and the
// zoom of the viewer that the page does not use itself are told to kindric (artifact-page.js). In a
// block: a name declared outside one would clash with the same name in the page's own scripts.

{
  const tell = (event, message) => {
    event.preventDefault();
    parent.postMessage(message, "*");
  };

  addEventListener("keydown", (event) => {
    if (event.defaultPrevented) return;
    const { key, code, altKey, ctrlKey, metaKey, shiftKey } = event;
    if (key === "Escape") tell(event, "kindric:back");
    else if (altKey && !ctrlKey && !metaKey && !shiftKey && (key === "ArrowLeft" || key === "ArrowRight")) tell(event, key === "ArrowLeft" ? "kindric:previous" : "kindric:next");
    else if ((ctrlKey || metaKey) && !altKey) {
      if (key === "+" || key === "=") tell(event, "kindric:zoom-in");
      else if (key === "-") tell(event, "kindric:zoom-out");
      else if (key === "0" || code === "Digit0") tell(event, "kindric:zoom-none");
    }
  });

  // With ctrl, the wheel (and a pinch, which comes as one) zooms the page as in a browser.
  addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey && !event.defaultPrevented) tell(event, { kindric: "wheel", deltaY: event.deltaY, deltaMode: event.deltaMode });
    },
    { passive: false },
  );
}
