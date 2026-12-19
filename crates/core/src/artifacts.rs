//! Artifacts: the files a session made that are worth keeping once it is gone, copied into
//! kindric's data folder by project, `artifacts/<project>/user/` for those the user asked for and
//! `artifacts/<project>/claude/` for those Claude will need again. A group is a subfolder. The
//! members of a closed group keep theirs apart, in `closed-artifacts/<closed group>/<project>/`:
//! the other accounts never see them, and they see nothing else.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kindric_accounts::files::write_atomic;
use kindric_accounts::paths::CLOSED_ARTIFACTS_DIR;
use serde::{Deserialize, Serialize};

use crate::{images, origins, page_edit};

/// The folder of the sessions of no project.
pub const OTHER: &str = "other";
const LONGEST_GROUP: usize = 64;
/// `name-2.png` … at most this far before giving up.
const MOST_COPIES: u32 = 10_000;
/// Beside `user/` and `claude/`: the files sessions kept for the user and not yet seen, one JSON
/// line each.
const KEPT: &str = "kept.jsonl";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    User,
    Claude,
}

impl Kind {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim() {
            "user" => Ok(Self::User),
            "claude" => Ok(Self::Claude),
            other => Err(format!("\"{other}\" is not a kind of artifact: use \"user\" or \"claude\"")),
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Claude => "claude",
        }
    }
}

/// How kindric's window shows a kept file, from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    Image,
    /// An HTML file, in a frame of its own.
    Page,
    Pdf,
    Text,
    /// Not by kindric: only the system's app opens it.
    Other,
}

/// The ends of the names read as text.
const TEXT_EXTENSIONS: [&str; 52] = [
    "txt", "md", "markdown", "log", "patch", "diff", "csv", "tsv", "json", "jsonl", "yaml", "yml", "toml", "ini", "conf", "cfg", "xml", "css",
    "scss", "js", "mjs", "cjs", "jsx", "ts", "tsx", "vue", "astro", "rs", "go", "py", "rb", "php", "java", "kt", "swift", "c", "h", "cpp", "hpp",
    "cs", "asm", "s", "lua", "sql", "sh", "bash", "zsh", "fish", "ps1", "bat", "tex", "qml",
];
/// The names without an end read as text.
const TEXT_NAMES: [&str; 5] = ["makefile", "dockerfile", "license", "readme", "justfile"];
/// A larger text is left to the system's app: the window draws every line.
const LARGEST_TEXT: u64 = 1024 * 1024;

pub fn shown_as(name: &str) -> Shown {
    if images::is_image_name(name) {
        return Shown::Image;
    }
    if page_edit::is_page_name(name) {
        return Shown::Page;
    }
    let lower = name.to_lowercase();
    match lower.rsplit_once('.') {
        Some((_, "pdf")) => Shown::Pdf,
        Some((_, extension)) if TEXT_EXTENSIONS.contains(&extension) => Shown::Text,
        None if TEXT_NAMES.contains(&lower.as_str()) => Shown::Text,
        _ => Shown::Other,
    }
}

/// The text of the kept file at `path`, or why the window cannot show it.
pub fn text_of(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let size = fs::metadata(path).map_err(|error| format!("cannot read {name}: {error}"))?.len();
    if size > LARGEST_TEXT {
        return Err(format!("{name} is too large to read here ({} KiB, {} at most): open it with the system's app", size / 1024, LARGEST_TEXT / 1024));
    }
    let bytes = fs::read(path).map_err(|error| format!("cannot read {name}: {error}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{name} is not UTF-8 text: open it with the system's app"))
}

/// The folder of a project: its whole path, each character other than a letter, a digit or `-`
/// turned into `-`, as Claude Code names its transcript folders. Two projects of the same name
/// in different places stay apart.
pub fn folder_name(project_dir: &Path) -> String {
    let normal: PathBuf = project_dir.components().collect();
    normal.to_string_lossy().chars().map(|character| if character.is_ascii_alphanumeric() || character == '-' { character } else { '-' }).collect()
}

#[derive(Deserialize)]
struct ProjectEntry {
    directory: PathBuf,
}

/// The folders of the projects in `projects.json`; none when the file does not exist yet.
pub fn read_projects(data_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let path = data_dir.join("projects.json");
    let json = match fs::read_to_string(&path) {
        Ok(json) => json,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let entries: Vec<ProjectEntry> = serde_json::from_str(&json).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(entries.into_iter().map(|entry| entry.directory).collect())
}

/// The project holding `cwd`, the deepest one when projects are nested, compared by component
/// (`~/Dev/api2` is not in `~/Dev/api`): the rule of the desktop's tabs.
pub fn project_of<'a>(cwd: &Path, projects: &'a [PathBuf]) -> Option<&'a Path> {
    projects.iter().filter(|project| cwd.starts_with(project)).max_by_key(|project| project.components().count()).map(PathBuf::as_path)
}

