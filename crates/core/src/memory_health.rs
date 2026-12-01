//! What is wrong in the memory (decision 535), for the atlas. A finding is `Broken` only when the
//! files prove it; what is only a suspicion is a `Doubt`, with its reason. Nothing here writes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kindric_accounts::files::files_under;
use serde::Serialize;

use crate::atlas::{field, header_of, is_indexed, leading_date, relative, INDEX, PROJECTS, STATUS, ZONE_FILES};
use crate::stats::days_from_civil;

/// Status notes put away: history, no longer checked.
const ARCHIVE: &str = "archive/";
/// A status note not written to for longer than this, while its project kept deciding, is a doubt.
pub const OLD_STATUS_DAYS: i64 = 7;
/// A note longer than this costs every agent that opens it: a doubt.
pub const BIG_NOTE_BYTES: u64 = 20_000;

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Proven by the files.
    Broken,
    /// A suspicion, to be looked at.
    Doubt,
}

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// `[[x]]` names no note of the memory.
    DeadLink,
    /// A line of an `INDEX.md` names a file that is not there.
    IndexedMissing,
    /// A note of a project its `INDEX.md` does not name.
    NotIndexed,
    /// A decision's `supersedes` names a file that is not there.
    SupersedesMissing,
    /// A status note points into the folder of a session's job, deleted with the session.
    JobFolderGone,
    /// A status note cites a path of the home folder that is not there.
    CitedPathGone,
    /// A status note not written to since its project took decisions.
    OldStatus,
    /// A note longer than `BIG_NOTE_BYTES`.
    BigNote,
}

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub level: Level,
    /// From the memory's root, with `/` on every system.
    pub path: String,
    /// 1-based, when the finding is on one line.
    pub line: Option<usize>,
    pub kind: Kind,
    /// What is wrong, in a few words: the dead link, the missing file, the age.
    pub reason: String,
}

/// Every finding of the memory under `root`; `home` expands `~/` in cited paths, `today` is in
/// days since 1970-01-01. Sorted: broken first, then by note.
pub fn check(root: &Path, home: &Path, today: i64) -> Vec<Finding> {
    let notes = memory_notes(root);
    let names: Vec<String> = notes.iter().map(|note| link_name(&note.path)).collect();
    let mut findings = Vec::new();
    for note in &notes {
        // A decision is never written again: a link in it is history, not something to repair.
        if !note.path.contains("/decisions/") {
            findings.extend(dead_links(note, &names));
        }
        if note.is_index() {
            findings.extend(indexed_missing(root, note));
        }
        if note.bytes() > BIG_NOTE_BYTES {
            findings.push(note.finding(None, Kind::BigNote, format!("{} Ko", note.bytes() / 1000)));
        }
    }
    for zone in zones(root) {
        findings.extend(zone_findings(root, home, today, &zone, &notes));
    }
    findings.sort();
    findings
}

/// Today, in days since 1970-01-01 (UTC).
pub fn today() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_secs() / 86_400).unwrap_or(0))
}

/// `2026-11-06` → its day since 1970-01-01; anything else gives None.
fn day_number(date: &str) -> Option<i64> {
    let date = leading_date(date)?;
    let mut parts = date.split('-').map(str::parse::<i64>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day))) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    Some(days_from_civil(year, month, day))
}

/// One `.md` file of the memory, read once.
struct Note {
    path: String,
    file: PathBuf,
    text: String,
}

impl Note {
    fn is_index(&self) -> bool {
        self.path.rsplit('/').next() == Some(INDEX)
    }

    fn bytes(&self) -> u64 {
        self.text.len() as u64
    }

    fn finding(&self, line: Option<usize>, kind: Kind, reason: String) -> Finding {
        let level = match kind {
            Kind::DeadLink | Kind::IndexedMissing | Kind::NotIndexed | Kind::SupersedesMissing | Kind::JobFolderGone => Level::Broken,
            Kind::CitedPathGone | Kind::OldStatus | Kind::BigNote => Level::Doubt,
        };
        Finding { level, path: self.path.clone(), line, kind, reason }
    }
}

fn memory_notes(root: &Path) -> Vec<Note> {
    files_under(root)
        .unwrap_or_default()
        .into_iter()
        .filter(|file| file.extension().is_some_and(|extension| extension == "md"))
        .filter_map(|file| {
            let text = fs::read_to_string(&file).ok()?;
            Some(Note { path: relative(root, &file), file, text })
        })
        .collect()
}

