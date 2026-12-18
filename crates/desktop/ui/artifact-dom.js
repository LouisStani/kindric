// The nodes the viewer of the artifacts window is made of (artifact-viewer.js and its views).

export function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

// A button that leaves the keys where they are: in the window, or in the page shown.
export function button(className, text, title, run) {
  const node = element("button", className, text);
  node.type = "button";
  node.tabIndex = -1;
  node.title = title;
  node.onmousedown = (event) => event.preventDefault();
  node.onclick = run;
  return node;
}

export function unread(text) {
  return element("p", "muted viewer-unread", text);
}