/// Where the artifacts of a session working in `cwd` go; `closed`: the closed group of its account.
pub fn root_for(data_dir: &Path, cwd: &Path, closed: Option<&str>) -> Result<PathBuf, String> {
    let projects = read_projects(data_dir)?;
    Ok(root_of(data_dir, project_of(cwd, &projects), closed))
}

/// The project whose artifacts hold what `session_id` kept for the user, the latest file deciding;
/// when it kept none yet, the project of `directory`, where it works. None: the sessions of no
/// project. `closed`: the closed group of its account.
pub fn project_of_session(data_dir: &Path, session_id: &str, directory: &Path, closed: Option<&str>) -> Result<Option<PathBuf>, String> {
    let projects = read_projects(data_dir)?;
    let places = projects.iter().map(|project| Some(project.as_path())).chain(std::iter::once(None));
    let roots: Vec<_> = places.map(|project| (project.map(|project| project.to_string_lossy().into_owned()), root_of(data_dir, project, closed))).collect();
    Ok(match origins::kept_by(&roots, session_id).into_iter().next() {
        Some(latest) => latest.project.map(PathBuf::from),
        None => project_of(directory, &projects).map(Path::to_path_buf),
    })
}

/// The artifacts of `project` (None: the sessions of no project) for the open accounts.
pub fn root_of_project(data_dir: &Path, project: Option<&Path>) -> PathBuf {
    root_of(data_dir, project, None)
}

/// The artifacts of `project` for the members of the closed group `closed`, or for the open
/// accounts when there is none.
pub fn root_of(data_dir: &Path, project: Option<&Path>, closed: Option<&str>) -> PathBuf {
    let folder = project.map_or_else(|| OTHER.to_string(), folder_name);
    match closed {
        Some(group) => data_dir.join(CLOSED_ARTIFACTS_DIR).join(group).join(folder),
        None => data_dir.join("artifacts").join(folder),
    }
}

/// The closed groups that kept artifacts for `project`, each with its folder, by name. A folder
/// that cannot be read holds none.
pub fn closed_roots(data_dir: &Path, project: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(data_dir.join(CLOSED_ARTIFACTS_DIR)) else {
        return Vec::new();
    };
    let mut roots: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .map(|group| {
            let root = root_of(data_dir, project, Some(&group));
            (group, root)
        })
        .filter(|(_, root)| root.is_dir())
        .collect();
    roots.sort();
    roots
}

/// A group is one folder name, valid on every system.
fn check_group(group: &str) -> Result<(), String> {
    let forbidden = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    let valid = !group.is_empty()
        && group.chars().count() <= LONGEST_GROUP
        && group.trim() == group
        && !group.starts_with('.')
        && !group.contains(forbidden)
        && !group.chars().any(char::is_control);
    if valid {
        return Ok(());
    }
    Err(format!(
        "\"{group}\" cannot name a group: 1 to {LONGEST_GROUP} characters, no / \\ : * ? \" < > |, not starting with a dot"
    ))
}

/// `name`, then `stem-2.ext`, `stem-3.ext`…
fn numbered(name: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return name.to_path_buf();
    }
    let stem = name.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    match name.extension() {
        Some(extension) => PathBuf::from(format!("{stem}-{number}.{}", extension.to_string_lossy())),
        None => PathBuf::from(format!("{stem}-{number}")),
    }
}

/// Copies `source` into `root/<kind>/[group/]` under its own name. A name taken by the same
/// content gives the copy already there; a name taken by another file gets `-2`, `-3`…
/// Nothing is ever written over.
pub fn keep(root: &Path, kind: Kind, group: Option<&str>, source: &Path) -> Result<PathBuf, String> {
    let meta = fs::metadata(source).map_err(|error| format!("cannot read {}: {error}", source.display()))?;
    if meta.is_dir() {
        return Err(format!("{} is a folder: keep its files one by one", source.display()));
    }
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", source.display()));
    }
    let name = source.file_name().map(Path::new).ok_or_else(|| format!("{} has no file name", source.display()))?;
    let mut folder = root.join(kind.folder());
    if let Some(group) = group {
        check_group(group)?;
        folder.push(group);
    }
    fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {error}", folder.display()))?;
    let bytes = fs::read(source).map_err(|error| format!("cannot read {}: {error}", source.display()))?;
    for number in 1..=MOST_COPIES {
        let target = folder.join(numbered(name, number));
        match OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(mut file) => {
                file.write_all(&bytes).map_err(|error| format!("cannot write {}: {error}", target.display()))?;
                return Ok(target);
            },
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if fs::read(&target).is_ok_and(|existing| existing == bytes) {
                    return Ok(target);
                }
            },
            Err(error) => return Err(format!("cannot write {}: {error}", target.display())),
        }
    }
    Err(format!("{} already holds {MOST_COPIES} files named after {}", folder.display(), name.display()))
}

