// What the artifacts window shows (decisions 706, 707), without the page: every kept file in one
// list, the newest first, and a bar of the groups above it that keeps one group in the list.
// `blocks` is what `artifacts_view` gives: the unsorted files (name null), then each group, empty
// ones included.

// Every file with its group, the newest first; same date: by group, then by name.
export function newestFirst(blocks) {
  const files = blocks.flatMap((block) => block.files.map((file) => ({ ...file, type: "file", group: block.name })));
  const byName = (one, other) => (one ?? "").localeCompare(other ?? "");
  return files.sort((one, other) => other.modified - one.modified || byName(one.group, other.group) || byName(one.name, other.name));
}

// The chips of the bar: every file, the unsorted ones, then each group with its count.
export function groupChips(blocks) {
  const total = blocks.reduce((sum, block) => sum + block.files.length, 0);
  return [{ all: true, group: null, label: "all", count: total }, ...blocks.map((block) => ({ all: false, group: block.name, label: groupLabel(block.name), count: block.files.length }))];
}

export function groupLabel(group) {
  return group ?? "unsorted";
}

// The files `chip` keeps.
export function keptBy(files, chip) {
  return !chip || chip.all ? files : files.filter((file) => file.group === chip.group);
}

// The chip of `group` after a reload, else the first one ("all").
export function chipIndex(chips, chosen) {
  if (!chosen || chosen.all) return 0;
  const found = chips.findIndex((chip) => !chip.all && chip.group === chosen.group);
  return found >= 0 ? found : 0;
}

// Where `a` copies the files picked: the group of the chip chosen, unsorted under "all".
export function addTarget(chip) {
  return !chip || chip.all ? null : chip.group;
}

// The group a key works on: the chip's when one is chosen, else the selected file's. Unsorted is
// not a group.
export function groupInPlay(chip, file) {
  if (chip && !chip.all) return chip.group;
  return file?.group ?? null;
}

// The groups the artifacts of one session show: those with a file of it, and those made here
// (`made`, a set of names), empty or not. The other groups of the project say nothing of it.
export function groupsOfSession(blocks, made) {
  return blocks.filter((block) => block.name === null || block.files.length > 0 || made.has(block.name));
}

// What a list is drawn from, as one text: what is new does not count, its mark goes by itself.
export function drawnFrom(blocks) {
  return JSON.stringify(blocks.map((block) => [block.name, block.files.map((file) => [file.name, file.modified])]));
}

// What the line of a session says on its right: the new files first, else how many it kept.
export function artifactsSide(kept, fresh) {
  if (fresh > 0) return `${fresh} new`;
  return kept > 0 ? `${kept}` : "";
}
