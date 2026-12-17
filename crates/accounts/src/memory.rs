//! The folder that holds what sessions remember, `~/.kindric/memory`: rules, machine notes and
//! personal notes at the top, skills, then one zone per project. This module creates the folders
//! and measures what a session opens when it starts; it never rewrites a file that exists.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::Paths;
use crate::files::{create_private_dir, files_under, write_atomic};
use crate::generate::split_header;
use crate::paths::{MEMORY_ROOT_VARIABLE, expand_home};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

/// Default size above which the app warns about what sessions open at startup. A warning, not a
/// cap: nothing is cut or refused above it.
pub const WARNING_BYTES: u64 = 30 * 1024;

/// Largest warning accepted, in KB.
pub const MAX_WARNING_KB: u64 = 1024;

/// The size above which sessions are warned, from `memory-warning` (a number of KB on one line),
/// or `WARNING_BYTES` without the file. An unreadable or invalid file gives the default and a
/// warning naming it: a session never fails to start for this.
pub fn warning_bytes(paths: &Paths) -> (u64, Option<String>) {
    let file = paths.memory_warning_file();
    match fs::read_to_string(&file) {
        Ok(text) => match parse_warning_kb(&text) {
            Some(kb) => (kb * 1024, None),
            None => (
                WARNING_BYTES,
                Some(format!("{}: ignored, expected a number of KB from 1 to {MAX_WARNING_KB}", file.display())),
            ),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => (WARNING_BYTES, None),
        Err(error) => (WARNING_BYTES, Some(format!("{}: ignored: {error}", file.display()))),
    }
}

fn parse_warning_kb(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().filter(|kb| (1..=MAX_WARNING_KB).contains(kb))
}

/// Writes the warning, in KB, for the sessions started from now on.
pub fn set_warning_kb(paths: &Paths, kb: u64) -> io::Result<()> {
    if !(1..=MAX_WARNING_KB).contains(&kb) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the memory warning must be from 1 to {MAX_WARNING_KB} KB, not {kb}"),
        ));
    }
    create_private_dir(&paths.config_dir)?;
    write_atomic(&paths.memory_warning_file(), &format!("{kb}\n"))
}

const PROJECTS: &str = "projets";
const SKILLS_DIR: &str = "skills";
const SKILL_FILE: &str = "SKILL.md";
const TOP_LEVEL: [&str; 5] = ["global", "setup", "perso", SKILLS_DIR, PROJECTS];
const GLOBAL: &str = "global";
/// The rules of closed groups, when they keep their own: a copy of `global/` frozen at a date, so
/// that the user's rules can change without changing theirs.
pub const CLOSED_GLOBAL: &str = "global-ferme";
const OPENED_AT_STARTUP: [&str; 2] = [GLOBAL, "setup"];
const PROJECT_DIRS: [&str; 4] = ["status", "decisions", "lessons", "knowledge"];
const INSTRUCTIONS: &str = "claude.md";
const SKILLS: &str = "skills.md";
const INDEX: &str = "INDEX.md";
const PROJECT_FILES: [&str; 3] = [INSTRUCTIONS, SKILLS, INDEX];
const DIRECTORY_KEY: &str = "directory:";
/// The accounts a zone is reserved to, in its header: `accounts: pro, work`.
const ACCOUNTS_KEY: &str = "accounts:";
/// How the user works in a zone, in its header: `mode: apprendre`. Its sessions receive the
/// rules of `modes/apprendre.md`, and those of no other mode.
const MODE_KEY: &str = "mode:";
const MODES: &str = "modes";

/// What a session of a project opens when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupSize {
    pub bytes: u64,
    pub over_warning: bool,
}

/// A zone and the folder it declares that holds a session's directory.
#[derive(Debug, PartialEq, Eq)]
pub struct Zone {
    pub name: String,
    /// Where its `CLAUDE.md` and `AGENTS.md` go, whatever subfolder the session starts in.
    pub folder: PathBuf,
}

/// A zone whose folder holds a session's directory, and the accounts its header names.
#[derive(Debug, PartialEq, Eq)]
pub struct Holder {
    pub zone: String,
    pub folder: PathBuf,
    pub accounts: Vec<String>,
}

/// The zone of a session's directory, and the zones that could not be read on the way.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ZoneLookup {
    pub zone: Option<Zone>,
    pub warnings: Vec<String>,
    /// A zone deeper than the one found holds the directory, but is reserved to other accounts.
    pub reserved: bool,
}

/// Who a session runs as, for the zones reserved to some accounts.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    pub account: &'a str,
    /// A member of a closed group: it gets only the zones that name it.
    pub closed: bool,
}

impl Reader<'_> {
    /// A zone naming accounts is theirs alone; one naming none is for the accounts of no closed group.
    pub fn admits(&self, accounts: &[String]) -> bool {
        if accounts.is_empty() {
            !self.closed
        } else {
            accounts.iter().any(|account| account == self.account)
        }
    }
}

pub struct Memory {
    root: PathBuf,
}

impl Memory {
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    /// `~/.kindric/memory`, or the folder named by `KINDRIC_MEMORY_DIR`.
    pub fn default_root() -> io::Result<PathBuf> {
        Self::default_root_for(&Paths::from_env().map_err(io::Error::other)?)
    }