/// `projets/kindric/knowledge/tests.md` → `projets/kindric/knowledge/tests`, lower case: what a
/// link may end with.
fn link_name(path: &str) -> String {
    path.strip_suffix(".md").unwrap_or(path).to_lowercase()
}

/// The lines of a note that are prose, numbered from 1: fenced code blocks left out, and inline
/// code spans blanked, so that a link shown as an example is not taken as one.
fn prose_lines(text: &str) -> Vec<(usize, String)> {
    let mut fenced = false;
    let mut lines = Vec::new();
    for (number, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            lines.push((number + 1, without_code_spans(line)));
        }
    }
    lines
}

fn without_code_spans(line: &str) -> String {
    line.split('`').enumerate().filter(|(index, _)| index % 2 == 0).map(|(_, part)| part).collect::<Vec<_>>().join(" ")
}

/// The targets of the `[[target|alias]]` and `[[target#part]]` of a line.
fn link_targets(line: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            break;
        };
        let target = after[..end].split(['|', '#']).next().unwrap_or_default().trim();
        if !target.is_empty() {
            targets.push(target.to_owned());
        }
        rest = &after[end + 2..];
    }
    targets
}

/// Whether some note is named by `target`: its whole path from the root, or its end from a `/`.
fn names_a_note(target: &str, names: &[String]) -> bool {
    let wanted = link_name(target);
    let tail = format!("/{wanted}");
    names.iter().any(|name| *name == wanted || name.ends_with(&tail))
}

fn dead_links(note: &Note, names: &[String]) -> Vec<Finding> {
    prose_lines(&note.text)
        .into_iter()
        .flat_map(|(number, line)| link_targets(&line).into_iter().map(move |target| (number, target)))
        .filter(|(_, target)| !names_a_note(target, names))
        .map(|(number, target)| note.finding(Some(number), Kind::DeadLink, format!("[[{target}]]")))
        .collect()
}

fn is_path_character(character: char) -> bool {
    character.is_alphanumeric() || "-_./".contains(character)
}

/// The words of a line that end with `.md`, with where each starts: runs of letters, digits and
/// `-_./`.
fn md_words(line: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, character) in line.char_indices().chain([(line.len(), ' ')]) {
        match (start, is_path_character(character)) {
            (None, true) => start = Some(at),
            (Some(from), false) => {
                let word = line[from..at].trim_end_matches('.');
                if word.len() > 3 && word.ends_with(".md") && !word.starts_with('/') {
                    words.push((from, word));
                }
                start = None;
            },
            _ => {},
        }
    }
    words
}

/// The files a line of an index names, from the index's folder: `knowledge/a.md, b.md` names
/// `knowledge/b.md` too, but `knowledge/a.md : the end of INDEX.md` does not name
/// `knowledge/INDEX.md`.
fn named_files(line: &str) -> Vec<String> {
    let mut previous: Option<(usize, String)> = None;
    let mut files = Vec::new();
    for (start, word) in md_words(line) {
        let listed = previous.as_ref().filter(|(end, _)| line[*end..start].trim() == ",").map(|(_, folder)| folder.clone());
        let file = match (word.rsplit_once('/'), listed) {
            (Some(_), _) => word.to_owned(),
            (None, Some(folder)) => format!("{folder}{word}"),
            (None, None) => word.to_owned(),
        };
        let folder = file.rsplit_once('/').map_or_else(String::new, |(parent, _)| format!("{parent}/"));
        previous = Some((start + word.len(), folder));
        files.push(file);
    }
    files
}

fn indexed_missing(root: &Path, index: &Note) -> Vec<Finding> {
    let Some(folder) = index.file.parent() else {
        return Vec::new();
    };
    prose_lines(&index.text)
        .into_iter()
        .flat_map(|(number, line)| named_files(&line).into_iter().map(move |file| (number, file)))
        .filter(|(_, file)| !folder.join(file).is_file() && file != INDEX && !root.join(file).is_file())
        .map(|(number, file)| index.finding(Some(number), Kind::IndexedMissing, file))
        .collect()
}

/// The folders of `projets/`.
fn zones(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root.join(PROJECTS)) else {
        return Vec::new();
    };
    let mut zones: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    zones.sort();
    zones
}

