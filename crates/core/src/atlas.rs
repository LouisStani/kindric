//! The memory atlas (decisions 270-280): the notes of `~/.kindric/memory` grouped for the app's
//! map. Each project's sun is its `status/` notes; every other note is a planet, in parts of at
//! most `PART_SIZE`: its knowledge, its lessons and its other notes a part per folder, then its
//! decisions in order. A project with more than `GALAXY_FROM` notes is drawn as a galaxy of those
//! parts. A center holds what belongs to no project. Each signal is read from the files alone: a status older than the last decision, a
//! lesson learned more than once, a note its `INDEX.md` does not mention: the nearest one up from its
//! folder, else its zone's. That last one is repaired from the atlas: `index_note` adds its line
//! to that index.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use kindric_accounts::files::files_under;
use serde::Serialize;

pub(crate) const PROJECTS: &str = "projets";
pub(crate) const INDEX: &str = "INDEX.md";
/// The files of a zone that are not notes: what sessions are given, and the index itself.
pub(crate) const ZONE_FILES: [&str; 3] = ["claude.md", "skills.md", INDEX];
const PLANETS: [&str; 3] = ["decisions", "knowledge", "lessons"];
pub(crate) const STATUS: &str = "status";
/// The folders of the center, in the order drawn.
const CENTER: [&str; 4] = ["global", "setup", "perso", "skills"];
/// Notes are drawn in runs of this many at most around one star; decisions oldest first.
pub const PART_SIZE: usize = 24;
/// A project with more notes than this is a galaxy rather than a single system.
pub const GALAXY_FROM: usize = 30;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Note {
    /// From the memory's root, with `/` on every system.
    pub path: String,
    /// The header's `description`, else the file name.
    pub description: String,
    /// `YYYY-MM-DD`: the date the file's name starts with (a decision), else the header's `updated`.
    pub date: Option<String>,
    /// Neither the note nor its folder is in its `INDEX.md`, the nearest one up from its folder
    /// (a project's notes only).
    pub lost: bool,
    /// The file's length, which sets the planet's size.
    pub bytes: u64,
}