/// What `keep_each` did: the names the copies got, then one message per file left out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct KeptEach {
    pub names: Vec<String>,
    pub errors: Vec<String>,
}

/// Keeps every file of `sources` like `keep`; a file that fails leaves the others to be kept.
pub fn keep_each(root: &Path, kind: Kind, group: Option<&str>, sources: &[PathBuf]) -> KeptEach {
    let mut kept = KeptEach::default();
    for source in sources {
        match keep(root, kind, group, source) {
            Ok(target) => kept.names.push(target.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())),
            Err(error) => kept.errors.push(error),
        }
    }
    kept
}

/// The artifacts of one kind, ungrouped first then by group, each by name: paths relative to
/// `root/<kind>/`.
pub fn list(root: &Path, kind: Kind) -> Result<Vec<PathBuf>, String> {
    let folder = root.join(kind.folder());
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", folder.display())),
    };
    let mut ungrouped = Vec::new();
    let mut grouped = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = PathBuf::from(entry.file_name());
        if path.is_dir() {
            let files = fs::read_dir(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            grouped.extend(files.flatten().filter(|file| file.path().is_file()).map(|file| name.join(file.file_name())));
        } else if path.is_file() {
            ungrouped.push(name);
        }
    }
    ungrouped.sort();
    grouped.sort();
    ungrouped.extend(grouped);
    Ok(ungrouped)
}

/// A kept file as the artifacts window lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// None for an unsorted file.
    pub group: Option<String>,
    pub name: String,
    /// Seconds since 1970, 0 when the system cannot tell.
    pub modified: u64,
}

/// The files of one kind, unsorted first then by group, the newest first in each, with their dates.
pub fn entries(root: &Path, kind: Kind) -> Result<Vec<Listed>, String> {
    let folder = root.join(kind.folder());
    let mut listed = list(root, kind)?
        .into_iter()
        .map(|relative| {
            let modified = fs::metadata(folder.join(&relative))
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_secs());
            let name = relative.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let group = relative.parent().filter(|parent| !parent.as_os_str().is_empty()).map(|parent| parent.to_string_lossy().into_owned());
            Listed { group, name, modified }
        })
        .collect::<Vec<_>>();
    listed.sort_by(|a, b| a.group.cmp(&b.group).then(b.modified.cmp(&a.modified)).then_with(|| a.name.cmp(&b.name)));
    Ok(listed)
}

/// The groups of one kind, empty ones included, by name.
pub fn groups(root: &Path, kind: Kind) -> Result<Vec<String>, String> {
    let folder = root.join(kind.folder());
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", folder.display())),
    };
    let mut names: Vec<String> = entries.flatten().filter(|entry| entry.path().is_dir()).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    Ok(names)
}

/// A file name the page sends back: one plain component, never `..` or a path.
fn check_name(name: &str) -> Result<(), String> {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) if !name.contains(['/', '\\']) => Ok(()),
        _ => Err(format!("\"{name}\" is not the name of a kept file")),
    }
}

fn folder_of(root: &Path, kind: Kind, group: Option<&str>) -> Result<PathBuf, String> {
    let mut folder = root.join(kind.folder());
    if let Some(group) = group {
        check_group(group)?;
        folder.push(group);
    }
    Ok(folder)
}

/// The kept file `name` of `group` (None: unsorted), which must exist.
pub fn file_path(root: &Path, kind: Kind, group: Option<&str>, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let path = folder_of(root, kind, group)?.join(name);
    if !path.is_file() {
        return Err(format!("{name} is no longer there"));
    }
    Ok(path)
}

/// Moves a kept file to `to` (None: unsorted). A name taken there gets `-2`, `-3`…
pub fn move_to(root: &Path, kind: Kind, group: Option<&str>, name: &str, to: Option<&str>) -> Result<PathBuf, String> {
    let source = file_path(root, kind, group, name)?;
    let folder = folder_of(root, kind, to)?;
    if source.parent() == Some(folder.as_path()) {
        return Ok(source);
    }
    fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {error}", folder.display()))?;
    for number in 1..=MOST_COPIES {
        let target = folder.join(numbered(Path::new(name), number));
        if target.exists() {
            continue;
        }
        fs::rename(&source, &target).map_err(|error| format!("cannot move {name}: {error}"))?;
        origins::moved(root, &source, &target).map_err(|error| format!("{name} moved, but the session that kept it is lost: {error}"))?;
        return Ok(target);
    }
    Err(format!("{} already holds {MOST_COPIES} files named after {name}", folder.display()))
}