    /// The same, for the files of `paths`.
    pub fn default_root_for(paths: &Paths) -> io::Result<PathBuf> {
        match std::env::var_os(MEMORY_ROOT_VARIABLE).filter(|value| !value.is_empty()) {
            Some(root) => Ok(PathBuf::from(root)),
            None => root_for(paths),
        }
    }

    /// Whether the memory folder exists. Without it, sessions start as if this module did not exist.
    pub fn exists(&self) -> bool {
        self.root.is_dir()
    }

    /// Whether `project` has a zone. Nothing here creates one for a session: without a zone,
    /// a session starts as if this module did not exist.
    pub fn has_project(&self, project: &str) -> bool {
        self.zone(project).is_ok_and(|zone| zone.is_dir())
    }

    /// The zone whose folders hold `directory`, the deepest one when folders are nested; on a tie,
    /// the first zone by name. A zone gives its folders in the header of its `claude.md`:
    /// `directory: ~/Dev/api, ~/Dev/api-docs`. Paths are compared by component, like the tabs of
    /// the app. A zone whose header cannot be read is a warning, and the search goes on. Reserved
    /// zones count like the others: this is the zone of the folder, whoever opens it.
    pub fn zone_of(&self, directory: &Path, home: &Path) -> io::Result<ZoneLookup> {
        self.lookup(directory, home, |_| true)
    }

    /// Like `zone_of`, for a session of `reader`: a zone whose header names accounts
    /// (`accounts: pro`) is skipped for every other account, and a member of a closed group gets
    /// only a zone that names it.
    pub fn zone_for(&self, directory: &Path, home: &Path, reader: Reader) -> io::Result<ZoneLookup> {
        self.lookup(directory, home, |accounts| reader.admits(accounts))
    }

    fn lookup(&self, directory: &Path, home: &Path, admits: impl Fn(&[String]) -> bool) -> io::Result<ZoneLookup> {
        let mut lookup = ZoneLookup::default();
        let mut best: Option<(usize, Zone)> = None;
        let mut deepest_skipped = None;
        for zone in self.zone_names()? {
            let read = self.declared_folders(&zone, home).and_then(|folders| Ok((folders, self.declared_accounts(&zone)?)));
            let (folders, accounts) = match read {
                Ok(declared) => declared,
                Err(error) => {
                    lookup.warnings.push(format!("{PROJECTS}/{zone}/{INSTRUCTIONS}: {error}"));
                    continue;
                }
            };
            let admitted = admits(&accounts);
            for folder in folders {
                let depth = folder.components().count();
                if !directory.starts_with(&folder) {
                    continue;
                }
                if !admitted {
                    if !accounts.is_empty() {
                        deepest_skipped = deepest_skipped.max(Some(depth));
                    }
                } else if best.as_ref().is_none_or(|(deepest, _)| depth > *deepest) {
                    best = Some((depth, Zone { name: zone.clone(), folder }));
                }
            }
        }
        lookup.reserved = deepest_skipped > best.as_ref().map(|(depth, _)| *depth);
        lookup.zone = best.map(|(_, zone)| zone);
        Ok(lookup)
    }

    /// The zones for `reader` whose folders hold `directory`, the deepest first (on a tie, by name):
    /// the zone of the session, then those above it. A zone whose header cannot be read is a warning.
    pub fn zones_holding(&self, directory: &Path, home: &Path, reader: Reader) -> io::Result<(Vec<String>, Vec<String>)> {
        let (holders, warnings) = self.holders(directory, home)?;
        let zones = holders.into_iter().filter(|holder| reader.admits(&holder.accounts)).map(|holder| holder.zone).collect();
        Ok((zones, warnings))
    }

    /// Every zone whose folders hold `directory`, whoever reads it, the deepest first (on a tie, by
    /// name), with the folder that holds it and the accounts it names. A zone whose header cannot
    /// be read is a warning.
    pub fn holders(&self, directory: &Path, home: &Path) -> io::Result<(Vec<Holder>, Vec<String>)> {
        let mut holders: Vec<Holder> = Vec::new();
        let mut warnings = Vec::new();
        for zone in self.zone_names()? {
            let read = self.declared_folders(&zone, home).and_then(|folders| Ok((folders, self.declared_accounts(&zone)?)));
            let (folders, accounts) = match read {
                Ok(declared) => declared,
                Err(error) => {
                    warnings.push(format!("{PROJECTS}/{zone}/{INSTRUCTIONS}: {error}"));
                    continue;
                }
            };
            let deepest = folders.into_iter().filter(|folder| directory.starts_with(folder)).max_by_key(|folder| folder.components().count());
            if let Some(folder) = deepest {
                holders.push(Holder { zone, folder, accounts });
            }
        }
        holders.sort_by_key(|holder| std::cmp::Reverse(holder.folder.components().count()));
        Ok((holders, warnings))
    }

    /// The zones whose header names `account`. A zone whose header cannot be read names nobody.
    pub fn zones_for(&self, account: &str) -> io::Result<Vec<String>> {
        Ok(self
            .zone_names()?
            .into_iter()
            .filter(|zone| self.declared_accounts(zone).is_ok_and(|accounts| accounts.iter().any(|name| name == account)))
            .collect())
    }

