// What the update badge and its list say (decisions 691, 721, 853). A change has the shape of
// core update.rs's Change: `{ pull: number | null, title, version: string | null }`, the newest
// first, with a version when kindric was installed from a release and the change is a newer
// release; a step that of main.rs's UpdateStep: `{ step: "pull" | "build" | "install" }`, or
// from a release `"download" | "installer"`.

export const INSTALLED = "installed: restart kindric to use it";

// "↑ 3", or nothing once this build has all of main.
export function badgeText(changes) {
  return changes.length ? `↑ ${changes.length}` : "";
}

export function badgeTitle(changes) {
  const count = changes.length;
  if (changes.some((change) => change.version)) return `${count} newer release${count === 1 ? "" : "s"} of kindric`;
  return `${count} change${count === 1 ? "" : "s"} on main since this build`;
}

// "#102 Atlas: …" for a pull request, the title alone for a commit pushed to main.
export function lineText(change) {
  return change.pull === null ? change.title : `#${change.pull} ${change.title}`;
}

export function stepText({ step }) {
  if (step === "pull") return "bringing main forward…";
  if (step === "build") return "building kindric-accounts, kindric and kindric-desktop…";
  if (step === "download") return "downloading the installer…";
  if (step === "installer") return "installing the new release…";
  return "putting the new programs in place…";
}