pub fn create_group(root: &Path, kind: Kind, group: &str) -> Result<(), String> {
    let folder = folder_of(root, kind, Some(group))?;
    fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {error}", folder.display()))
}

pub fn rename_group(root: &Path, kind: Kind, from: &str, to: &str) -> Result<(), String> {
    let source = folder_of(root, kind, Some(from))?;
    let target = folder_of(root, kind, Some(to))?;
    if !source.is_dir() {
        return Err(format!("there is no group named {from}"));
    }
    if target.exists() {
        return Err(format!("a group named {to} already exists"));
    }
    fs::rename(&source, &target).map_err(|error| format!("cannot rename {from}: {error}"))?;
    origins::moved_folder(root, &source, &target).map_err(|error| format!("{from} renamed, but the sessions that kept its files are lost: {error}"))
}

/// Removes a group: its files go back to the unsorted ones, nothing is deleted.
pub fn remove_group(root: &Path, kind: Kind, group: &str) -> Result<(), String> {
    let folder = folder_of(root, kind, Some(group))?;
    let files = fs::read_dir(&folder).map_err(|error| format!("cannot read {}: {error}", folder.display()))?;
    for file in files.flatten().filter(|file| file.path().is_file()) {
        move_to(root, kind, Some(group), &file.file_name().to_string_lossy(), None)?;
    }
    fs::remove_dir(&folder).map_err(|error| format!("cannot remove the group {group}: {error}"))
}

pub fn delete(root: &Path, kind: Kind, group: Option<&str>, name: &str) -> Result<(), String> {
    let path = file_path(root, kind, group, name)?;
    fs::remove_file(&path).map_err(|error| format!("cannot delete {name}: {error}"))?;
    origins::forget(root, &path).map_err(|error| format!("{name} deleted, but the session that kept it stays noted: {error}"))
}