    /// The folder holding the zones.
    pub fn projects_dir(&self) -> PathBuf {
        self.root.join(PROJECTS)
    }

    /// The folder of the rules for every project.
    pub fn global_dir(&self) -> PathBuf {
        self.root.join(GLOBAL)
    }

    /// The zones, in name order.
    pub(crate) fn zone_names(&self) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(self.root.join(PROJECTS)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_dir() && is_single_folder_name(&name) {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// The folders a zone declares in its header (`directory:`), `~` read against `home`: where
    /// its sessions work.
    pub fn folders_of(&self, zone: &str, home: &Path) -> io::Result<Vec<PathBuf>> {
        self.declared_folders(zone, home)
    }

    /// The `directory:` folders of a zone's header, `~` read against `home`. A folder that is not
    /// absolute is an error: it would depend on where the session starts.
    fn declared_folders(&self, zone: &str, home: &Path) -> io::Result<Vec<PathBuf>> {
        let source = self.instructions_source(zone)?.replace("\r\n", "\n");
        let (header, _) = split_header(&source)?;
        let mut folders = Vec::new();
        for text in header_values(header, DIRECTORY_KEY) {
            let folder = expand_home(text, home);
            if !folder.is_absolute() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("directory {text:?} must start with ~ or be absolute")));
            }
            folders.push(folder);
        }
        Ok(folders)
    }

    /// The `accounts:` of a zone's header: the accounts it is reserved to, none when it is not.
    pub(crate) fn declared_accounts(&self, zone: &str) -> io::Result<Vec<String>> {
        let source = self.instructions_source(zone)?.replace("\r\n", "\n");
        let (header, _) = split_header(&source)?;
        Ok(header_values(header, ACCOUNTS_KEY).map(String::from).collect())
    }

    /// The `mode:` of a zone's header, if it names one: the first value. A name that is not a
    /// single folder name is an error of kind `InvalidInput`, so that nothing is read out of
    /// `modes/`; a header that cannot be read is one of kind `InvalidData`.
    pub fn mode(&self, project: &str) -> io::Result<Option<String>> {
        let source = self.instructions_source(project)?.replace("\r\n", "\n");
        let (header, _) = split_header(&source)?;
        let Some(mode) = header_values(header, MODE_KEY).next() else {
            return Ok(None);
        };
        if !is_single_folder_name(mode) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("mode {mode:?} must be the name of a file of {MODES}/, without .md")));
        }
        Ok(Some(mode.to_string()))
    }

    /// `modes/<mode>.md` for the mode of `project`, whether it exists or not.
    pub fn mode_file(&self, project: &str) -> io::Result<Option<PathBuf>> {
        Ok(self.mode(project)?.map(|mode| self.root.join(MODES).join(format!("{mode}.md"))))
    }

    /// What a session of `project` receives at startup besides its `CLAUDE.md`: `global/`,
    /// `setup/`, the rules of its mode and the index of the zone. Never `perso/`, skills, the
    /// other modes or the zone's other folders. A mode that cannot be read is left out: the
    /// session is warned of it by `injection`.
    pub fn startup_text(&self, project: &str) -> io::Result<String> {
        let zone = self.zone(project)?;
        let mut files = self.opened_by_every_session()?;
        files.extend(self.mode_file(project).ok().flatten());
        files.push(zone.join(INDEX));
        joined_text(files)
    }

    /// The rules a closed group receives: the files of `global-ferme/` if it exists, else of `global/`.
    pub fn closed_global_text(&self) -> io::Result<String> {
        joined_text(files_under(&closed_global_dir(&self.root))?)
    }

    /// The `INDEX.md` of `project`: all a session of a closed group opens of its zone at startup.
    pub fn index_text(&self, project: &str) -> io::Result<String> {
        joined_text(vec![self.zone(project)?.join(INDEX)])
    }

    /// What a session outside every zone receives: `global/` and `setup/`.
    pub fn shared_startup_text(&self) -> io::Result<String> {
        joined_text(self.opened_by_every_session()?)
    }

    fn opened_by_every_session(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for name in OPENED_AT_STARTUP {
            files.extend(files_under(&self.root.join(name))?);
        }
        Ok(files)
    }

    /// The names listed in the `skills.md` of `project`: one per line, a leading `-` accepted,
    /// blank lines and `#` lines ignored.
    pub fn skill_names(&self, project: &str) -> io::Result<Vec<String>> {
        let text = read_text_if_present(&self.zone(project)?.join(SKILLS))?;
        Ok(text
            .lines()
            .map(|line| line.trim().trim_start_matches('-').trim())
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(String::from)
            .collect())
    }

    /// The folder of a skill, if the name stays one folder under `skills/` and holds a `SKILL.md`.
    pub fn skill_dir(&self, name: &str) -> Option<PathBuf> {
        if !is_single_folder_name(name) {
            return None;
        }
        let dir = self.root.join(SKILLS_DIR).join(name);
        dir.join(SKILL_FILE).is_file().then_some(dir)
    }

    pub fn ensure_tree(&self) -> io::Result<()> {
        for name in TOP_LEVEL {
            create_private_dir(&self.root.join(name))?;
        }
        Ok(())
    }

    /// Creates what is missing in the zone of `project`.
    pub fn ensure_project(&self, project: &str) -> io::Result<()> {
        let zone = self.zone(project)?;
        self.ensure_tree()?;
        for name in PROJECT_DIRS {
            create_private_dir(&zone.join(name))?;
        }
        for name in PROJECT_FILES {
            create_empty_if_missing(&zone.join(name))?;
        }
        Ok(())
    }

    /// The `claude.md` of `project`; a missing file is an empty one.
    pub fn instructions_source(&self, project: &str) -> io::Result<String> {
        match fs::read_to_string(self.zone(project)?.join(INSTRUCTIONS)) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(error),
        }
    }

    /// Counts `global/`, `setup/` and the files of the project's zone. What sessions open on
    /// demand is left out: `perso/`, `skills/` and the other folders of the zone.
    pub fn startup_size(&self, project: &str, warning_bytes: u64) -> io::Result<StartupSize> {
        let zone = self.zone(project)?;
        let mut bytes = 0;
        for name in OPENED_AT_STARTUP {
            bytes += dir_size(&self.root.join(name))?;
        }
        for name in PROJECT_FILES {
            bytes += file_size(&zone.join(name))?;
        }
        if let Some(mode) = self.mode_file(project).ok().flatten() {
            bytes += file_size(&mode)?;
        }
        Ok(StartupSize { bytes, over_warning: bytes > warning_bytes })
    }

    fn zone(&self, project: &str) -> io::Result<PathBuf> {
        if !is_single_folder_name(project) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid project name: {project:?}")));
        }
        Ok(self.root.join(PROJECTS).join(project))
    }
}

