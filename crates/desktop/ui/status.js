// What the status place at the bottom of the sessions' column shows. A notice answers what was just done
// (ui.json applied or refused, a theme, a mistake typed), so it goes first for its few seconds,
// even over an error that lasts: otherwise whoever wrote ui.json would never see why it was
// refused. The errors come back when it goes, then what lasts without being an error.
export function statusOf(errors, notice, lasting) {
  if (notice) return { text: notice, kind: "notice" };
  if (errors.length > 0) return { text: errors.join(" · "), kind: "error" };
  return { text: lasting, kind: "lasting" };
}