fn zone_findings(root: &Path, home: &Path, today: i64, zone: &Path, notes: &[Note]) -> Vec<Finding> {
    let base = format!("{}/", relative(root, zone));
    let index = fs::read_to_string(zone.join(INDEX)).unwrap_or_default();
    let in_zone: Vec<(&Note, &str)> = notes
        .iter()
        .filter_map(|note| note.path.strip_prefix(base.as_str()).map(|from_zone| (note, from_zone)))
        .filter(|(_, from_zone)| !ZONE_FILES.contains(from_zone))
        .collect();
    let decision_days: Vec<String> = in_zone
        .iter()
        .filter(|(_, from_zone)| from_zone.starts_with("decisions/"))
        .filter_map(|(note, _)| leading_date(note.path.rsplit('/').next().unwrap_or_default()))
        .collect();
    let mut findings = Vec::new();
    for (note, from_zone) in in_zone {
        if !is_indexed(from_zone, &index) {
            findings.push(note.finding(None, Kind::NotIndexed, format!("absent de {base}{INDEX}")));
        }
        if from_zone.starts_with("decisions/") {
            findings.extend(supersedes_missing(root, zone, note));
        }
        if from_zone.starts_with(&format!("{STATUS}/")) && !from_zone.starts_with(&format!("{STATUS}/{ARCHIVE}")) {
            findings.extend(old_status(note, today, &decision_days));
            findings.extend(cited_paths_gone(note, home));
        }
    }
    findings
}

/// The files a decision's `supersedes` names: `2026-11-18-370.md (reason)`, `[a.md, b.md]`, from
/// the decision's folder, or from the zone when the name holds a folder.
fn supersedes_missing(root: &Path, zone: &Path, decision: &Note) -> Vec<Finding> {
    let Some(value) = field(header_of(&decision.text), "supersedes") else {
        return Vec::new();
    };
    let Some(folder) = decision.file.parent() else {
        return Vec::new();
    };
    md_words(&value)
        .into_iter()
        .map(|(_, word)| word)
        .filter(|word| {
            let found = if word.contains('/') { zone.join(word).is_file() || root.join(word).is_file() } else { folder.join(word).is_file() };
            !found
        })
        .map(|word| decision.finding(None, Kind::SupersedesMissing, format!("supersedes: {word}")))
        .collect()
}

fn old_status(status: &Note, today: i64, decision_days: &[String]) -> Option<Finding> {
    let updated = field(header_of(&status.text), "updated")?;
    let age = today - day_number(&updated)?;
    let since = decision_days.iter().filter(|day| day.as_str() > updated.as_str()).count();
    (age > OLD_STATUS_DAYS && since > 0).then(|| status.finding(None, Kind::OldStatus, format!("pas touchée depuis {age} jours, {since} décisions depuis")))
}

/// The paths of the home folder a line cites: words that start with `~/` or `/home/`, without a
/// trailing `.`, `:` or `,` nor a line number (`file.md:6`). Paths at the root are left out: in
/// notes they are routes (`/api/session`), commands (`/goal`) or the inside of a container
/// (`/src`). Words holding a pattern or a placeholder are left out too.
fn cited_paths(line: &str) -> Vec<String> {
    line.split(|character: char| character.is_whitespace() || "`«»\"'()[],;".contains(character))
        .map(|word| word.trim_end_matches(['.', ':', ',']))
        .map(|word| match word.rsplit_once(':') {
            Some((path, number)) if !number.is_empty() && number.chars().all(|digit| digit.is_ascii_digit()) => path,
            _ => word,
        })
        .filter(|word| word.starts_with("~/") || word.starts_with("/home/"))
        .filter(|word| !word.contains(['<', '>', '*', '{', '}', '$', '|', '…', '?']))
        .map(str::to_owned)
        .collect()
}

/// Whether `path` is inside the folder of a session's job: `…/jobs/<id>/…`.
fn in_job_folder(path: &str) -> bool {
    path.split('/').collect::<Vec<_>>().windows(3).any(|parts| parts[0] == "jobs" && !parts[1].is_empty() && parts[1].chars().all(|character| character.is_ascii_hexdigit()))
}