/// Where the rules of closed groups are in the memory at `root`: `global-ferme/` when it exists,
/// else `global/`, the rules of every session.
pub fn closed_global_dir(root: &Path) -> PathBuf {
    let frozen = root.join(CLOSED_GLOBAL);
    if frozen.is_dir() { frozen } else { root.join(GLOBAL) }
}

/// The comma-separated values of the header lines starting with `key`, trimmed, blanks left out.
fn header_values<'a>(header: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    header
        .lines()
        .filter_map(move |line| line.strip_prefix(key))
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// The non-blank files, trimmed, a blank line between them.
fn joined_text(files: Vec<PathBuf>) -> io::Result<String> {
    let mut parts = Vec::new();
    for file in files {
        let text = read_text_if_present(&file)?;
        if !text.trim().is_empty() {
            parts.push(text.trim().to_string());
        }
    }
    Ok(parts.join("\n\n"))
}

fn root_for(paths: &Paths) -> io::Result<PathBuf> {
    paths.default_memory_root().ok_or_else(|| io::Error::other("the shared configuration has no parent"))
}

/// A name must stay one folder under its parent, on every system.
pub fn is_single_folder_name(name: &str) -> bool {
    if name.contains(['/', '\\']) {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!((components.next(), components.next()), (Some(Component::Normal(_)), None))
}

fn create_empty_if_missing(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// A missing file reads as empty; bytes that are not text cannot stop a session from starting.
fn read_text_if_present(path: &Path) -> io::Result<String> {
    match fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

/// The files of `dir` and its subfolders in name order; none if it does not exist. Links are
/// not followed, like in `dir_size`.
/// A missing file weighs nothing.
fn file_size(path: &Path) -> io::Result<u64> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

/// Files of `dir` and its subfolders; none if it does not exist. Links are not followed, so a
/// link cannot make the walk loop.
fn dir_size(dir: &Path) -> io::Result<u64> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut bytes = 0;
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            bytes += dir_size(&entry.path())?;
        } else if kind.is_file() {
            bytes += entry.metadata()?.len();
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-memory-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn scratch_paths(label: &str) -> (PathBuf, Paths) {
        let root = scratch(label);
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        (root, paths)
    }

    #[test]
    fn the_warning_is_30_kb_without_the_file_and_what_it_says_with_it() {
        let (root, paths) = scratch_paths("warning-read");
        assert_eq!(warning_bytes(&paths), (WARNING_BYTES, None));
        fs::create_dir_all(&paths.config_dir).unwrap();
        fs::write(paths.memory_warning_file(), "40\n").unwrap();
        assert_eq!(warning_bytes(&paths), (40 * 1024, None));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_invalid_warning_file_gives_30_kb_and_a_warning_naming_it() {
        let (root, paths) = scratch_paths("warning-invalid");
        fs::create_dir_all(&paths.config_dir).unwrap();
        for text in ["abc", "0", "2000", ""] {
            fs::write(paths.memory_warning_file(), text).unwrap();
            let (bytes, warning) = warning_bytes(&paths);
            assert_eq!(bytes, WARNING_BYTES, "{text:?}");
            assert!(warning.expect("a warning").contains("memory-warning"), "{text:?}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_warning_written_is_read_back_and_one_out_of_range_is_refused() {
        let (root, paths) = scratch_paths("warning-write");
        set_warning_kb(&paths, 64).unwrap();
        assert_eq!(warning_bytes(&paths), (64 * 1024, None));
        for kb in [0, MAX_WARNING_KB + 1] {
            let error = set_warning_kb(&paths, kb).unwrap_err().to_string();
            assert!(error.contains("from 1 to 1024 KB"), "{error}");
        }
        assert_eq!(warning_bytes(&paths), (64 * 1024, None), "a refused value writes nothing");
        let _ = fs::remove_dir_all(&root);
    }

    /// Every path under `root`, relative and sorted.
    fn listing(root: &Path) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                found.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                if path.is_dir() {
                    walk(root, &path, found);
                }
            }
        }
        let mut found = Vec::new();
        walk(root, root, &mut found);
        found.sort();
        found
    }

    fn write(path: PathBuf, size: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; size]).unwrap();
    }

    #[test]
    fn the_default_root_is_in_the_home_folder() {
        let paths = Paths::from_roots("/h/.config".into(), "/h/.local/share".into(), "/h".into());
        assert_eq!(root_for(&paths).unwrap(), Path::new("/h").join(".kindric").join("memory"));
    }

    #[test]
    fn the_tree_holds_the_five_top_folders_and_nothing_else() {
        let root = scratch("tree");
        Memory::at(root.clone()).ensure_tree().unwrap();
        assert_eq!(listing(&root), ["global", "perso", "projets", "setup", "skills"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_project_zone_holds_exactly_what_is_planned_and_a_second_call_changes_nothing() {
        let root = scratch("zone");
        let memory = Memory::at(root.clone());
        memory.ensure_project("kindric").unwrap();
        let expected = [
            "global",
            "perso",
            "projets",
            "projets/kindric",
            "projets/kindric/INDEX.md",
            "projets/kindric/claude.md",
            "projets/kindric/decisions",
            "projets/kindric/knowledge",
            "projets/kindric/lessons",
            "projets/kindric/skills.md",
            "projets/kindric/status",
            "setup",
            "skills",
        ];
        assert_eq!(listing(&root), expected);
        memory.ensure_project("kindric").unwrap();
        assert_eq!(listing(&root), expected);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_that_exists_keeps_its_content() {
        let root = scratch("keep");
        let memory = Memory::at(root.clone());
        let file = root.join("projets/kindric/claude.md");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "my rules").unwrap();
        memory.ensure_project("kindric").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "my rules");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn folders_and_files_are_private() {
        use std::os::unix::fs::PermissionsExt;

        let root = scratch("private");
        Memory::at(root.clone()).ensure_project("kindric").unwrap();
        let mode = |relative: &str| fs::metadata(root.join(relative)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode("perso"), 0o700);
        assert_eq!(mode("projets/kindric/status"), 0o700);
        assert_eq!(mode("projets/kindric/claude.md"), 0o600);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_that_leaves_its_folder_is_refused_and_creates_nothing() {
        let root = scratch("names");
        let memory = Memory::at(root.clone());
        for name in ["", ".", "..", "a/b", "../x", "a\\b", "x/", "/x"] {
            let error = memory.ensure_project(name).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
            assert_eq!(memory.startup_size(name, WARNING_BYTES).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name:?}");
        }
        assert!(!root.exists());
    }

    #[test]
    fn ordinary_project_names_are_accepted() {
        for name in ["kindric", "Pro", "mon projet", "a.b-c_d", "..x"] {
            assert!(is_single_folder_name(name), "{name:?}");
        }
    }

    #[test]
    fn the_startup_size_counts_only_what_is_opened_at_startup() {
        let root = scratch("size");
        let memory = Memory::at(root.clone());
        memory.ensure_project("kindric").unwrap();
        write(root.join("global/rules.md"), 100);
        write(root.join("global/sub/more.md"), 20);
        write(root.join("setup/machine.md"), 3);
        write(root.join("projets/kindric/claude.md"), 4000);
        write(root.join("projets/kindric/skills.md"), 500);
        write(root.join("projets/kindric/INDEX.md"), 60);

        write(root.join("perso/life.md"), 1_000_000);
        write(root.join("skills/rust/SKILL.md"), 1_000_000);
        write(root.join("projets/kindric/decisions/a.md"), 1_000_000);
        write(root.join("projets/kindric/status/b.md"), 1_000_000);
        write(root.join("projets/kindric/my-note.md"), 1_000_000);
        write(root.join("projets/other/claude.md"), 1_000_000);

        assert_eq!(memory.startup_size("kindric", WARNING_BYTES).unwrap().bytes, 4683);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn closed_groups_keep_the_frozen_copy_of_global_once_it_exists() {
        let root = scratch("closed-global");
        let memory = Memory::at(root.clone());
        memory.ensure_project("app").unwrap();
        fs::write(root.join("global/rules.md"), "NEW").unwrap();
        assert_eq!(closed_global_dir(&root), root.join("global"), "no copy: global/, as before");
        assert_eq!(memory.closed_global_text().unwrap(), "NEW");
        fs::create_dir_all(root.join("global-ferme")).unwrap();
        fs::write(root.join("global-ferme/rules.md"), "FROZEN").unwrap();
        assert_eq!(closed_global_dir(&root), root.join("global-ferme"));
        assert_eq!(memory.closed_global_text().unwrap(), "FROZEN");
        assert_eq!(memory.startup_text("app").unwrap(), "NEW", "every other session keeps global/");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_receives_the_rules_of_its_mode_alone() {
        let root = scratch("mode");
        let memory = Memory::at(root.clone());
        memory.ensure_project("app").unwrap();
        fs::write(root.join("global/rules.md"), "GLOBAL").unwrap();
        fs::write(root.join("projets/app/INDEX.md"), "INDEX").unwrap();
        fs::create_dir_all(root.join("modes")).unwrap();
        fs::write(root.join("modes/apprendre.md"), "LEARN").unwrap();
        fs::write(root.join("modes/deleguer.md"), "DELEGATE").unwrap();
        assert_eq!(memory.startup_text("app").unwrap(), "GLOBAL\n\nINDEX", "no mode, no block");
        assert_eq!(memory.mode("app").unwrap(), None);

        zone_with(&root, "app", "---\ndirectory: ~/app\nmode: apprendre\n---\nrules\n");
        assert_eq!(memory.mode("app").unwrap().as_deref(), Some("apprendre"));
        assert_eq!(memory.startup_text("app").unwrap(), "GLOBAL\n\nLEARN\n\nINDEX", "between global/ and the index");
        assert_eq!(memory.startup_size("app", WARNING_BYTES).unwrap().bytes, 6 + 47 + 5 + 5, "global, claude.md, the index and the block");

        zone_with(&root, "app", "---\nmode: deleguer\n---\n");
        assert_eq!(memory.startup_text("app").unwrap(), "GLOBAL\n\nDELEGATE\n\nINDEX");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_mode_never_reads_out_of_its_folder_and_a_missing_one_gives_nothing() {
        let root = scratch("mode-bad");
        let memory = Memory::at(root.clone());
        memory.ensure_project("app").unwrap();
        fs::write(root.join("global/rules.md"), "GLOBAL").unwrap();
        fs::write(root.join("perso/life.md"), "PRIVATE").unwrap();
        for bad in ["../perso/life", "../global/rules", "a/b"] {
            zone_with(&root, "app", &format!("---\nmode: {bad}\n---\n"));
            assert_eq!(memory.mode("app").unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad}");
            assert_eq!(memory.startup_text("app").unwrap(), "GLOBAL", "{bad}: left out, the session still starts");
        }
        zone_with(&root, "app", "---\nmode: missing\n---\n");
        assert_eq!(memory.mode_file("app").unwrap(), Some(root.join("modes").join("missing.md")));
        assert_eq!(memory.startup_text("app").unwrap(), "GLOBAL");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_warning_starts_one_byte_above_the_threshold() {
        let root = scratch("threshold");
        let memory = Memory::at(root.clone());
        let limit = usize::try_from(WARNING_BYTES).unwrap();
        write(root.join("global/rules.md"), limit);
        let at_limit = memory.startup_size("kindric", WARNING_BYTES).unwrap();
        assert_eq!(at_limit, StartupSize { bytes: WARNING_BYTES, over_warning: false });

        write(root.join("setup/machine.md"), 1);
        let above = memory.startup_size("kindric", WARNING_BYTES).unwrap();
        assert_eq!(above, StartupSize { bytes: WARNING_BYTES + 1, over_warning: true });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_threshold_comes_from_the_caller() {
        let root = scratch("setting");
        let memory = Memory::at(root.clone());
        write(root.join("global/rules.md"), 11);
        assert!(memory.startup_size("kindric", 10).unwrap().over_warning);
        assert!(!memory.startup_size("kindric", 11).unwrap().over_warning);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_project_has_a_zone_only_once_its_folder_exists() {
        let root = scratch("has");
        let memory = Memory::at(root.clone());
        assert!(!memory.has_project("kindric"));
        assert!(!memory.has_project("../kindric"));
        memory.ensure_project("kindric").unwrap();
        assert!(memory.has_project("kindric"));
        assert!(!memory.has_project("other"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_startup_text_holds_what_is_opened_and_nothing_else() {
        let root = scratch("text");
        let memory = Memory::at(root.clone());
        memory.ensure_project("kindric").unwrap();
        fs::write(root.join("global/b.md"), "RULE-B\n").unwrap();
        fs::create_dir_all(root.join("global/a")).unwrap();
        fs::write(root.join("global/a/a.md"), "RULE-A\n").unwrap();
        fs::write(root.join("setup/machine.md"), "MACHINE\n").unwrap();
        fs::write(root.join("projets/kindric/INDEX.md"), "NOTE-LIST\n").unwrap();
        fs::write(root.join("projets/kindric/claude.md"), "IN-CLAUDE-MD\n").unwrap();
        fs::write(root.join("projets/kindric/skills.md"), "IN-SKILLS-MD\n").unwrap();
        fs::write(root.join("projets/kindric/decisions/d.md"), "IN-DECISIONS\n").unwrap();
        fs::write(root.join("perso/life.md"), "IN-PERSO\n").unwrap();
        fs::create_dir_all(root.join("skills/rust")).unwrap();
        fs::write(root.join("skills/rust/SKILL.md"), "IN-SKILL\n").unwrap();
        fs::create_dir_all(root.join("projets/other")).unwrap();
        fs::write(root.join("projets/other/INDEX.md"), "OTHER-PROJECT\n").unwrap();

        assert_eq!(memory.startup_text("kindric").unwrap(), "RULE-A\n\nRULE-B\n\nMACHINE\n\nNOTE-LIST");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bytes_that_are_not_text_do_not_stop_the_startup_text() {
        let root = scratch("bytes");
        let memory = Memory::at(root.clone());
        write(root.join("global/rules.md"), 0);
        fs::write(root.join("global/rules.md"), [b'o', b'k', 0xff]).unwrap();
        assert!(memory.startup_text("kindric").unwrap().starts_with("ok"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn skill_names_are_read_one_per_line() {
        let root = scratch("names-list");
        let memory = Memory::at(root.clone());
        assert!(memory.skill_names("kindric").unwrap().is_empty());
        memory.ensure_project("kindric").unwrap();
        fs::write(root.join("projets/kindric/skills.md"), "# Skills\n\n- rust\ndev\n  - front  \r\n").unwrap();
        assert_eq!(memory.skill_names("kindric").unwrap(), ["rust", "dev", "front"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_skill_needs_its_file_and_a_name_that_stays_in_place() {
        let root = scratch("skill-dir");
        let memory = Memory::at(root.clone());
        write(root.join("skills/rust/SKILL.md"), 1);
        fs::create_dir_all(root.join("skills/empty")).unwrap();
        write(root.join("perso/SKILL.md"), 1);
        assert_eq!(memory.skill_dir("rust"), Some(root.join("skills/rust")));
        assert_eq!(memory.skill_dir("empty"), None);
        assert_eq!(memory.skill_dir("missing"), None);
        assert_eq!(memory.skill_dir("../perso"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_memory_that_does_not_exist_yet_weighs_nothing() {
        let root = scratch("empty");
        let size = Memory::at(root).startup_size("kindric", WARNING_BYTES).unwrap();
        assert_eq!(size, StartupSize { bytes: 0, over_warning: false });
    }

    fn zone_with(root: &Path, zone: &str, instructions: &str) {
        let path = root.join("projets").join(zone).join("claude.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, instructions).unwrap();
    }

    /// The zone of `~/<relative>`, with `home` standing for `~`; no warning expected.
    fn zone_of(memory: &Memory, home: &Path, relative: &str) -> Option<String> {
        let lookup = memory.zone_of(&home.join(relative), home).unwrap();
        assert!(lookup.warnings.is_empty(), "{:?}", lookup.warnings);
        lookup.zone.map(|zone| zone.name)
    }

    #[test]
    fn a_directory_belongs_to_the_zone_declaring_the_deepest_folder_holding_it() {
        let root = scratch("zone-of");
        let home = root.join("h");
        zone_with(&root, "dev", "---\ndirectory: ~/Dev\n---\n");
        zone_with(&root, "api", "---\naccess: skills/rust\ndirectory: ~/Dev/api, ~/Srv/api\n---\nrules\n");
        zone_with(&root, "no-header", "directory: ~/Dev/api/src\n");
        let memory = Memory::at(root.clone());
        assert_eq!(zone_of(&memory, &home, "Dev/api/src").as_deref(), Some("api"));
        assert_eq!(zone_of(&memory, &home, "Srv/api").as_deref(), Some("api"));
        let found = memory.zone_of(&home.join("Dev/api/src"), &home).unwrap().zone.unwrap();
        assert_eq!(found.folder, home.join("Dev/api"), "the folder declared, not the session's");
        assert_eq!(zone_of(&memory, &home, "Dev/api2").as_deref(), Some("dev"), "compared by component");
        assert_eq!(zone_of(&memory, &home, "Dev").as_deref(), Some("dev"));
        assert_eq!(zone_of(&memory, &home, ""), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_folders_of_a_zone_are_those_its_header_declares() {
        let root = scratch("folders-of");
        let home = root.join("h");
        zone_with(&root, "api", "---\ndirectory: ~/Dev/api, ~/Srv/api\n---\nrules\n");
        zone_with(&root, "bare", "---\naccess: skills/rust\n---\n");
        let memory = Memory::at(root.clone());
        assert_eq!(memory.folders_of("api", &home).unwrap(), vec![home.join("Dev").join("api"), home.join("Srv").join("api")]);
        assert!(memory.folders_of("bare", &home).unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_can_be_given_as_an_absolute_path() {
        let root = scratch("zone-absolute");
        zone_with(&root, "api", "---\ndirectory: /srv/api\n---\n");
        let lookup = Memory::at(root.clone()).zone_of(Path::new("/srv/api/src"), Path::new("/h")).unwrap();
        let zone = Zone { name: "api".into(), folder: PathBuf::from("/srv/api") };
        assert_eq!(lookup, ZoneLookup { zone: Some(zone), warnings: Vec::new(), reserved: false });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn two_zones_on_the_same_folder_give_the_first_by_name() {
        let root = scratch("zone-tie");
        let home = root.join("h");
        zone_with(&root, "b", "---\ndirectory: ~/x\n---\n");
        zone_with(&root, "a", "---\ndirectory: ~/x\n---\n");
        assert_eq!(zone_of(&Memory::at(root.clone()), &home, "x/y").as_deref(), Some("a"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_header_with_windows_line_endings_is_read() {
        let root = scratch("zone-crlf");
        let home = root.join("h");
        zone_with(&root, "api", "---\r\ndirectory: ~/x\r\n---\r\n");
        assert_eq!(zone_of(&Memory::at(root.clone()), &home, "x").as_deref(), Some("api"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_that_cannot_be_read_is_a_warning_and_the_others_still_count() {
        let root = scratch("zone-broken");
        let home = root.join("h");
        zone_with(&root, "open", "---\ndirectory: ~/x/y\n");
        zone_with(&root, "relative", "---\ndirectory: Dev/x\n---\n");
        zone_with(&root, "x", "---\ndirectory: ~/x\n---\n");
        let lookup = Memory::at(root.clone()).zone_of(&home.join("x/y"), &home).unwrap();
        assert_eq!(lookup.zone.map(|zone| zone.name).as_deref(), Some("x"));
        assert_eq!(lookup.warnings.len(), 2);
        assert!(lookup.warnings[0].starts_with("projets/open/claude.md: "));
        assert!(lookup.warnings[1].contains("\"Dev/x\" must start with ~ or be absolute"));
        fs::remove_dir_all(root).unwrap();
    }

    fn zone_for(memory: &Memory, home: &Path, relative: &str, account: &str, closed: bool) -> (Option<String>, bool) {
        let lookup = memory.zone_for(&home.join(relative), home, Reader { account, closed }).unwrap();
        assert!(lookup.warnings.is_empty(), "{:?}", lookup.warnings);
        (lookup.zone.map(|zone| zone.name), lookup.reserved)
    }

    #[test]
    fn a_reserved_zone_goes_to_the_accounts_it_names_alone() {
        let root = scratch("zone-reserved");
        let home = root.join("h");
        zone_with(&root, "home", "---\ndirectory: ~\n---\n");
        zone_with(&root, "work", "---\ndirectory: ~/Pro\naccounts: pro, louis\n---\n");
        let memory = Memory::at(root.clone());
        assert_eq!(zone_for(&memory, &home, "Pro/x", "pro", true), (Some("work".into()), false));
        assert_eq!(zone_for(&memory, &home, "Pro/x", "louis", false), (Some("work".into()), false), "an exception");
        assert_eq!(zone_for(&memory, &home, "Pro/x", "lystriq", false), (Some("home".into()), true), "the parent, and the zone skipped is said");
        assert_eq!(zone_for(&memory, &home, "Dev", "pro", true), (None, false), "a zone naming nobody is not for a closed group");
        assert_eq!(zone_for(&memory, &home, "Dev", "lystriq", false), (Some("home".into()), false));
        assert_eq!(zone_of(&memory, &home, "Pro/x").as_deref(), Some("work"), "the zone of the folder, whoever opens it");
        assert_eq!(memory.zones_for("pro").unwrap(), vec!["work".to_string()]);
        assert!(memory.zones_for("lystriq").unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_zones_holding_a_directory_come_deepest_first_and_only_those_for_the_reader() {
        let root = scratch("zones-holding");
        let home = root.join("h");
        zone_with(&root, "roblox", "---\ndirectory: ~/Roblox\n---\n");
        zone_with(&root, "game", "---\ndirectory: ~/Roblox/games/game\n---\n");
        zone_with(&root, "work", "---\ndirectory: ~/Roblox/games\naccounts: pro\n---\n");
        zone_with(&root, "other", "---\ndirectory: ~/Other\n---\n");
        let memory = Memory::at(root.clone());
        let me = Reader { account: "me", closed: false };
        let (zones, warnings) = memory.zones_holding(&home.join("Roblox/games/game/src"), &home, me).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(zones, vec!["game".to_string(), "roblox".to_string()]);
        let pro = Reader { account: "pro", closed: true };
        assert_eq!(memory.zones_holding(&home.join("Roblox/games/game"), &home, pro).unwrap().0, vec!["work".to_string()]);
        assert!(memory.zones_holding(&home.join("Elsewhere"), &home, me).unwrap().0.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_skipped_above_the_one_found_is_not_reserved() {
        let root = scratch("zone-reserved-above");
        let home = root.join("h");
        zone_with(&root, "work", "---\ndirectory: ~/Pro\naccounts: pro\n---\n");
        zone_with(&root, "tool", "---\ndirectory: ~/Pro/tool\n---\n");
        assert_eq!(zone_for(&Memory::at(root.clone()), &home, "Pro/tool", "louis", false), (Some("tool".into()), false));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_zones_no_directory_has_one() {
        let root = scratch("zone-none");
        let home = root.join("h");
        assert_eq!(zone_of(&Memory::at(root.clone()), &home, "x"), None);
        fs::create_dir_all(root.join("projets")).unwrap();
        fs::write(root.join("projets/stray.md"), "---\ndirectory: ~/x\n---\n").unwrap();
        assert_eq!(zone_of(&Memory::at(root.clone()), &home, "x"), None, "a file is not a zone");
        fs::remove_dir_all(root).unwrap();
    }
}