/// A file a session kept for the user, as `kept.jsonl` notes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub session_id: String,
    /// None for an unsorted file.
    pub group: Option<String>,
    pub name: String,
    /// Milliseconds since 1970.
    pub at: u64,
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// Notes that `session_id` kept the user's file `name` of `group`: it is new until `mark_seen`.
pub fn note_kept(root: &Path, session_id: &str, group: Option<&str>, name: &str) -> Result<(), String> {
    let kept = Kept { session_id: session_id.to_string(), group: group.map(String::from), name: name.to_string(), at: now_millis() };
    let mut line = serde_json::to_string(&kept).map_err(|error| format!("cannot note {name}: {error}"))?;
    line.push('\n');
    fs::create_dir_all(root).map_err(|error| format!("cannot create {}: {error}", root.display()))?;
    let path = root.join(KEPT);
    // One write of the whole line: sessions keeping files at the same time never mix their lines.
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// The notes of `kept.jsonl`, unreadable lines left out; none when it does not exist.
fn read_kept(root: &Path) -> Vec<Kept> {
    let Ok(text) = fs::read_to_string(root.join(KEPT)) else {
        return Vec::new();
    };
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// The files kept for the user since the window last opened and still where they were kept,
/// each once (its latest note), oldest first.
pub fn unseen(root: &Path) -> Vec<Kept> {
    let mut fresh: Vec<Kept> = Vec::new();
    for kept in read_kept(root) {
        fresh.retain(|other| (&other.group, &other.name) != (&kept.group, &kept.name));
        fresh.push(kept);
    }
    fresh.retain(|kept| file_path(root, Kind::User, kept.group.as_deref(), &kept.name).is_ok());
    fresh
}

/// The user saw the artifacts of the project, or those `session_id` kept alone: a file kept until
/// now is no longer new, its note goes. A file kept while `kept.jsonl` is written again (a few milliseconds) loses its mark,
/// never the file itself.
pub fn mark_seen(root: &Path, session_id: Option<&str>) -> Result<(), String> {
    let notes = read_kept(root);
    let now = now_millis();
    let stays = |kept: &&Kept| kept.at > now || session_id.is_some_and(|session_id| kept.session_id != session_id);
    if notes.iter().all(|kept| stays(&kept)) {
        return Ok(());
    }
    let mut left = String::new();
    for kept in notes.iter().filter(stays) {
        left.push_str(&serde_json::to_string(kept).map_err(|error| format!("cannot note {}: {error}", kept.name))?);
        left.push('\n');
    }
    let path = root.join(KEPT);
    write_atomic(&path, &left).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-artifacts-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_name_tells_how_the_window_shows_the_file() {
        for (name, shown) in [
            ("shot.PNG", Shown::Image),
            ("report.html", Shown::Page),
            ("cv.PDF", Shown::Pdf),
            ("notes.md", Shown::Text),
            ("fix.patch", Shown::Text),
            ("Makefile", Shown::Text),
            ("clip.mp4", Shown::Other),
            ("plan.kdoc", Shown::Other),
            ("pdf", Shown::Other),
            ("makefile.old", Shown::Other),
        ] {
            assert_eq!(shown_as(name), shown, "{name}");
        }
    }

    #[test]
    fn only_a_text_of_a_readable_size_is_read() {
        let root = scratch("text");
        let file = |name: &str, bytes: &[u8]| {
            let path = root.join(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        assert_eq!(text_of(&file("a.txt", "é\n".as_bytes())).unwrap(), "é\n");
        assert!(text_of(&file("latin.txt", b"\xe9")).unwrap_err().contains("not UTF-8"));
        let large = usize::try_from(LARGEST_TEXT).unwrap() + 1;
        assert!(text_of(&file("large.log", &vec![b'a'; large])).unwrap_err().contains("too large"));
        assert!(text_of(&root.join("gone.txt")).unwrap_err().contains("gone.txt"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keep_each_keeps_the_others_when_one_file_fails() {
        let root = scratch("each");
        let sources = root.join("sources");
        fs::create_dir_all(sources.join("folder")).unwrap();
        fs::write(sources.join("a.txt"), "a").unwrap();
        fs::write(sources.join("b.png"), "b").unwrap();
        let picked = [sources.join("a.txt"), sources.join("folder"), sources.join("missing"), sources.join("b.png")];
        let kept = keep_each(&root, Kind::User, Some("notes"), &picked);
        assert_eq!(kept.names, ["a.txt", "b.png"]);
        assert_eq!(kept.errors.len(), 2);
        assert!(kept.errors[0].contains("is a folder"), "{:?}", kept.errors);
        assert!(kept.errors[1].contains("missing"), "{:?}", kept.errors);
        assert_eq!(fs::read_to_string(root.join("user").join("notes").join("a.txt")).unwrap(), "a");
        fs::write(sources.join("a.txt"), "other").unwrap();
        let again = keep_each(&root, Kind::User, Some("notes"), &[sources.join("a.txt")]);
        assert_eq!(again.names, ["a-2.txt"], "a name taken by another file is never written over");
        assert_eq!(fs::read_to_string(root.join("user").join("notes").join("a.txt")).unwrap(), "a");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_project_folder_is_named_after_its_whole_path() {
        assert_eq!(folder_name(Path::new("/home/lystriq/Dev/Proj/kindric")), "-home-lystriq-Dev-Proj-kindric");
        assert_eq!(folder_name(Path::new("/home/lystriq/Dev/Proj/app/")), "-home-lystriq-Dev-Proj-app");
        assert_eq!(folder_name(Path::new("/home/u/kindric/.claude/wt_1 é")), "-home-u-kindric--claude-wt-1--");
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_project_folder_is_named_after_its_whole_path() {
        assert_eq!(folder_name(Path::new(r"C:\Users\louis\kindric")), "C--Users-louis-kindric");
    }

    #[test]
    fn the_deepest_project_holds_the_folder() {
        let projects = [PathBuf::from("/home/u/Dev"), PathBuf::from("/home/u/Dev/api"), PathBuf::from("/home/u/Pro")];
        assert_eq!(project_of(Path::new("/home/u/Dev/api/src"), &projects), Some(Path::new("/home/u/Dev/api")));
        assert_eq!(project_of(Path::new("/home/u/Dev/api2"), &projects), Some(Path::new("/home/u/Dev")));
        assert_eq!(project_of(Path::new("/tmp/x"), &projects), None);
    }

    #[test]
    fn the_project_comes_from_projects_json_and_no_project_goes_to_other() {
        let data = scratch("root");
        let project = data.join("Dev").join("api");
        assert_eq!(root_for(&data, &project, None).unwrap(), data.join("artifacts").join(OTHER), "no projects.json yet");
        let json = serde_json::json!([{ "name": "api", "directory": project, "account": "louis" }]).to_string();
        fs::write(data.join("projects.json"), json).unwrap();
        assert_eq!(root_for(&data, &project.join("src"), None).unwrap(), data.join("artifacts").join(folder_name(&project)));
        fs::write(data.join("projects.json"), "{broken").unwrap();
        assert!(root_for(&data, &project, None).unwrap_err().contains("projects.json"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_closed_group_keeps_its_artifacts_apart_by_project() {
        let data = scratch("closed");
        let project = data.join("Pro");
        let json = serde_json::json!([{ "name": "Pro", "directory": project, "account": "pro" }]).to_string();
        fs::write(data.join("projects.json"), json).unwrap();
        let closed = root_for(&data, &project, Some("work")).unwrap();
        assert_eq!(closed, data.join(CLOSED_ARTIFACTS_DIR).join("work").join(folder_name(&project)));
        assert_ne!(closed, root_for(&data, &project, None).unwrap(), "never the open accounts' folder");
        assert_eq!(root_of(&data, None, Some("work")), data.join(CLOSED_ARTIFACTS_DIR).join("work").join(OTHER));
        assert!(closed_roots(&data, Some(&project)).is_empty(), "none before a file is kept");
        keep(&closed, Kind::User, None, &data.join("projects.json")).unwrap();
        fs::create_dir_all(root_of(&data, None, Some("other-group"))).unwrap();
        assert_eq!(closed_roots(&data, Some(&project)), [("work".to_string(), closed)], "only the groups that kept files here");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_kept_file_is_copied_and_never_written_over() {
        let root = scratch("keep");
        let made = root.join("made");
        fs::create_dir_all(&made).unwrap();
        fs::write(made.join("slide.png"), b"one").unwrap();
        let first = keep(&root.join("store"), Kind::User, None, &made.join("slide.png")).unwrap();
        assert_eq!(first, root.join("store").join("user").join("slide.png"));
        assert_eq!(keep(&root.join("store"), Kind::User, None, &made.join("slide.png")).unwrap(), first, "same content: the copy already there");
        fs::write(made.join("slide.png"), b"two").unwrap();
        let second = keep(&root.join("store"), Kind::User, None, &made.join("slide.png")).unwrap();
        assert_eq!(second, root.join("store").join("user").join("slide-2.png"));
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        assert!(made.join("slide.png").exists(), "the source stays where it is");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn groups_are_folders_and_bad_names_or_folders_are_refused() {
        let root = scratch("groups");
        fs::write(root.join("make.py"), b"print()").unwrap();
        let kept = keep(&root.join("store"), Kind::Claude, Some("carrousels"), &root.join("make.py")).unwrap();
        assert_eq!(kept, root.join("store").join("claude").join("carrousels").join("make.py"));
        for group in ["", "../x", "a/b", r"a\b", ".hidden", " padded", "a:b"] {
            assert!(keep(&root.join("store"), Kind::Claude, Some(group), &root.join("make.py")).is_err(), "{group:?}");
        }
        assert!(keep(&root.join("store"), Kind::User, None, &root).unwrap_err().contains("is a folder"));
        assert!(keep(&root.join("store"), Kind::User, None, &root.join("missing.png")).unwrap_err().contains("cannot read"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_list_gives_ungrouped_files_first_then_groups() {
        let root = scratch("list");
        for (group, name) in [(None, "b.png"), (Some("logos"), "logo.svg"), (None, "a.md"), (Some("carrousels"), "s1.png")] {
            let source = root.join(name);
            fs::write(&source, name).unwrap();
            keep(&root.join("store"), Kind::User, group, &source).unwrap();
        }
        let listed = list(&root.join("store"), Kind::User).unwrap();
        let expected: Vec<PathBuf> =
            [PathBuf::from("a.md"), PathBuf::from("b.png"), Path::new("carrousels").join("s1.png"), Path::new("logos").join("logo.svg")].into();
        assert_eq!(listed, expected);
        assert!(list(&root.join("store"), Kind::Claude).unwrap().is_empty(), "no folder yet");
        fs::remove_dir_all(root).unwrap();
    }

    fn store_with(label: &str, files: &[(Option<&str>, &str)]) -> PathBuf {
        let root = scratch(label);
        for (group, name) in files {
            let source = root.join(name);
            fs::write(&source, name).unwrap();
            keep(&root.join("store"), Kind::User, *group, &source).unwrap();
            fs::remove_file(source).unwrap();
        }
        root
    }

    fn names(root: &Path) -> Vec<(Option<String>, String)> {
        entries(&root.join("store"), Kind::User).unwrap().into_iter().map(|listed| (listed.group, listed.name)).collect()
    }

    #[test]
    fn the_window_lists_files_with_their_group_and_empty_groups_too() {
        let root = store_with("entries", &[(None, "a.png"), (Some("logos"), "l.svg")]);
        create_group(&root.join("store"), Kind::User, "empty").unwrap();
        assert_eq!(names(&root), [(None, "a.png".to_string()), (Some("logos".to_string()), "l.svg".to_string())]);
        assert!(entries(&root.join("store"), Kind::User).unwrap()[0].modified > 0);
        assert_eq!(groups(&root.join("store"), Kind::User).unwrap(), ["empty", "logos"]);
        fs::remove_dir_all(root).unwrap();
    }

    fn dated(root: &Path, group: Option<&str>, name: &str, seconds: u64) {
        let folder = root.join("store").join(Kind::User.folder());
        let path = group.map_or_else(|| folder.join(name), |group| folder.join(group).join(name));
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(seconds)).unwrap();
    }

    #[test]
    fn the_newest_file_of_each_block_comes_first() {
        let files = [(None, "old.png"), (None, "new.png"), (None, "same-b.png"), (None, "same-a.png"), (Some("logos"), "a.svg"), (Some("logos"), "b.svg")];
        let root = store_with("newest", &files);
        for (seconds, (group, name)) in [100, 300, 200, 200, 100, 200].into_iter().zip(files) {
            dated(&root, group, name, seconds);
        }
        let unsorted = |name: &str| (None, name.to_string());
        let logos = |name: &str| (Some("logos".to_string()), name.to_string());
        assert_eq!(names(&root), [unsorted("new.png"), unsorted("same-a.png"), unsorted("same-b.png"), unsorted("old.png"), logos("b.svg"), logos("a.svg")]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_session_that_kept_a_file_follows_it_through_the_window() {
        let root = store_with("origins", &[(None, "s.png")]);
        let store = root.join("store");
        let origin = origins::Origin { session_id: "s1".into(), account: "louis".into(), kept_at: 1 };
        origins::note(&store, &store.join("user").join("s.png"), origin).unwrap();
        move_to(&store, Kind::User, None, "s.png", Some("slides")).unwrap();
        rename_group(&store, Kind::User, "slides", "deck").unwrap();
        assert_eq!(origins::read(&store).keys().collect::<Vec<_>>(), ["user/deck/s.png"]);
        remove_group(&store, Kind::User, "deck").unwrap();
        assert_eq!(origins::read(&store).keys().collect::<Vec<_>>(), ["user/s.png"]);
        delete(&store, Kind::User, None, "s.png").unwrap();
        assert!(origins::read(&store).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_moves_between_groups_without_writing_over_another() {
        let root = store_with("move", &[(None, "s.png"), (Some("carrousels"), "s.png")]);
        let store = root.join("store");
        let moved = move_to(&store, Kind::User, None, "s.png", Some("carrousels")).unwrap();
        assert_eq!(moved, store.join("user").join("carrousels").join("s-2.png"));
        assert_eq!(fs::read(store.join("user").join("carrousels").join("s.png")).unwrap(), b"s.png");
        let back = move_to(&store, Kind::User, Some("carrousels"), "s-2.png", None).unwrap();
        assert_eq!(back, store.join("user").join("s-2.png"));
        assert_eq!(move_to(&store, Kind::User, None, "s-2.png", None).unwrap(), back, "already there");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_from_the_page_cannot_leave_the_store() {
        let root = store_with("names", &[(None, "a.png")]);
        let store = root.join("store");
        for name in ["../a.png", "/etc/passwd", "x/a.png", "..", ""] {
            assert!(file_path(&store, Kind::User, None, name).is_err(), "{name:?}");
            assert!(delete(&store, Kind::User, None, name).is_err(), "{name:?}");
        }
        assert!(file_path(&store, Kind::User, Some(".."), "a.png").is_err());
        assert!(move_to(&store, Kind::User, None, "a.png", Some("../out")).is_err());
        assert!(file_path(&store, Kind::User, None, "a.png").is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn groups_are_renamed_and_a_removed_group_gives_its_files_back() {
        let root = store_with("rename", &[(Some("logos"), "l.svg"), (Some("logos"), "a.png"), (None, "a.png")]);
        let store = root.join("store");
        create_group(&store, Kind::User, "taken").unwrap();
        assert!(rename_group(&store, Kind::User, "logos", "taken").unwrap_err().contains("already exists"));
        rename_group(&store, Kind::User, "logos", "brand").unwrap();
        assert!(rename_group(&store, Kind::User, "logos", "other").is_err(), "gone");
        remove_group(&store, Kind::User, "brand").unwrap();
        assert_eq!(names(&root), [(None, "a-2.png".to_string()), (None, "a.png".to_string()), (None, "l.svg".to_string())]);
        assert_eq!(groups(&store, Kind::User).unwrap(), ["taken"]);
        delete(&store, Kind::User, None, "l.svg").unwrap();
        assert!(delete(&store, Kind::User, None, "l.svg").unwrap_err().contains("no longer there"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn kinds_are_read_from_their_names() {
        assert_eq!(Kind::parse("user"), Ok(Kind::User));
        assert_eq!(Kind::parse(" claude "), Ok(Kind::Claude));
        assert!(Kind::parse("llm").is_err());
    }

    fn unseen_names(store: &Path) -> Vec<(String, Option<String>, String)> {
        unseen(store).into_iter().map(|kept| (kept.session_id, kept.group, kept.name)).collect()
    }

    fn owned(session: &str, group: Option<&str>, name: &str) -> (String, Option<String>, String) {
        (session.to_string(), group.map(String::from), name.to_string())
    }

    #[test]
    fn a_kept_file_is_new_until_the_window_opens() {
        let root = store_with("unseen", &[(None, "a.png"), (Some("logos"), "l.svg")]);
        let store = root.join("store");
        note_kept(&store, "s1", None, "a.png").unwrap();
        note_kept(&store, "s2", Some("logos"), "l.svg").unwrap();
        assert_eq!(unseen_names(&store), [owned("s1", None, "a.png"), owned("s2", Some("logos"), "l.svg")]);
        mark_seen(&store, None).unwrap();
        assert!(unseen(&store).is_empty());
        assert_eq!(fs::read_to_string(store.join(KEPT)).unwrap(), "", "the notes seen are dropped");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn opening_the_window_keeps_a_note_written_after_it_and_skips_broken_lines() {
        let root = store_with("after", &[(None, "old.png"), (None, "new.png")]);
        let store = root.join("store");
        let later = Kept { session_id: "s1".into(), group: None, name: "new.png".into(), at: u64::MAX };
        fs::write(store.join(KEPT), format!("not json\n{}\n", serde_json::to_string(&later).unwrap())).unwrap();
        note_kept(&store, "s1", None, "old.png").unwrap();
        assert_eq!(unseen_names(&store), [owned("s1", None, "new.png"), owned("s1", None, "old.png")], "the broken line is left out");
        mark_seen(&store, None).unwrap();
        assert_eq!(unseen_names(&store), [owned("s1", None, "new.png")]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_kept_twice_is_new_once_and_a_file_gone_is_not_new() {
        let root = store_with("twice", &[(None, "a.png"), (None, "b.png"), (None, "c.png")]);
        let store = root.join("store");
        note_kept(&store, "s1", None, "a.png").unwrap();
        note_kept(&store, "s1", None, "b.png").unwrap();
        note_kept(&store, "s1", None, "c.png").unwrap();
        note_kept(&store, "s2", None, "a.png").unwrap();
        delete(&store, Kind::User, None, "b.png").unwrap();
        move_to(&store, Kind::User, None, "c.png", Some("logos")).unwrap();
        assert_eq!(unseen_names(&store), [owned("s2", None, "a.png")]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn seeing_the_files_of_a_session_leaves_those_of_another_new() {
        let root = store_with("seen-by-session", &[(None, "a.png"), (None, "b.png")]);
        let store = root.join("store");
        note_kept(&store, "s1", None, "a.png").unwrap();
        note_kept(&store, "s2", None, "b.png").unwrap();
        mark_seen(&store, Some("s1")).unwrap();
        assert_eq!(unseen_names(&store), [owned("s2", None, "b.png")]);
        mark_seen(&store, Some("s3")).unwrap();
        assert_eq!(unseen_names(&store), [owned("s2", None, "b.png")]);
        mark_seen(&store, None).unwrap();
        assert!(unseen(&store).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_artifacts_of_a_session_are_where_it_kept_them_else_where_it_works() {
        let data = scratch("session-place");
        let (shop, site) = (data.join("shop"), data.join("site"));
        let projects = serde_json::json!([{ "directory": &shop }, { "directory": &site }]);
        fs::write(data.join("projects.json"), projects.to_string()).unwrap();
        let place = |directory: &Path, closed| project_of_session(&data, "s1", directory, closed).unwrap();
        assert_eq!(place(&shop.join("src"), None), Some(shop.clone()));
        assert_eq!(place(&data.join("elsewhere"), None), None);
        let root = root_of_project(&data, Some(&site));
        fs::create_dir_all(root.join("user")).unwrap();
        fs::write(root.join("user").join("a.png"), b"a").unwrap();
        let origin = origins::Origin { session_id: "s1".into(), account: "louis".into(), kept_at: 1 };
        origins::note(&root, &root.join("user").join("a.png"), origin).unwrap();
        assert_eq!(place(&shop, None), Some(site), "it works in a project and kept its files in another");
        assert_eq!(place(&shop, Some("work")), Some(shop.clone()), "a closed group never sees them");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_project_without_artifacts_has_nothing_new_and_gets_no_folder() {
        let root = scratch("none");
        let store = root.join("store");
        assert!(unseen(&store).is_empty());
        mark_seen(&store, None).unwrap();
        assert!(!store.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