fn cited_paths_gone(status: &Note, home: &Path) -> Vec<Finding> {
    status
        .text
        .lines()
        .enumerate()
        .flat_map(|(number, line)| cited_paths(line).into_iter().map(move |path| (number + 1, path)))
        .filter(|(_, path)| {
            let file = match path.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(path),
            };
            fs::symlink_metadata(file).is_err()
        })
        .map(|(number, path)| {
            let kind = if in_job_folder(&path) { Kind::JobFolderGone } else { Kind::CitedPathGone };
            status.finding(Some(number), kind, path)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-health-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn day(date: &str) -> i64 {
        day_number(date).unwrap()
    }

    fn kinds(findings: &[Finding]) -> Vec<(Kind, &str, &str)> {
        findings.iter().map(|finding| (finding.kind, finding.path.as_str(), finding.reason.as_str())).collect()
    }

    #[test]
    fn a_link_to_no_note_is_broken_but_one_shown_as_code_is_not() {
        let root = scratch("links");
        write(&root, "projets/api/INDEX.md", "- knowledge/ : all\n");
        write(&root, "projets/api/knowledge/a.md", "see [[b]], [[api/knowledge/b|b]], [[gone]]\n`[[nom]]` is how a link is written\n```\n[[shown]]\n```\n");
        write(&root, "projets/api/knowledge/b.md", "[[A#part]]\n");
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::DeadLink, "projets/api/knowledge/a.md", "[[gone]]")]);
        assert_eq!(findings[0].level, Level::Broken);
        assert_eq!(findings[0].line, Some(1));
    }

    #[test]
    fn an_index_line_naming_a_missing_file_is_broken() {
        let root = scratch("index");
        write(&root, "projets/api/INDEX.md", "- knowledge/a.md, b.md : two notes\n- status/gone.md : finished\n- decisions/ : all\n");
        write(&root, "projets/api/knowledge/a.md", "a");
        write(&root, "projets/api/knowledge/b.md", "b");
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::IndexedMissing, "projets/api/INDEX.md", "status/gone.md")]);
    }

    #[test]
    fn a_note_its_index_does_not_name_is_broken() {
        let root = scratch("lost");
        write(&root, "projets/api/INDEX.md", "- knowledge/a.md : a\n");
        write(&root, "projets/api/knowledge/a.md", "a");
        write(&root, "projets/api/knowledge/b.md", "b");
        write(&root, "projets/api/claude.md", "given to sessions");
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::NotIndexed, "projets/api/knowledge/b.md", "absent de projets/api/INDEX.md")]);
    }

    #[test]
    fn a_supersedes_naming_a_missing_decision_is_broken() {
        let root = scratch("supersedes");
        write(&root, "projets/api/INDEX.md", "- decisions/ : all\n");
        write(&root, "projets/api/decisions/2026-11-01-001.md", "---\ndescription: first\n---\n");
        write(&root, "projets/api/decisions/2026-11-02-002.md", "---\nsupersedes: 2026-11-01-001.md (moved)\n---\n");
        write(&root, "projets/api/decisions/2026-11-03-003.md", "---\nsupersedes: [decisions/2026-11-01-001.md, 2026-10-30-000.md]\n---\n");
        write(&root, "projets/api/decisions/2026-11-04-004.md", "---\nsupersedes: []\n---\n");
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::SupersedesMissing, "projets/api/decisions/2026-11-03-003.md", "supersedes: 2026-10-30-000.md")]);
    }

    #[test]
    fn a_status_left_alone_while_its_project_decided_is_a_doubt() {
        let root = scratch("old");
        write(&root, "projets/api/INDEX.md", "- status/ : all\n- decisions/ : all\n");
        write(&root, "projets/api/status/old.md", "---\nupdated: 2026-11-06\n---\n");
        write(&root, "projets/api/status/fresh.md", "---\nupdated: 2026-11-28\n---\n");
        write(&root, "projets/api/decisions/2026-11-20-001.md", "a choice");
        // Old too, but nothing was decided since: a project at rest.
        write(&root, "projets/calm/INDEX.md", "- status/ : all\n- decisions/ : all\n");
        write(&root, "projets/calm/status/calm.md", "---\nupdated: 2026-11-06\n---\n");
        write(&root, "projets/calm/decisions/2026-11-01-001.md", "a choice");
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::OldStatus, "projets/api/status/old.md", "pas touchée depuis 25 jours, 1 décisions depuis")]);
        assert_eq!(findings[0].level, Level::Doubt);
    }

    #[test]
    fn a_status_citing_a_path_no_longer_there_is_a_doubt() {
        let root = scratch("paths");
        let home = root.join("home");
        write(&home, "kept/file.txt", "here");
        let status = "---\nupdated: 2026-12-01\n---\n- residue: ~/gone/louis (32 Ko), to delete\n- kept: `~/kept/file.txt`.\n- pattern ~/x/<id>/tmp and $CLAUDE_JOB_DIR/tmp\n";
        write(&root, "projets/api/INDEX.md", "- status/ : all\n");
        write(&root, "projets/api/status/api.md", status);
        let findings = check(&root, &home, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::CitedPathGone, "projets/api/status/api.md", "~/gone/louis")]);
        assert_eq!(findings[0].line, Some(4));
    }

    #[test]
    fn a_big_note_is_a_doubt() {
        let root = scratch("big");
        write(&root, "projets/api/INDEX.md", "- knowledge/ : all\n");
        write(&root, "projets/api/knowledge/fiche.md", &"x".repeat(25_000));
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::BigNote, "projets/api/knowledge/fiche.md", "25 Ko")]);
    }

    // Seen in the real memory (decision 535): each one was a false alarm.

    #[test]
    fn a_link_written_in_a_decision_is_history_not_a_dead_link() {
        let root = scratch("decision-link");
        write(&root, "projets/api/INDEX.md", "- decisions/ : all\n");
        write(&root, "projets/api/decisions/2026-11-04-178.md", "my view: links [[nom]] in the notes, [[…]]\n");
        assert!(check(&root, &root, day("2026-12-01")).is_empty());
    }

    #[test]
    fn an_index_line_speaking_of_an_index_names_no_file_in_its_folder() {
        let root = scratch("index-words");
        write(&root, "projets/api/INDEX.md", "- decisions/2026-11-28-515.md : a button adds its line at the end of INDEX.md\n");
        write(&root, "projets/api/decisions/2026-11-28-515.md", "a");
        assert!(check(&root, &root, day("2026-12-01")).is_empty());
    }

    #[test]
    fn a_supersedes_may_name_a_decision_of_another_project_from_the_root() {
        let root = scratch("supersedes-root");
        write(&root, "projets/42/INDEX.md", "- decisions/ : all\n");
        write(&root, "projets/42/decisions/2026-11-03-001.md", "a");
        write(&root, "projets/secret/INDEX.md", "- decisions/ : all\n");
        write(&root, "projets/secret/decisions/2026-11-15-001.md", "---\nsupersedes: projets/42/decisions/2026-11-03-001.md\n---\n");
        assert!(check(&root, &root, day("2026-12-01")).is_empty());
    }

    #[test]
    fn routes_commands_and_container_paths_are_not_paths_of_the_machine() {
        let root = scratch("routes");
        let home = root.join("home");
        write(&home, "Pro/CLAUDE.md", "here");
        let status = "---\nupdated: 2026-12-01\n---\n- GET /api/session, /goal, mounted on /src:ro, /tmp/kxoc\n- ~/Pro/CLAUDE.md:6 left\n";
        write(&root, "projets/api/INDEX.md", "- status/ : all\n");
        write(&root, "projets/api/status/api.md", status);
        assert!(check(&root, &home, day("2026-12-01")).is_empty());
    }

    #[test]
    fn a_status_pointing_into_a_deleted_job_folder_is_broken() {
        let root = scratch("job");
        let status = "---\nupdated: 2026-12-01\n---\n- scripts: ~/.local/share/kindric-accounts/louis/jobs/677c0545/tmp/models/\n";
        write(&root, "projets/api/INDEX.md", "- status/ : all\n");
        write(&root, "projets/api/status/api.md", status);
        let findings = check(&root, &root, day("2026-12-01"));
        assert_eq!(kinds(&findings), vec![(Kind::JobFolderGone, "projets/api/status/api.md", "~/.local/share/kindric-accounts/louis/jobs/677c0545/tmp/models/")]);
        assert_eq!(findings[0].level, Level::Broken);
    }

    #[test]
    fn an_archived_status_is_history_and_not_checked() {
        let root = scratch("archive");
        write(&root, "projets/api/INDEX.md", "- decisions/ : all\n- status/ : all\n");
        write(&root, "projets/api/status/archive/old.md", "---\nupdated: 2026-11-01\n---\n- ~/gone/folder\n");
        write(&root, "projets/api/decisions/2026-11-20-001.md", "a choice");
        assert!(check(&root, &root, day("2026-12-01")).is_empty());
    }
}