/// Notes drawn together around one star.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Part {
    /// "decisions", "knowledge", "lessons", "others", or a folder of the center.
    pub kind: String,
    /// Its name on the map: the kind, or a run of decisions, `001–024 · 15/10–23/10`.
    pub label: String,
    pub notes: Vec<Note>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Sun {
    pub notes: Vec<Note>,
    /// The date of the newest status note.
    pub updated: Option<String>,
    /// The date of the newest decision.
    pub last_decision: Option<String>,
    /// The newest status is older than the newest decision, or there is none while decisions exist.
    pub stale: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct System {
    pub name: String,
    /// None for the center, which has no status.
    pub sun: Option<Sun>,
    /// Knowledge, lessons, notes outside the usual folders, then the runs of decisions; only
    /// those that hold notes.
    pub parts: Vec<Part>,
    /// More than `GALAXY_FROM` notes: drawn as a galaxy of its parts.
    pub galaxy: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Atlas {
    pub center: System,
    pub systems: Vec<System>,
    /// What could not be read; the rest of the atlas is still drawn.
    pub warnings: Vec<String>,
}

/// The memory's folder: `~/.kindric/memory`, or the one `KINDRIC_MEMORY_DIR` names.
pub fn default_root() -> Result<PathBuf, String> {
    kindric_accounts::memory::Memory::default_root().map_err(|error| format!("cannot find the memory: {error}"))
}

/// Reads the whole memory under `root`. A missing root gives an empty atlas.
pub fn read(root: &Path) -> Atlas {
    let mut warnings = Vec::new();
    let center = read_center(root, &mut warnings);
    let mut systems = Vec::new();
    match fs::read_dir(root.join(PROJECTS)) {
        Ok(entries) => {
            let mut zones: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
            zones.sort_by_key(|zone| zone.file_name().map(|name| name.to_string_lossy().to_lowercase()));
            for zone in zones {
                systems.push(read_zone(root, &zone, &mut warnings));
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {},
        Err(error) => warnings.push(format!("{PROJECTS}: {error}")),
    }
    Atlas { center, systems, warnings }
}

fn read_center(root: &Path, warnings: &mut Vec<String>) -> System {
    let parts = CENTER
        .iter()
        .map(|name| Part { kind: (*name).to_owned(), label: (*name).to_owned(), notes: notes_in(root, &root.join(name), warnings) })
        .filter(|part| !part.notes.is_empty())
        .collect();
    System { name: String::new(), sun: None, parts, galaxy: false }
}

fn read_zone(root: &Path, zone: &Path, warnings: &mut Vec<String>) -> System {
    let name = zone.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let mut indexes = ZoneIndexes::new(zone);
    let mut of_zone = |notes: Vec<Note>| zone_notes(root, notes, &mut indexes);
    let status = of_zone(notes_in(root, &zone.join(STATUS), warnings));
    let mut folders = PLANETS.iter().map(|planet| of_zone(notes_in(root, &zone.join(planet), warnings)));
    let (decisions, knowledge, lessons) = (folders.next().unwrap_or_default(), folders.next().unwrap_or_default(), folders.next().unwrap_or_default());
    let last_decision = decisions.iter().filter_map(|note| note.date.clone()).max();
    let updated = status.iter().filter_map(|note| note.date.clone()).max();
    let stale = match (&updated, &last_decision) {
        (Some(updated), Some(decision)) => updated < decision,
        (None, Some(_)) => true,
        _ => false,
    };
    let others = of_zone(other_notes(root, zone, warnings));
    let base = relative(root, zone);
    let mut parts: Vec<Part> = [("knowledge", knowledge, format!("{base}/knowledge/")), ("lessons", lessons, format!("{base}/lessons/")), ("others", others, format!("{base}/"))]
        .into_iter()
        .flat_map(|(kind, notes, folder)| folder_runs(kind, &folder, notes))
        .collect();
    parts.extend(decision_runs(decisions));
    let count = status.len() + parts.iter().map(|part| part.notes.len()).sum::<usize>();
    System { name, sun: Some(Sun { notes: status, updated, last_decision, stale }), parts, galaxy: count > GALAXY_FROM }
}

/// The notes of one kind, a part per folder under `folder` (its own notes first), each cut in runs
/// of `PART_SIZE`: no star holds hundreds of planets (decision 704). Named by the kind, then the
/// folder's own name, then `2/3` for the runs of a folder cut in several.
fn folder_runs(kind: &str, folder: &str, notes: Vec<Note>) -> Vec<Part> {
    let mut by_folder: BTreeMap<String, Vec<Note>> = BTreeMap::new();
    for note in notes {
        let inside = note.path.strip_prefix(folder).unwrap_or(&note.path);
        let sub = inside.rsplit_once('/').map_or(String::new(), |(sub, _)| sub.to_owned());
        by_folder.entry(sub).or_default().push(note);
    }
    let mut parts = Vec::new();
    for (sub, mut notes) in by_folder {
        let last = sub.rsplit('/').next().unwrap_or_default();
        let name = if last.is_empty() { kind.to_owned() } else { format!("{kind} · {last}") };
        let runs = notes.len().div_ceil(PART_SIZE);
        for run in 1..=runs {
            let rest = notes.split_off(notes.len().min(PART_SIZE));
            let notes = std::mem::replace(&mut notes, rest);
            let label = if runs == 1 { name.clone() } else { format!("{name} · {run}/{runs}") };
            parts.push(Part { kind: kind.to_owned(), label, notes });
        }
    }
    parts
}

/// The decisions in runs of `PART_SIZE`, oldest first, each named by its numbers and its days.
fn decision_runs(mut decisions: Vec<Note>) -> Vec<Part> {
    decisions.sort_by(|one, other| one.path.cmp(&other.path));
    let mut runs = Vec::new();
    while !decisions.is_empty() {
        let rest = decisions.split_off(decisions.len().min(PART_SIZE));
        let run = std::mem::replace(&mut decisions, rest);
        let first = run.first().map(decision_mark).unwrap_or_default();
        let last = run.last().map(decision_mark).unwrap_or_default();
        let numbers = if first.0 == last.0 { first.0.clone() } else { format!("{}–{}", first.0, last.0) };
        let days = if first.1 == last.1 { first.1 } else { format!("{}–{}", first.1, last.1) };
        let label = if days.is_empty() { numbers } else { format!("{numbers} · {days}") };
        runs.push(Part { kind: "decisions".to_owned(), label, notes: run });
    }
    runs
}

/// `…/2026-10-15-002.md` → (`002`, `15/10`); a name without that shape gives itself and no day.
fn decision_mark(note: &Note) -> (String, String) {
    let name = note.path.rsplit('/').next().unwrap_or_default();
    let stem = name.strip_suffix(".md").unwrap_or(name);
    let number = stem.get(11..).filter(|_| leading_date(stem).is_some()).unwrap_or(stem).to_owned();
    let day = note.date.as_deref().filter(|date| date.len() == 10).map(|date| format!("{}/{}", &date[8..10], &date[5..7])).unwrap_or_default();
    (number, day)
}

/// The notes of a zone that are in none of its usual folders.
fn other_notes(root: &Path, zone: &Path, warnings: &mut Vec<String>) -> Vec<Note> {
    let base = relative(root, zone);
    let usual: Vec<String> = PLANETS.iter().chain(&[STATUS]).map(|folder| format!("{base}/{folder}/")).collect();
    let zone_files: Vec<String> = ZONE_FILES.iter().map(|file| format!("{base}/{file}")).collect();
    markdown_under(root, zone, warnings)
        .into_iter()
        .filter(|path| {
            let path = relative(root, path);
            !usual.iter().any(|folder| path.starts_with(folder.as_str())) && !zone_files.contains(&path)
        })
        .map(|path| note(root, &path))
        .collect()
}

/// Every note under `folder`, sorted by path.
fn notes_in(root: &Path, folder: &Path, warnings: &mut Vec<String>) -> Vec<Note> {
    markdown_under(root, folder, warnings).iter().map(|path| note(root, path)).collect()
}

/// The notes of a zone, each marked lost when its index does not name it. A folder's own index is
/// drawn, so its problems can be opened, but is never lost: it is no note.
fn zone_notes(root: &Path, notes: Vec<Note>, indexes: &mut ZoneIndexes) -> Vec<Note> {
    notes
        .into_iter()
        .map(|note| {
            let index = note.path.rsplit('/').next() == Some(INDEX);
            Note { lost: !index && indexes.lost_from(&root.join(&note.path)).is_some(), ..note }
        })
        .collect()
}

/// Every `.md` under `folder`, sorted; a folder that cannot be read is a warning.
fn markdown_under(root: &Path, folder: &Path, warnings: &mut Vec<String>) -> Vec<PathBuf> {
    match files_under(folder) {
        Ok(files) => files.into_iter().filter(|path| path.extension().is_some_and(|extension| extension == "md")).collect(),
        Err(error) => {
            warnings.push(format!("{}: {error}", relative(root, folder)));
            Vec::new()
        },
    }
}

fn note(root: &Path, path: &Path) -> Note {
    let text = fs::read_to_string(path).unwrap_or_default();
    let header = header_of(&text);
    let file_name = path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let description = field(header, "description").unwrap_or_else(|| file_name.clone());
    // A decision's name holds the day it was taken; its header may be the day it was converted.
    let date = leading_date(&file_name).or_else(|| field(header, "updated"));
    Note { path: relative(root, path), description, date, lost: false, bytes: text.len() as u64 }
}

/// The `INDEX.md` that lists the note at `path`, a file of `zone`: the nearest one up from the
/// note's folder, else the zone's, missing or not (Pro's decision 2026-12-08-8: a folder may list
/// its own notes, the zone's index then lists the folder).
pub(crate) fn nearest_index(zone: &Path, path: &Path) -> PathBuf {
    path.ancestors()
        .skip(1)
        .take_while(|folder| folder.starts_with(zone) && *folder != zone)
        .map(|folder| folder.join(INDEX))
        .find(|index| fs::symlink_metadata(index).is_ok())
        .unwrap_or_else(|| zone.join(INDEX))
}

/// The indexes of a zone, each read once.
pub(crate) struct ZoneIndexes<'a> {
    zone: &'a Path,
    texts: BTreeMap<PathBuf, String>,
}

impl<'a> ZoneIndexes<'a> {
    pub(crate) fn new(zone: &'a Path) -> Self {
        Self { zone, texts: BTreeMap::new() }
    }

    /// The index that should name the note at `path` and does not; None when it does.
    pub(crate) fn lost_from(&mut self, path: &Path) -> Option<PathBuf> {
        let index = nearest_index(self.zone, path);
        let from_index = relative(index.parent().unwrap_or(self.zone), path);
        let text = self.texts.entry(index.clone()).or_insert_with(|| fs::read_to_string(&index).unwrap_or_default());
        (!is_indexed(&from_index, text)).then_some(index)
    }
}

/// Whether the index names the note (`knowledge/tests.md`, the path from the index's folder) as a
/// whole name or its folder alone (`decisions/ :`); `knowledge/tests.md` does not name the folder
/// `knowledge/`, nor does `max.md` name `x.md`.
pub(crate) fn is_indexed(from_index: &str, index: &str) -> bool {
    if names_file(index, from_index) {
        return true;
    }
    // `- knowledge/github.md, x.md, threads.md : …` names x.md too.
    if let Some((folder, file)) = from_index.rsplit_once('/') {
        let folder = format!("{folder}/");
        if index.lines().any(|line| line.contains(&folder) && names_file(line, file)) {
            return true;
        }
    }
    let mut folder = String::new();
    for part in from_index.split('/').collect::<Vec<_>>().split_last().map_or(&[][..], |(_, folders)| folders) {
        folder.push_str(part);
        folder.push('/');
        if names_alone(index, &folder) {
            return true;
        }
    }
    false
}

/// Whether `file` appears in `line` as a whole name: `x.md` is not in `index.md`.
fn names_file(line: &str, file: &str) -> bool {
    line.match_indices(file).any(|(start, _)| {
        line[..start].chars().next_back().is_none_or(|before| !(before.is_alphanumeric() || "-_.".contains(before)))
    })
}

/// Whether `folder` appears in `index` with no file name right after it.
fn names_alone(index: &str, folder: &str) -> bool {
    index.match_indices(folder).any(|(start, _)| {
        index[start + folder.len()..].chars().next().is_none_or(|next| !(next.is_alphanumeric() || "-_.".contains(next)))
    })
}

/// The header between the opening `---` and the next one; empty without one.
pub(crate) fn header_of(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return "";
    };
    rest.find("\n---").map_or("", |end| &rest[..end])
}

pub(crate) fn field(header: &str, name: &str) -> Option<String> {
    header.lines().find_map(|line| {
        let value = line.strip_prefix(name)?.strip_prefix(':')?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// `2026-11-12-266.md` → `2026-11-12`.
pub(crate) fn leading_date(name: &str) -> Option<String> {
    let date = name.get(..10)?;
    is_date(date).then(|| date.to_owned())
}

fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| if index == 4 || index == 7 { *byte == b'-' } else { byte.is_ascii_digit() })
}

/// A lesson is `- 2026-10-29 subject : what happened`; given again, it gets one more date before
/// the ` : ` (`- 2026-11-09 README, 2026-11-11 … : …`), or says « Récidive du … ». Dates after
/// the ` : ` are references.
pub(crate) fn is_repeated_lesson(line: &str) -> bool {
    line.starts_with("- ") && (dates_before_subject(line) > 1 || line.to_lowercase().contains("récidive"))
}

fn dates_before_subject(line: &str) -> usize {
    let head = line.find(" : ").map_or(line, |end| &line[..end]);
    (0..head.len().saturating_sub(9)).filter(|start| head.get(*start..start + 10).is_some_and(is_date)).count()
}

/// `path` from `base`, with `/` between its parts on every system.
pub(crate) fn relative(base: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(base).unwrap_or(path);
    inside.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// The paths of the notes whose text holds every word of `query`, case ignored.
pub fn search(root: &Path, query: &str) -> Vec<String> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let Ok(files) = files_under(root) else {
        return Vec::new();
    };
    files
        .iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .filter(|path| fs::read_to_string(path).is_ok_and(|text| {
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        }))
        .map(|path| relative(root, path))
        .collect()
}

/// The text of the note at `path`, from the memory's root. Only a `.md` file inside the root.
pub fn read_note(root: &Path, path: &str) -> Result<String, String> {
    let real = note_file(root, path)?;
    fs::read_to_string(&real).map_err(|error| format!("{path}: {error}"))
}

/// The file of the note at `path`, from the memory's root: a `.md` file inside the root, links
/// followed.
fn note_file(root: &Path, path: &str) -> Result<PathBuf, String> {
    let inside = Path::new(path);
    let plain = inside.components().all(|part| matches!(part, Component::Normal(_)));
    if !plain || inside.extension().is_none_or(|extension| extension != "md") {
        return Err(format!("{path}: not a note of the memory"));
    }
    let real_root = fs::canonicalize(root).map_err(|error| format!("{}: {error}", root.display()))?;
    let real = fs::canonicalize(root.join(inside)).map_err(|error| format!("{path}: {error}"))?;
    if !real.starts_with(&real_root) {
        return Err(format!("{path}: outside the memory"));
    }
    Ok(real)
}

/// Repairs a lost note (decision 337): puts the note at `path`, from the memory's root, in its
/// index, the nearest `INDEX.md` up from its folder, else its project's, as the memory's rule asks
/// of a new note: the line `- <path from the index's folder> : <description>` added at the end,
/// the rest of the file left as it is (a missing index is created). Gives that line. Refused for a
/// note outside a project, for the files of a zone that are not notes, and for a note the index
/// already names.
pub fn index_note(root: &Path, path: &str) -> Result<String, String> {
    let mut parts = path.splitn(3, '/');
    let (Some(PROJECTS), Some(zone), Some(from_zone)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(format!("{path}: not a note of a project"));
    };
    if ZONE_FILES.contains(&from_zone) || from_zone.rsplit('/').next() == Some(INDEX) {
        return Err(format!("{path}: not a note"));
    }
    let text = fs::read_to_string(note_file(root, path)?).map_err(|error| format!("{path}: {error}"))?;
    let zone_dir = root.join(PROJECTS).join(zone);
    let note = root.join(path);
    let (index_file, index) = writable_index(root, &nearest_index(&zone_dir, &note))?;
    let shown = relative(root, &index_file);
    let from_index = relative(index_file.parent().unwrap_or(&zone_dir), &note);
    if is_indexed(&from_index, &index) {
        return Err(format!("{path}: already in {shown}"));
    }
    let line = format!("- {from_index} : {}", description_of(&text, &from_index));
    let start = if index.is_empty() || index.ends_with('\n') { "" } else { "\n" };
    append(&index_file, &format!("{start}{line}\n")).map_err(|error| format!("{shown}: {error}"))?;
    Ok(line)
}

/// The header's description, else the file's name.
fn description_of(text: &str, path: &str) -> String {
    field(header_of(text), "description").unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_owned())
}

/// An index kindric is about to write, with its text, empty when it is missing. Refused when it is
/// a link: it could lead out of the memory.
fn writable_index(root: &Path, index_file: &Path) -> Result<(PathBuf, String), String> {
    let shown = relative(root, index_file);
    if fs::symlink_metadata(index_file).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(format!("{shown} is a link: kindric does not write through it"));
    }
    match fs::read_to_string(index_file) {
        Ok(index) => Ok((index_file.to_path_buf(), index)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((index_file.to_path_buf(), String::new())),
        Err(error) => Err(format!("{shown}: {error}")),
    }
}

/// The folder of a zone's put-away status notes, from the zone.
const ARCHIVE_FOLDER: &str = "status/archive/";
/// What the line naming the archive folder says of it.
const ARCHIVE_DESCRIPTION: &str = "old status notes, history only";

/// The file and text of a note kindric may change: inside the memory, not a link, not a decision
/// (never written again), not a note of the user (no header, or `author: human`, decision 109).
pub(crate) fn changeable_note(root: &Path, path: &str) -> Result<(PathBuf, String), String> {
    let file = note_file(root, path)?;
    if fs::symlink_metadata(root.join(path)).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(format!("{path} is a link: kindric does not write through it"));
    }
    if path.split('/').any(|part| part == "decisions") {
        return Err(format!("{path} is a decision: decisions are never written again"));
    }
    let text = fs::read_to_string(&file).map_err(|error| format!("{path}: {error}"))?;
    let header = header_of(&text);
    if header.is_empty() || field(header, "author").is_some_and(|author| author == "human") {
        return Err(format!("{path} is a note of the user: kindric does not change it"));
    }
    Ok((file, text))
}

/// Puts a status note away (decision 540): `projets/<zone>/status/<name>.md` moves to
/// `status/archive/`. In the note's index (the nearest `INDEX.md` up from its folder, else its
/// project's) the lines that name it alone go, and the index gets one line for the archive folder
/// once, so the notes there stay indexed; an archive folder with its own `INDEX.md` gets the
/// note's line there too. Gives the new path. Refused for anything but a status note kindric may
/// change, and when a note of that name is already put away.
pub fn archive_status(root: &Path, path: &str) -> Result<String, String> {
    let mut parts = path.splitn(3, '/');
    let (Some(PROJECTS), Some(zone), Some(from_zone)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(format!("{path}: not a note of a project"));
    };
    let Some(name) = from_zone.strip_prefix("status/").filter(|name| !name.contains('/')) else {
        return Err(format!("{path}: only a status note is put away"));
    };
    let (file, text) = changeable_note(root, path)?;
    let zone_dir = root.join(PROJECTS).join(zone);
    let note = root.join(path);
    let (index_file, index) = writable_index(root, &nearest_index(&zone_dir, &note))?;
    let index_folder = index_file.parent().unwrap_or(&zone_dir);
    let archive = zone_dir.join(ARCHIVE_FOLDER);
    let target = archive.join(name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(format!("{PROJECTS}/{zone}/{ARCHIVE_FOLDER}{name} already exists"));
    }
    let archive_index = archive.join(INDEX);
    let own_index = fs::symlink_metadata(&archive_index).is_ok().then(|| writable_index(root, &archive_index)).transpose()?;
    let kept = index_without(&index, &relative(index_folder, &note), &format!("{}/", relative(index_folder, &archive)));
    let shown = relative(root, &index_file);
    fs::create_dir_all(&archive).map_err(|error| format!("{PROJECTS}/{zone}/{ARCHIVE_FOLDER}: {error}"))?;
    fs::rename(&file, &target).map_err(|error| format!("{path}: {error}"))?;
    fs::write(&index_file, kept).map_err(|error| format!("{shown}: {error}"))?;
    if let Some((archive_index, archive_text)) = own_index.filter(|(_, text)| !is_indexed(name, text)) {
        let start = if archive_text.is_empty() || archive_text.ends_with('\n') { "" } else { "\n" };
        let line = format!("{start}- {name} : {}\n", description_of(&text, name));
        append(&archive_index, &line).map_err(|error| format!("{}: {error}", relative(root, &archive_index)))?;
    }
    Ok(format!("{PROJECTS}/{zone}/{ARCHIVE_FOLDER}{name}"))
}

/// `index` without the lines that name `from_index` and no other file, with a line for
/// `archive_folder` added at the end when no line names it alone.
fn index_without(index: &str, from_index: &str, archive_folder: &str) -> String {
    let mut kept: String = index
        .split_inclusive('\n')
        .filter(|line| {
            let words = crate::memory_health::md_words(line);
            !(words.len() == 1 && words[0].1 == from_index)
        })
        .collect();
    if !names_alone(&kept, archive_folder) {
        if !kept.is_empty() && !kept.ends_with('\n') {
            kept.push('\n');
        }
        kept.push_str(&format!("- {archive_folder} : {ARCHIVE_DESCRIPTION}\n"));
    }
    kept
}

/// Adds `text` at the end of `file`, which is created if missing: what sessions wrote meanwhile
/// is kept.
fn append(file: &Path, text: &str) -> io::Result<()> {
    let mut opened = fs::OpenOptions::new().append(true).create(true).open(file)?;
    io::Write::write_all(&mut opened, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-atlas-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn header(description: &str, updated: &str) -> String {
        format!("---\ndescription: {description}\nauthor: claude\nupdated: {updated}\n---\n\n- a fact\n")
    }

    #[test]
    fn a_status_older_than_the_last_decision_is_stale() {
        let root = scratch("stale");
        write(&root, "projets/api/status/api.md", &header("where it stands", "2026-11-06"));
        write(&root, "projets/api/decisions/2026-11-12-001.md", "no header");
        write(&root, "projets/web/status/web.md", &header("where it stands", "2026-11-12"));
        write(&root, "projets/web/decisions/2026-11-12-001.md", "no header");
        write(&root, "projets/new/decisions/2026-11-01-001.md", "no header");
        // Converted on 06/11, taken on 01/11: the status of 03/11 came after it.
        write(&root, "projets/old/status/old.md", &header("where it stands", "2026-11-03"));
        write(&root, "projets/old/decisions/2026-11-01-001.md", &header("a choice", "2026-11-06"));
        let atlas = read(&root);
        let sun = |name: &str| atlas.systems.iter().find(|system| system.name == name).unwrap().sun.as_ref().unwrap();
        assert!(sun("api").stale, "status of 06/11, decision of 12/11");
        assert_eq!(sun("api").updated.as_deref(), Some("2026-11-06"));
        assert_eq!(sun("api").last_decision.as_deref(), Some("2026-11-12"));
        assert!(!sun("web").stale, "the same day is not stale");
        assert!(sun("new").stale, "decisions without any status");
        assert!(!sun("old").stale, "a decision's date is in its name");
        assert_eq!(sun("old").last_decision.as_deref(), Some("2026-11-01"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_newest_status_note_sets_the_sun() {
        let root = scratch("newest");
        write(&root, "projets/api/status/old-campaign.md", &header("done long ago", "2026-10-01"));
        write(&root, "projets/api/status/api.md", &header("where it stands", "2026-11-12"));
        write(&root, "projets/api/decisions/2026-11-10-001.md", "no header");
        let atlas = read(&root);
        assert!(!atlas.systems[0].sun.as_ref().unwrap().stale, "an old finished campaign does not pale the sun");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_dates_before_the_subject_make_a_lesson_repeated() {
        assert_eq!(dates_before_subject("- 2026-10-29 menu : radio buttons (voir 2026-11-03)"), 1);
        assert_eq!(dates_before_subject("- 2026-11-09 README, 2026-11-11 (fusion), 2026-11-12 commit : git refused"), 3);
        assert!(!is_repeated_lesson("- 2026-10-29 a : once (voir 2026-11-03)"));
        assert!(is_repeated_lesson("- 2026-11-01 b, 2026-11-05 b : twice"));
        assert!(is_repeated_lesson("- 2026-11-05 d : again. Récidive du 2026-11-02 (one point at a time)"));
        assert!(!is_repeated_lesson("2026-11-01 b, 2026-11-05 b : not a line of the list"));
        let root = scratch("lessons");
        let lessons = "---\ndescription: corrections\n---\n\n- 2026-10-29 a : once\n";
        write(&root, "projets/api/lessons/lecons.md", lessons);
        let atlas = read(&root);
        let part = atlas.systems[0].parts.iter().find(|part| part.kind == "lessons").unwrap();
        assert_eq!(part.notes[0].description, "corrections");
        assert_eq!(part.notes[0].bytes, lessons.len() as u64);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn knowledge_comes_a_part_per_folder_cut_in_runs() {
        let root = scratch("folders");
        write(&root, "projets/big/knowledge/top.md", "at the root");
        write(&root, "projets/big/knowledge/a/one.md", "in a");
        for number in 1..=50 {
            write(&root, &format!("projets/big/knowledge/b/c/{number:03}.md"), "deep");
        }
        let atlas = read(&root);
        let parts: Vec<(&str, usize)> = atlas.systems[0].parts.iter().map(|part| (part.label.as_str(), part.notes.len())).collect();
        assert_eq!(parts, [("knowledge", 1), ("knowledge · a", 1), ("knowledge · c · 1/3", 24), ("knowledge · c · 2/3", 24), ("knowledge · c · 3/3", 2)]);
        assert!(atlas.systems[0].parts.iter().all(|part| part.kind == "knowledge"));
        assert_eq!(atlas.systems[0].parts[2].notes[0].path, "projets/big/knowledge/b/c/001.md");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn decisions_come_in_runs_named_by_their_numbers_and_days() {
        let root = scratch("runs");
        write(&root, "projets/big/status/big.md", &header("where", "2026-11-12"));
        for number in 1..=50 {
            let day = if number <= 24 { "2026-10-15" } else { "2026-10-23" };
            write(&root, &format!("projets/big/decisions/{day}-{number:03}.md"), "a choice");
        }
        write(&root, "projets/small/decisions/2026-11-01-001.md", "a choice");
        let atlas = read(&root);
        let big = &atlas.systems[0];
        let labels: Vec<&str> = big.parts.iter().map(|part| part.label.as_str()).collect();
        assert_eq!(labels, ["001–024 · 15/10", "025–048 · 23/10", "049–050 · 23/10"]);
        assert_eq!(big.parts[0].notes.len(), PART_SIZE);
        assert!(big.galaxy, "51 notes");
        assert!(!atlas.systems[1].galaxy);
        assert_eq!(atlas.systems[1].parts[0].label, "001 · 01/11");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_note_its_index_does_not_mention_is_lost() {
        let root = scratch("lost");
        write(&root, "projets/api/INDEX.md", "- status/api.md : where\n- decisions/ : 2 decisions\n- knowledge/tests.md, x.md : tests\n");
        write(&root, "projets/api/knowledge/x.md", &header("named after its folder's line", "2026-11-12"));
        write(&root, "projets/api/knowledge/max.md", &header("max.md is not x.md", "2026-11-12"));
        write(&root, "projets/api/status/api.md", &header("where", "2026-11-12"));
        write(&root, "projets/api/decisions/2026-11-12-001.md", "no header");
        write(&root, "projets/api/knowledge/tests.md", &header("tests", "2026-11-12"));
        write(&root, "projets/api/knowledge/forgotten.md", &header("forgotten", "2026-11-12"));
        write(&root, "projets/api/claude.md", "given to sessions");
        let atlas = read(&root);
        let system = &atlas.systems[0];
        let lost: Vec<&str> = system
            .parts
            .iter()
            .flat_map(|part| &part.notes)
            .chain(&system.sun.as_ref().unwrap().notes)
            .filter(|note| note.lost)
            .map(|note| note.path.as_str())
            .collect();
        assert_eq!(lost, ["projets/api/knowledge/forgotten.md", "projets/api/knowledge/max.md"]);
        assert!(!system.parts.iter().any(|part| part.kind == "others"), "claude.md and INDEX.md are not notes: {:?}", system.parts);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_center_holds_what_belongs_to_no_project() {
        let root = scratch("center");
        write(&root, "global/regles.md", &header("rules", "2026-11-01"));
        write(&root, "skills/rust/SKILL.md", &header("rust pitfalls", "2026-11-02"));
        write(&root, "projets/api/notes/idea.md", &header("an idea", "2026-11-03"));
        let atlas = read(&root);
        let names: Vec<&str> = atlas.center.parts.iter().map(|part| part.label.as_str()).collect();
        assert_eq!(names, ["global", "skills"], "empty folders are left out");
        assert_eq!(atlas.center.parts[0].notes[0].description, "rules");
        assert_eq!(atlas.center.parts[1].notes[0].path, "skills/rust/SKILL.md");
        assert!(!atlas.center.parts[0].notes[0].lost, "the center has no index to miss");
        let others = atlas.systems[0].parts.iter().find(|part| part.kind == "others").unwrap();
        assert_eq!(others.notes[0].path, "projets/api/notes/idea.md", "a project's own folder is kept, not dropped");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_memory_is_an_empty_atlas() {
        let atlas = read(Path::new("/no/such/memory"));
        assert!(atlas.systems.is_empty());
        assert!(atlas.warnings.is_empty(), "{:?}", atlas.warnings);
    }

    #[test]
    fn search_needs_every_word() {
        let root = scratch("search");
        write(&root, "projets/api/decisions/2026-11-12-001.md", "Le thème Paper de Claude Code");
        write(&root, "projets/api/decisions/2026-11-12-002.md", "le thème ember");
        assert_eq!(search(&root, "THÈME paper"), ["projets/api/decisions/2026-11-12-001.md"]);
        assert_eq!(search(&root, "thème").len(), 2);
        assert!(search(&root, "  ").is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_note_inside_the_memory_is_read() {
        let root = scratch("read");
        write(&root, "global/regles.md", "the rules");
        write(&root, "global/secret.txt", "not a note");
        assert_eq!(read_note(&root, "global/regles.md").unwrap(), "the rules");
        assert!(read_note(&root, "../outside.md").is_err());
        assert!(read_note(&root, "/etc/passwd.md").is_err());
        assert!(read_note(&root, "global/secret.txt").is_err());
        assert!(read_note(&root, "global/missing.md").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_note_is_judged_by_the_nearest_index_up_from_its_folder() {
        let root = scratch("nearest");
        write(&root, "projets/api/INDEX.md", "- knowledge/ : all\n- knowledge/b.md : named here only\n");
        write(&root, "projets/api/knowledge/INDEX.md", "- a.md : a\n- max.md : max\n- sub/ : a folder without its own index\n");
        for name in ["a", "b", "max", "x", "sub/c"] {
            write(&root, &format!("projets/api/knowledge/{name}.md"), &header(name, "2026-12-08"));
        }
        write(&root, "projets/api/status/now.md", &header("now", "2026-12-08"));
        let atlas = read(&root);
        let system = &atlas.systems[0];
        let notes: Vec<&Note> = system.parts.iter().flat_map(|part| &part.notes).chain(&system.sun.as_ref().unwrap().notes).collect();
        let mut lost: Vec<&str> = notes.iter().filter(|note| note.lost).map(|note| note.path.as_str()).collect();
        lost.sort_unstable();
        assert_eq!(lost, ["projets/api/knowledge/b.md", "projets/api/knowledge/x.md", "projets/api/status/now.md"]);
        assert!(notes.iter().any(|note| note.path == "projets/api/knowledge/INDEX.md"), "a folder's index is drawn, its problems opened");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_lost_note_is_added_to_the_nearest_index() {
        let root = scratch("nearest-repair");
        write(&root, "projets/api/INDEX.md", "- knowledge/ : all\n");
        write(&root, "projets/api/knowledge/INDEX.md", "- a.md : a");
        write(&root, "projets/api/knowledge/b.md", &header("the b note", "2026-12-08"));
        assert_eq!(index_note(&root, "projets/api/knowledge/b.md"), Ok("- b.md : the b note".to_owned()));
        assert_eq!(fs::read_to_string(root.join("projets/api/knowledge/INDEX.md")).unwrap(), "- a.md : a\n- b.md : the b note\n");
        assert_eq!(fs::read_to_string(root.join("projets/api/INDEX.md")).unwrap(), "- knowledge/ : all\n", "untouched");
        assert!(index_note(&root, "projets/api/knowledge/b.md").unwrap_err().contains("already in projets/api/knowledge/INDEX.md"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_status_note_put_away_leaves_the_index_of_its_folder() {
        let root = scratch("nearest-archive");
        write(&root, "projets/api/INDEX.md", "- status/ : where it is\n");
        write(&root, "projets/api/status/INDEX.md", "- old.md : where it was\n- now.md : where it is\n");
        write(&root, "projets/api/status/old.md", &header("where it was", "2026-11-06"));
        write(&root, "projets/api/status/now.md", &header("where it is", "2026-12-01"));
        assert_eq!(archive_status(&root, "projets/api/status/old.md").unwrap(), "projets/api/status/archive/old.md");
        assert_eq!(fs::read_to_string(root.join("projets/api/status/INDEX.md")).unwrap(), "- now.md : where it is\n- archive/ : old status notes, history only\n");
        assert_eq!(fs::read_to_string(root.join("projets/api/INDEX.md")).unwrap(), "- status/ : where it is\n", "untouched");
        // An archive with its own index gets the note's line there.
        write(&root, "projets/api/status/archive/INDEX.md", "- old.md : where it was\n");
        archive_status(&root, "projets/api/status/now.md").unwrap();
        assert_eq!(fs::read_to_string(root.join("projets/api/status/archive/INDEX.md")).unwrap(), "- old.md : where it was\n- now.md : where it is\n");
        assert_eq!(fs::read_to_string(root.join("projets/api/status/INDEX.md")).unwrap(), "- archive/ : old status notes, history only\n");
        assert!(read(&root).systems[0].sun.as_ref().unwrap().notes.iter().all(|note| !note.lost));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_lost_note_is_added_at_the_end_of_its_index() {
        let root = scratch("index-note");
        let index = "# Memory of app\n\n- status/app.md : where it is";
        write(&root, "projets/app/INDEX.md", index);
        write(&root, "projets/app/knowledge/ports.md", &format!("{}the ports", header("which port each service takes", "2026-11-20")));
        write(&root, "projets/app/notes.md", "no header");
        assert!(read(&root).systems[0].parts.iter().flat_map(|part| &part.notes).all(|note| note.lost));
        assert_eq!(index_note(&root, "projets/app/knowledge/ports.md"), Ok("- knowledge/ports.md : which port each service takes".to_owned()));
        assert_eq!(index_note(&root, "projets/app/notes.md"), Ok("- notes.md : notes.md".to_owned()), "no description: its name");
        let written = fs::read_to_string(root.join("projets/app/INDEX.md")).unwrap();
        assert_eq!(written, format!("{index}\n- knowledge/ports.md : which port each service takes\n- notes.md : notes.md\n"), "the rest kept");
        assert!(read(&root).systems[0].parts.iter().flat_map(|part| &part.notes).all(|note| !note.lost), "repaired");
        let again = index_note(&root, "projets/app/knowledge/ports.md").unwrap_err();
        assert!(again.contains("already in projets/app/INDEX.md"), "{again}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_without_an_index_gets_one() {
        let root = scratch("index-new");
        write(&root, "projets/app/knowledge/ports.md", &header("ports", "2026-11-20"));
        assert!(index_note(&root, "projets/app/knowledge/ports.md").is_ok());
        assert_eq!(fs::read_to_string(root.join("projets/app/INDEX.md")).unwrap(), "- knowledge/ports.md : ports\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_index_that_is_a_link_is_not_written_through() {
        let root = scratch("index-link");
        write(&root, "outside.md", "kept");
        write(&root, "projets/app/knowledge/ports.md", &header("ports", "2026-11-20"));
        std::os::unix::fs::symlink(root.join("outside.md"), root.join("projets/app/INDEX.md")).unwrap();
        assert!(index_note(&root, "projets/app/knowledge/ports.md").unwrap_err().contains("is a link"));
        assert_eq!(fs::read_to_string(root.join("outside.md")).unwrap(), "kept");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_note_of_a_project_is_indexed() {
        let root = scratch("index-refused");
        write(&root, "global/rules.md", "rules");
        write(&root, "projets/app/INDEX.md", "- x\n");
        write(&root, "projets/app/claude.md", "given to sessions");
        write(&root, "projets/app/knowledge/INDEX.md", "a folder's index");
        for path in ["global/rules.md", "projets/app/claude.md", "projets/app/INDEX.md", "projets/app/knowledge/INDEX.md", "projets/app/../app/claude.md", "projets/app/missing.md", "projets/app"] {
            assert!(index_note(&root, path).is_err(), "{path}");
        }
        assert_eq!(fs::read_to_string(root.join("projets/app/INDEX.md")).unwrap(), "- x\n", "untouched");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_status_note_put_away_leaves_the_index_but_stays_indexed_by_its_folder() {
        let root = scratch("archive");
        let index = "- status/old.md : where it was\n- status/now.md : where it is\n- knowledge/a.md, status/old.md : two files\n";
        write(&root, "projets/api/INDEX.md", index);
        write(&root, "projets/api/status/old.md", &header("where it was", "2026-11-06"));
        write(&root, "projets/api/status/now.md", &header("where it is", "2026-12-01"));
        assert_eq!(archive_status(&root, "projets/api/status/old.md").unwrap(), "projets/api/status/archive/old.md");
        assert!(!root.join("projets/api/status/old.md").exists());
        assert!(root.join("projets/api/status/archive/old.md").is_file());
        let after = fs::read_to_string(root.join("projets/api/INDEX.md")).unwrap();
        assert_eq!(after, "- status/now.md : where it is\n- knowledge/a.md, status/old.md : two files\n- status/archive/ : old status notes, history only\n");
        assert!(is_indexed("status/archive/old.md", &after));
        // A second one: the archive's line is there already.
        archive_status(&root, "projets/api/status/now.md").unwrap();
        let again = fs::read_to_string(root.join("projets/api/INDEX.md")).unwrap();
        assert_eq!(again.matches("status/archive/").count(), 1);
        let atlas = read(&root);
        assert!(atlas.systems[0].sun.as_ref().unwrap().notes.iter().all(|note| !note.lost));
    }

    #[test]
    fn only_a_status_note_of_claude_not_put_away_yet_is_put_away() {
        let root = scratch("archive-refused");
        write(&root, "projets/api/INDEX.md", "- status/ : all\n");
        write(&root, "projets/api/status/mine.md", "no header, written by the user");
        write(&root, "projets/api/status/human.md", "---\nauthor: human\n---\n");
        write(&root, "projets/api/status/twice.md", &header("twice", "2026-11-06"));
        write(&root, "projets/api/status/archive/twice.md", &header("twice", "2026-11-01"));
        write(&root, "projets/api/knowledge/a.md", &header("a", "2026-11-06"));
        assert!(archive_status(&root, "projets/api/status/mine.md").unwrap_err().contains("note of the user"));
        assert!(archive_status(&root, "projets/api/status/human.md").unwrap_err().contains("note of the user"));
        assert!(archive_status(&root, "projets/api/status/twice.md").unwrap_err().contains("already exists"));
        assert!(archive_status(&root, "projets/api/knowledge/a.md").unwrap_err().contains("only a status note"));
        assert!(archive_status(&root, "projets/api/status/archive/twice.md").unwrap_err().contains("only a status note"));
        assert!(archive_status(&root, "global/regles.md").unwrap_err().contains("not a note of a project"));
        assert!(root.join("projets/api/status/mine.md").is_file());
        assert_eq!(fs::read_to_string(root.join("projets/api/INDEX.md")).unwrap(), "- status/ : all\n");
    }
}
