//! What a new session of a project receives from the memory: its `CLAUDE.md` and `AGENTS.md`
//! written, its startup text and its skills passed as options. Nothing here stops a session
//! from starting: what goes wrong comes back as a warning.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Paths;
use crate::agent::{self, Agent, AgentSet};
use crate::files::{create_private_dir, write_atomic};
use crate::generate::{self, Outcome};
use crate::memory::{self, Memory, Reader};
use crate::registry;

/// Skills appear in the session as `memory:<name>`.
const PLUGIN_NAME: &str = "memory";
const STARTUP_DIR: &str = "startup";
/// In `startup/`: the files of the sessions of a closed group, without `global/` and `setup/`.
/// A zone named `closed` has its file beside it, as `closed.md`.
const CLOSED_DIR: &str = "closed";
/// Out of `startup/`, whose files are named after zones: no zone can take this name.
const OUTSIDE_FILE: &str = "startup-outside.md";
/// For a folder whose zone is reserved to other accounts: no zone to offer.
const RESERVED_FILE: &str = "startup-reserved.md";
/// What a session outside every zone is told, after `global/` and `setup/`.
pub const OUTSIDE_LINE: &str = "Ce dossier n'appartient à aucune zone de la mémoire kindric. Si la session travaille sur un projet, propose à l'utilisateur de lui créer une zone.";
/// Ends every startup file. It leans on the tools being there: an isolated account has none,
/// and its sessions read the same file as the others of the zone.
pub const ARTIFACTS_LINE: &str = "Fichiers à garder : un fichier que l'utilisateur a demandé (image, rendu, rapport, export) → outil `keep_artifact` du serveur kindric avec `for=user`, dès qu'il est prêt. Un fichier dont tu auras besoin plus tard dans ce projet (script qui refait un résultat, spec, données) → `for=claude`. Ce qui a été gardé pour toi : `list_artifacts`. Sans ces outils (compte isolé), rien à faire.";
const PLUGINS_DIR: &str = "plugins";

/// The parts of a startup file that are not empty, one paragraph each.
fn paragraphs(parts: &[&str]) -> String {
    parts.iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join("\n\n")
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Injection {
    pub args: Vec<OsString>,
    pub warnings: Vec<String>,
}

/// Claude Code's subcommands, aliases included, as `claude --help` lists them in 2.1.318. They
/// open no conversation, so they never receive the memory.
pub const SUBCOMMANDS: [&str; 21] = [
    "agents", "attach", "auth", "auto-mode", "doctor", "gateway", "import", "install", "logs", "mcp", "plugin",
    "plugins", "purge", "respawn", "rm", "setup-token", "stop", "kill", "ultrareview", "update", "upgrade",
];

/// Whether `claude <args>` opens a conversation: its first argument that is not an option is not
/// a subcommand, as Claude Code itself reads it. An option followed by its value, as in
/// `--model x mcp`, is read wrong: `x` counts as the first argument.
pub fn opens_conversation(claude_args: &[OsString]) -> bool {
    claude_args
        .iter()
        .map(|arg| arg.to_string_lossy())
        .find(|arg| !arg.starts_with('-'))
        .is_none_or(|first| !SUBCOMMANDS.contains(&first.as_ref()))
}

fn not_loaded(error: impl std::fmt::Display) -> Injection {
    Injection { args: Vec::new(), warnings: vec![format!("memory not loaded: {error}")] }
}

/// The size above which a session is warned about the memory it opens at startup, and the file
/// that sets it.
pub struct Threshold {
    pub bytes: u64,
    pub file: PathBuf,
}

/// What the memory adds to a conversation of `account` started in `directory`: the zone whose
/// folders hold it and that is for this account. When it cannot be told whether the account is
/// isolated, the account counts as isolated.
pub fn for_session(paths: &Paths, account: &str, directory: &Path) -> Injection {
    let isolated = registry::is_isolated(paths, account).unwrap_or(true);
    let (Some(home), Some(data_dir)) = (paths.home(), paths.kindric_data_dir()) else {
        return not_loaded("the shared configuration has no parent");
    };
    let (bytes, unreadable) = memory::warning_bytes(paths);
    let threshold = Threshold { bytes, file: paths.memory_warning_file() };
    let (agents, agents_warning) = agents_for(paths, Agent::ClaudeCode);
    let mut injection = match Memory::default_root_for(paths) {
        Ok(root) => injection_for(&Memory::at(root), &data_dir, home, directory, Reader { account, closed: isolated }, &threshold, agents),
        Err(error) => not_loaded(error),
    };
    injection.warnings.extend(unreadable);
    injection.warnings.extend(agents_warning);
    injection
}

/// The agents that have an account, `launching` always among them. When the accounts cannot be
/// read, `launching` alone, with a warning.
fn agents_for(paths: &Paths, launching: Agent) -> (AgentSet, Option<String>) {
    match agent::with_accounts(paths) {
        Ok(agents) => (agents.with(launching), None),
        Err(error) => (AgentSet::default().with(launching), Some(format!("instructions written for {} only: {error}", launching.name()))),
    }
}

/// What a session of Codex or OpenCode (`launching`) receives from the memory: the instructions of
/// its zone, written in the folder of the zone, as for Claude Code and with the same rule for a
/// closed group. Nothing else: no startup file, no skills. Returns the warnings.
pub fn write_for_agent(paths: &Paths, account: &str, launching: Agent, directory: &Path) -> Vec<String> {
    let isolated = registry::is_isolated(paths, account).unwrap_or(true);
    let Some(home) = paths.home() else {
        return not_loaded("the shared configuration has no parent").warnings;
    };
    let (agents, agents_warning) = agents_for(paths, launching);
    let mut warnings = match Memory::default_root_for(paths) {
        Ok(root) => instructions_for(&Memory::at(root), home, directory, Reader { account, closed: isolated }, agents),
        Err(error) => not_loaded(error).warnings,
    };
    warnings.extend(agents_warning);
    warnings
}

/// The instructions of the zone of `directory` for `reader`, written for `agents`; the warnings.
/// A closed group hears nothing of the zones it cannot read.
fn instructions_for(memory: &Memory, home: &Path, directory: &Path, reader: Reader, agents: AgentSet) -> Vec<String> {
    if !memory.exists() {
        return Vec::new();
    }
    let lookup = match memory.zone_for(directory, home, reader) {
        Ok(lookup) => lookup,
        Err(error) => return not_loaded(error).warnings,
    };
    let Some(zone) = &lookup.zone else {
        return if reader.closed { Vec::new() } else { lookup.warnings };
    };
    let written = write_instructions(memory, &zone.name, &zone.folder, agents);
    if reader.closed { written } else { lookup.warnings.into_iter().chain(written).collect() }
}

/// An isolated account receives only a zone that names it (`accounts:`), with `global/` but
/// without `setup/`; its rules against reading the rest come from `isolation`. In no
/// such zone, it receives nothing and nothing is written. Without a memory folder, nothing either.
/// A directory outside every zone receives `global/`, `setup/` and `OUTSIDE_LINE`; one whose zone is
/// reserved to other accounts, the same without the line. Nothing here can stop the session from
/// starting.
fn injection_for(
    memory: &Memory,
    data_dir: &Path,
    home: &Path,
    directory: &Path,
    reader: Reader,
    threshold: &Threshold,
    agents: AgentSet,
) -> Injection {
    if !memory.exists() {
        return Injection::default();
    }
    let lookup = match memory.zone_for(directory, home, reader) {
        Ok(lookup) => lookup,
        Err(error) if reader.closed => return Injection::default().with_warning(format!("memory not loaded: {error}")),
        Err(error) => return not_loaded(error),
    };
    if reader.closed {
        // The other zones are not its business, those that cannot be read neither.
        return match &lookup.zone {
            Some(zone) => prepare_closed(memory, data_dir, &zone.name, &zone.folder, threshold, agents).unwrap_or_else(not_loaded),
            None => Injection::default(),
        };
    }
    let prepared = match &lookup.zone {
        Some(zone) => prepare(memory, data_dir, &zone.name, &zone.folder, threshold, agents),
        None => prepare_outside(memory, data_dir, threshold, !lookup.reserved),
    };
    let mut injection = prepared.unwrap_or_else(not_loaded);
    injection.warnings.splice(0..0, lookup.warnings);
    injection
}

/// Whether `injection` passes a startup file: Claude Code reads only the last one it is given.
pub fn gives_startup_file(injection: &Injection) -> bool {
    injection.args.iter().any(|arg| arg == "--append-system-prompt-file")
}

impl Injection {
    fn with_warning(mut self, warning: String) -> Self {
        self.warnings.push(warning);
        self
    }
}

/// Prepares a session of `project`, which must have a zone, with its instructions for `agents` in
/// `directory`.
pub fn prepare(
    memory: &Memory,
    data_dir: &Path,
    project: &str,
    directory: &Path,
    threshold: &Threshold,
    agents: AgentSet,
) -> io::Result<Injection> {
    let startup = write_startup_file(memory, data_dir, project)?;
    let mut injection = prepare_with(memory, data_dir, project, directory, startup, agents)?;
    injection.warnings.extend(mode_warning(memory, project));
    let size = memory.startup_size(project, threshold.bytes)?;
    if size.over_warning {
        injection.warnings.push(size_warning(size.bytes, threshold));
    }
    Ok(injection)
}

/// Why the rules of the mode `project` names did not reach its session, if they did not. A header
/// that cannot be read is already a warning of the instructions.
fn mode_warning(memory: &Memory, project: &str) -> Option<String> {
    match memory.mode_file(project) {
        Ok(Some(file)) if !file.is_file() => Some(format!("mode of {project} not loaded: {} is missing", file.display())),
        Ok(_) => None,
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Some(format!("mode of {project} not loaded: {error}")),
        Err(_) => None,
    }
}

/// A session of a closed group in a zone that names it: like `prepare`, with a startup file of
/// its own holding `global/` and the index of the zone, nothing of `setup/`. Its `global/` is
/// here and not from `isolation`: Claude Code reads only the last startup file it is given.
fn prepare_closed(
    memory: &Memory,
    data_dir: &Path,
    project: &str,
    directory: &Path,
    threshold: &Threshold,
    agents: AgentSet,
) -> io::Result<Injection> {
    let text = paragraphs(&[&memory.closed_global_text()?, &memory.index_text(project)?, ARTIFACTS_LINE]);
    let dir = data_dir.join(STARTUP_DIR).join(CLOSED_DIR);
    create_private_dir(&dir)?;
    let file = dir.join(format!("{project}.md"));
    write_atomic(&file, &text)?;
    let mut injection = prepare_with(memory, data_dir, project, directory, Some(file), agents)?;
    let bytes = u64::try_from(text.len()).unwrap_or(u64::MAX);
    if bytes > threshold.bytes {
        injection.warnings.push(size_warning(bytes, threshold));
    }
    Ok(injection)
}

/// The instructions written in `directory` for `agents`, the startup file and the skills of `project`.
fn prepare_with(
    memory: &Memory,
    data_dir: &Path,
    project: &str,
    directory: &Path,
    startup: Option<PathBuf>,
    agents: AgentSet,
) -> io::Result<Injection> {
    let mut injection = Injection::default();
    injection.warnings.extend(write_instructions(memory, project, directory, agents));
    if let Some(file) = startup {
        injection.args.push("--append-system-prompt-file".into());
        injection.args.push(file.into_os_string());
    }
    let (plugin, skill_warnings) = build_plugin(memory, data_dir, project)?;
    injection.warnings.extend(skill_warnings);
    if let Some(dir) = plugin {
        injection.args.push("--plugin-dir".into());
        injection.args.push(dir.into_os_string());
    }
    Ok(injection)
}

/// A session outside every zone, or in a zone reserved to other accounts: no instructions
/// written, no skills. Like a zone's, the file is never removed, for a session that resumes.
fn prepare_outside(memory: &Memory, data_dir: &Path, threshold: &Threshold, offer_a_zone: bool) -> io::Result<Injection> {
    let shared = memory.shared_startup_text()?;
    let line = if offer_a_zone { OUTSIDE_LINE } else { "" };
    let text = paragraphs(&[&shared, line, ARTIFACTS_LINE]);
    create_private_dir(data_dir)?;
    let file = data_dir.join(if offer_a_zone { OUTSIDE_FILE } else { RESERVED_FILE });
    write_atomic(&file, &text)?;
    let mut injection = Injection { args: vec!["--append-system-prompt-file".into(), file.into_os_string()], warnings: Vec::new() };
    let bytes = u64::try_from(text.len()).unwrap_or(u64::MAX);
    if bytes > threshold.bytes {
        injection.warnings.push(size_warning(bytes, threshold));
    }
    Ok(injection)
}

fn size_warning(bytes: u64, threshold: &Threshold) -> String {
    format!(
        "memory opened at startup: {} KB, above the {} KB warning: raise it in kindric's settings or in {}",
        bytes / 1024,
        threshold.bytes / 1024,
        threshold.file.display()
    )
}

fn write_instructions(memory: &Memory, project: &str, directory: &Path, agents: AgentSet) -> Vec<String> {
    match generate::write_instructions(memory, project, directory, agents) {
        Ok(outcomes) => outcomes.into_iter().filter_map(|(file, outcome)| outcome_warning(file, outcome)).collect(),
        Err(error) => vec![format!("CLAUDE.md and AGENTS.md not generated: {error}")],
    }
}

fn outcome_warning(file: &str, outcome: Outcome) -> Option<String> {
    match outcome {
        Outcome::Written | Outcome::Unchanged | Outcome::EmptySource => None,
        Outcome::EditedByHand => Some(format!("{file}: edited by hand, not regenerated")),
        Outcome::NotOurs => Some(format!("{file}: not written by kindric, left as it is")),
    }
}

/// The file is written even when empty, and never removed: a session started earlier with this
/// path reads it again when it resumes.
fn write_startup_file(memory: &Memory, data_dir: &Path, project: &str) -> io::Result<Option<PathBuf>> {
    let text = paragraphs(&[&memory.startup_text(project)?, ARTIFACTS_LINE]);
    let dir = data_dir.join(STARTUP_DIR);
    create_private_dir(&dir)?;
    let file = dir.join(format!("{project}.md"));
    write_atomic(&file, &text)?;
    Ok((!text.is_empty()).then_some(file))
}

/// Rebuilds the plugin of `project` from its `skills.md`: a skill taken off the list goes away.
/// The folder stays even without skills, for the same reason as the startup file.
fn build_plugin(memory: &Memory, data_dir: &Path, project: &str) -> io::Result<(Option<PathBuf>, Vec<String>)> {
    let plugins = data_dir.join(PLUGINS_DIR);
    let building = plugins.join(format!(".{project}.{}.tmp", std::process::id()));
    remove_if_present(&building)?;
    let manifest = building.join(".claude-plugin");
    create_private_dir(&manifest)?;
    write_atomic(&manifest.join("plugin.json"), &format!("{{\"name\":\"{PLUGIN_NAME}\",\"version\":\"0.0.0\"}}\n"))?;

    let mut warnings = Vec::new();
    let mut copied = 0;
    for name in memory.skill_names(project)? {
        match memory.skill_dir(&name) {
            Some(skill) => {
                copy_dir(&skill, &building.join("skills").join(&name))?;
                copied += 1;
            }
            None => warnings.push(format!("skills.md: no skill named {name}")),
        }
    }

    let finished = plugins.join(project);
    remove_if_present(&finished)?;
    fs::rename(&building, &finished)?;
    Ok(((copied > 0).then_some(finished), warnings))
}

fn remove_if_present(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Copies files and folders; links are left out, so a skill cannot pull in a file from elsewhere.
fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    create_private_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A memory with a zone for `p` holding a rule and instructions, and an empty project folder.
    fn session_setup(label: &str) -> (PathBuf, Memory, PathBuf) {
        let root = std::env::temp_dir().join(format!("kindric-session-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let memory = Memory::at(root.join("memory"));
        memory.ensure_project("p").unwrap();
        fs::write(root.join("memory/global/rules.md"), "RULE").unwrap();
        let directory = root.join("project");
        let instructions = format!("---\ndirectory: {}\n---\nPROJECT RULES", directory.display());
        fs::write(root.join("memory/projets/p/claude.md"), instructions).unwrap();
        fs::create_dir_all(&directory).unwrap();
        (root, memory, directory)
    }

    fn threshold(bytes: u64) -> Threshold {
        Threshold { bytes, file: PathBuf::from("/c/memory-warning") }
    }

    fn for_directory(root: &Path, memory: &Memory, data_dir: &Path, directory: &Path, isolated: bool) -> Injection {
        let reader = Reader { account: if isolated { "work" } else { "me" }, closed: isolated };
        injection_for(memory, data_dir, &root.join("home"), directory, reader, &threshold(memory::WARNING_BYTES), AgentSet::ALL)
    }

    #[test]
    fn only_launches_that_open_a_conversation_receive_the_memory() {
        let opens = |args: &[&str]| opens_conversation(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert!(opens(&[]));
        assert!(opens(&["fix the readme"]));
        assert!(opens(&["-p", "fix the readme"]));
        assert!(opens(&["--resume"]));
        assert!(opens(&["-c"]));
        assert!(opens(&["--bg", "-n", "api"]));
        assert!(opens(&["update the readme"]), "a prompt is one argument");
        assert!(!opens(&["attach", "378ce649"]));
        assert!(!opens(&["stop", "378ce649"]));
        assert!(!opens(&["kill", "378ce649"]));
        assert!(!opens(&["mcp", "add", "-s", "user", "x"]));
        assert!(!opens(&["--debug", "auth", "status"]));
        assert!(!opens(&["plugins"]));
        assert!(!opens(&["upgrade"]));
    }

    #[test]
    fn a_session_in_a_folder_of_a_zone_receives_the_memory() {
        let (root, memory, directory) = session_setup("zone");
        fs::create_dir_all(directory.join("src")).unwrap();
        let injection = for_directory(&root, &memory, &root.join("data"), &directory.join("src"), false);
        assert_eq!(injection.args.len(), 2);
        assert!(injection.warnings.is_empty(), "{:?}", injection.warnings);
        assert!(directory.join("CLAUDE.md").is_file(), "in the folder of the zone");
        assert!(!directory.join("src/CLAUDE.md").exists());
        fs::remove_dir_all(root).unwrap();
    }

    const CODEX_ONLY: AgentSet = AgentSet { claude: false, codex_or_opencode: true };

    #[test]
    fn a_codex_session_writes_its_instructions_and_nothing_for_claude_without_an_account() {
        let (root, memory, directory) = session_setup("codex-zone");
        fs::create_dir_all(directory.join("src")).unwrap();
        let reader = Reader { account: "cx", closed: false };
        let warnings = instructions_for(&memory, &root.join("home"), &directory.join("src"), reader, CODEX_ONLY);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(fs::read_to_string(directory.join("AGENTS.md")).unwrap().ends_with("PROJECT RULES\n"));
        assert!(!directory.join("CLAUDE.md").exists());
        assert!(fs::read_dir(root.join("data")).is_err(), "no startup file, no plugin");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_codex_session_of_a_closed_group_writes_only_in_a_zone_that_names_it() {
        let (root, memory, directory) = session_setup("codex-closed");
        let reader = Reader { account: "work", closed: true };
        assert!(instructions_for(&memory, &root.join("home"), &directory, reader, CODEX_ONLY).is_empty());
        assert!(!directory.join("AGENTS.md").exists());
        let named = format!("---\ndirectory: {}\naccounts: work\n---\nPROJECT RULES", directory.display());
        fs::write(root.join("memory/projets/p/claude.md"), named).unwrap();
        assert!(instructions_for(&memory, &root.join("home"), &directory, reader, CODEX_ONLY).is_empty());
        assert!(directory.join("AGENTS.md").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_codex_session_outside_every_zone_writes_nothing() {
        let (root, memory, directory) = session_setup("codex-outside");
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let reader = Reader { account: "cx", closed: false };
        assert!(instructions_for(&memory, &root.join("home"), &elsewhere, reader, CODEX_ONLY).is_empty());
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        assert!(!directory.join("AGENTS.md").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_that_cannot_be_read_is_a_warning_of_the_session() {
        let (root, memory, directory) = session_setup("broken-zone");
        memory.ensure_project("broken").unwrap();
        fs::write(root.join("memory/projets/broken/claude.md"), "---\ndirectory: ~/x\n").unwrap();
        let injection = for_directory(&root, &memory, &root.join("data"), &directory, false);
        assert_eq!(injection.args.len(), 2);
        assert_eq!(injection.warnings.len(), 1);
        assert!(injection.warnings[0].starts_with("projets/broken/claude.md: "));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_isolated_account_receives_nothing_and_nothing_is_written() {
        let (root, memory, directory) = session_setup("isolated");
        let data = root.join("data");
        assert_eq!(for_directory(&root, &memory, &data, &directory, true), Injection::default());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
        assert!(!data.exists());
        fs::remove_dir_all(root).unwrap();
    }

    /// `session_setup` with the zone `p` reserved to the account `work`, an index, a skill and `setup/`.
    fn reserved_setup(label: &str) -> (PathBuf, Memory, PathBuf) {
        let (root, memory, directory) = session_setup(label);
        let instructions = format!("---\ndirectory: {}\naccounts: work\n---\nPROJECT RULES", directory.display());
        fs::write(root.join("memory/projets/p/claude.md"), instructions).unwrap();
        fs::write(root.join("memory/projets/p/INDEX.md"), "PROJECT INDEX").unwrap();
        fs::write(root.join("memory/projets/p/skills.md"), "rust\n").unwrap();
        fs::create_dir_all(root.join("memory/skills/rust")).unwrap();
        fs::write(root.join("memory/skills/rust/SKILL.md"), "---\nname: rust\ndescription: d\n---\nbody").unwrap();
        fs::create_dir_all(root.join("memory/setup")).unwrap();
        fs::write(root.join("memory/setup/machine.md"), "MACHINE").unwrap();
        (root, memory, directory)
    }

    #[test]
    fn a_closed_group_in_a_zone_naming_it_gets_global_its_index_and_skills_without_setup() {
        let (root, memory, directory) = reserved_setup("closed-zone");
        let data = root.join("data");
        let injection = for_directory(&root, &memory, &data, &directory, true);
        let startup = data.join("startup").join("closed").join("p.md");
        let expected: Vec<OsString> = vec![
            "--append-system-prompt-file".into(),
            startup.clone().into_os_string(),
            "--plugin-dir".into(),
            data.join("plugins").join("p").into_os_string(),
        ];
        assert_eq!(injection, Injection { args: expected, warnings: Vec::new() });
        assert_eq!(fs::read_to_string(startup).unwrap(), format!("RULE\n\nPROJECT INDEX\n\n{ARTIFACTS_LINE}"));
        assert!(gives_startup_file(&injection));
        assert!(fs::read_to_string(directory.join("CLAUDE.md")).unwrap().ends_with("PROJECT RULES\n"));
        assert!(data.join("plugins/p/skills/rust/SKILL.md").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_closed_group_outside_its_zone_receives_nothing() {
        let (root, memory, _) = reserved_setup("closed-elsewhere");
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        assert_eq!(for_directory(&root, &memory, &root.join("data"), &elsewhere, true), Injection::default());
        assert!(!root.join("data").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_account_in_a_reserved_zone_gets_global_and_setup_without_the_offer_of_a_zone() {
        let (root, memory, directory) = reserved_setup("reserved-other");
        let data = root.join("data");
        let injection = for_directory(&root, &memory, &data, &directory, false);
        let file = data.join("startup-reserved.md");
        assert_eq!(injection, Injection { args: vec!["--append-system-prompt-file".into(), file.clone().into_os_string()], warnings: Vec::new() });
        assert_eq!(fs::read_to_string(file).unwrap(), format!("RULE\n\nMACHINE\n\n{ARTIFACTS_LINE}"));
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 0, "no instructions written");
        assert!(!data.join("plugins").exists(), "no skills");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_directory_outside_every_zone_receives_global_setup_and_the_line_only() {
        let (root, memory, _) = session_setup("no-zone");
        fs::create_dir_all(root.join("memory/setup")).unwrap();
        fs::write(root.join("memory/setup/machine.md"), "MACHINE").unwrap();
        fs::write(root.join("memory/projets/p/INDEX.md"), "PROJECT INDEX").unwrap();
        let data = root.join("data");
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let injection = for_directory(&root, &memory, &data, &elsewhere, false);
        let file = data.join("startup-outside.md");
        assert_eq!(injection, Injection { args: vec!["--append-system-prompt-file".into(), file.clone().into_os_string()], warnings: Vec::new() });
        assert_eq!(fs::read_to_string(file).unwrap(), format!("RULE\n\nMACHINE\n\n{OUTSIDE_LINE}\n\n{ARTIFACTS_LINE}"));
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0, "no instructions written");
        assert!(!data.join("plugins").exists(), "no skills");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_memory_that_fails_is_a_warning_and_the_session_still_starts() {
        let (root, memory, directory) = session_setup("fails");
        let blocked = root.join("data-is-a-file");
        fs::write(&blocked, "x").unwrap();
        let injection = for_directory(&root, &memory, &blocked, &directory, false);
        assert!(injection.args.is_empty());
        assert!(injection.warnings[0].starts_with("memory not loaded: "));
        fs::remove_dir_all(root).unwrap();
    }

    struct Setup {
        root: PathBuf,
        memory: Memory,
        data: PathBuf,
        project: PathBuf,
    }

    /// A memory with a zone for project `p`, and an empty project folder.
    fn setup(label: &str) -> Setup {
        let root = std::env::temp_dir().join(format!("kindric-injection-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let memory = Memory::at(root.join("memory"));
        memory.ensure_project("p").unwrap();
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        let data = root.join("data");
        Setup { root, memory, data, project }
    }

    impl Setup {
        fn memory_file(&self, relative: &str, text: &str) {
            let path = self.root.join("memory").join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn prepare(&self) -> Injection {
            prepare(&self.memory, &self.data, "p", &self.project, &threshold(memory::WARNING_BYTES), AgentSet::ALL).unwrap()
        }

        fn plugin(&self) -> PathBuf {
            self.data.join("plugins").join("p")
        }

        fn finish(self) {
            fs::remove_dir_all(self.root).unwrap();
        }
    }

    #[test]
    fn a_complete_zone_gives_the_startup_file_the_skills_and_the_instructions() {
        let s = setup("complete");
        s.memory_file("global/rules.md", "RULE");
        s.memory_file("perso/life.md", "PRIVATE");
        s.memory_file("projets/p/claude.md", "PROJECT RULES");
        s.memory_file("projets/p/skills.md", "rust\n");
        s.memory_file("skills/rust/SKILL.md", "---\nname: rust\ndescription: d\n---\nbody");

        let injection = s.prepare();

        let startup = s.data.join("startup").join("p.md");
        let expected: Vec<OsString> = vec![
            "--append-system-prompt-file".into(),
            startup.clone().into_os_string(),
            "--plugin-dir".into(),
            s.plugin().into_os_string(),
        ];
        assert_eq!(injection, Injection { args: expected, warnings: Vec::new() });
        let text = fs::read_to_string(startup).unwrap();
        assert_eq!(text, format!("RULE\n\n{ARTIFACTS_LINE}"));
        assert!(fs::read_to_string(s.project.join("CLAUDE.md")).unwrap().ends_with("PROJECT RULES\n"));
        assert!(s.project.join("AGENTS.md").is_file());
        assert!(s.plugin().join(".claude-plugin/plugin.json").is_file());
        assert!(s.plugin().join("skills/rust/SKILL.md").is_file());
        s.finish();
    }

    #[test]
    fn an_empty_zone_gets_only_the_artifacts_line_and_writes_nothing_in_the_project() {
        let s = setup("empty");
        let startup = s.data.join("startup").join("p.md");
        let expected = Injection { args: vec!["--append-system-prompt-file".into(), startup.clone().into_os_string()], warnings: Vec::new() };
        assert_eq!(s.prepare(), expected);
        assert_eq!(fs::read_to_string(startup).unwrap(), ARTIFACTS_LINE);
        assert_eq!(fs::read_dir(&s.project).unwrap().count(), 0);
        s.finish();
    }

    #[test]
    fn the_plugin_holds_only_the_skills_of_the_list() {
        let s = setup("listed");
        s.memory_file("projets/p/skills.md", "- rust\n");
        s.memory_file("skills/rust/SKILL.md", "r");
        s.memory_file("skills/rust/more/notes.md", "n");
        s.memory_file("skills/front/SKILL.md", "f");
        s.prepare();
        assert!(s.plugin().join("skills/rust/more/notes.md").is_file());
        assert!(!s.plugin().join("skills/front").exists());
        s.finish();
    }

    #[test]
    fn a_skill_taken_off_the_list_goes_away_at_the_next_launch() {
        let s = setup("removed");
        s.memory_file("projets/p/skills.md", "rust\nfront\n");
        s.memory_file("skills/rust/SKILL.md", "r");
        s.memory_file("skills/front/SKILL.md", "f");
        s.prepare();
        assert!(s.plugin().join("skills/front/SKILL.md").is_file());

        s.memory_file("projets/p/skills.md", "rust\n");
        s.prepare();
        assert!(!s.plugin().join("skills/front").exists());
        assert!(s.plugin().join("skills/rust/SKILL.md").is_file());
        assert_eq!(fs::read_dir(s.data.join("plugins")).unwrap().count(), 1, "no temporary folder left");
        s.finish();
    }

    #[test]
    fn with_no_skill_left_the_option_goes_but_the_folder_stays_for_older_sessions() {
        let s = setup("no-skill");
        s.memory_file("projets/p/skills.md", "rust\n");
        s.memory_file("skills/rust/SKILL.md", "r");
        s.prepare();
        s.memory_file("projets/p/skills.md", "");
        let injection = s.prepare();
        assert!(!injection.args.contains(&OsString::from("--plugin-dir")), "{:?}", injection.args);
        assert!(s.plugin().join(".claude-plugin/plugin.json").is_file());
        assert!(!s.plugin().join("skills").exists());
        s.finish();
    }

    #[test]
    fn a_skill_that_is_missing_or_leaves_its_folder_is_a_warning_and_copies_nothing() {
        let s = setup("bad-names");
        s.memory_file("perso/SKILL.md", "PRIVATE");
        s.memory_file("projets/p/skills.md", "../perso\nmissing\n");
        let injection = s.prepare();
        assert_eq!(injection.warnings, ["skills.md: no skill named ../perso", "skills.md: no skill named missing"]);
        assert!(!injection.args.contains(&OsString::from("--plugin-dir")), "{:?}", injection.args);
        assert!(!s.plugin().join("skills").exists());
        s.finish();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_skill_is_not_followed() {
        let s = setup("skill-link");
        s.memory_file("perso/life.md", "PRIVATE");
        s.memory_file("projets/p/skills.md", "rust\n");
        s.memory_file("skills/rust/SKILL.md", "r");
        std::os::unix::fs::symlink(s.root.join("memory/perso/life.md"), s.root.join("memory/skills/rust/life.md")).unwrap();
        s.prepare();
        assert!(s.plugin().join("skills/rust/SKILL.md").is_file());
        assert!(fs::symlink_metadata(s.plugin().join("skills/rust/life.md")).is_err());
        s.finish();
    }

    #[test]
    fn a_closed_group_receives_the_frozen_rules_and_the_others_the_new_ones() {
        let s = setup("closed-frozen");
        s.memory_file("global/rules.md", "NEW");
        s.memory_file("global-ferme/rules.md", "FROZEN");
        prepare_closed(&s.memory, &s.data, "p", &s.project, &threshold(memory::WARNING_BYTES), AgentSet::ALL).unwrap();
        let closed = fs::read_to_string(s.data.join("startup").join("closed").join("p.md")).unwrap();
        assert!(closed.starts_with("FROZEN") && !closed.contains("NEW"), "{closed}");
        s.prepare();
        let open = fs::read_to_string(s.data.join("startup").join("p.md")).unwrap();
        assert!(open.starts_with("NEW") && !open.contains("FROZEN"), "{open}");
        s.finish();
    }

    #[test]
    fn the_mode_of_the_zone_reaches_its_sessions_and_a_missing_one_is_a_warning() {
        let s = setup("mode");
        s.memory_file("global/rules.md", "RULE");
        s.memory_file("modes/apprendre.md", "LEARN");
        s.memory_file("modes/deleguer.md", "DELEGATE");
        s.memory_file("projets/p/claude.md", "---\nmode: apprendre\n---\nPROJECT RULES");
        let injection = s.prepare();
        assert!(injection.warnings.is_empty(), "{:?}", injection.warnings);
        let text = fs::read_to_string(s.data.join("startup").join("p.md")).unwrap();
        assert_eq!(text, format!("RULE\n\nLEARN\n\n{ARTIFACTS_LINE}"));
        assert!(!fs::read_to_string(s.project.join("CLAUDE.md")).unwrap().contains("mode"), "the header stays in the memory");

        s.memory_file("projets/p/claude.md", "---\nmode: apprendr\n---\nPROJECT RULES");
        let injection = s.prepare();
        let missing = s.root.join("memory").join("modes").join("apprendr.md");
        assert_eq!(injection.warnings, [format!("mode of p not loaded: {} is missing", missing.display())]);
        assert_eq!(injection.args.len(), 2, "the session still starts with its startup file");

        s.memory_file("projets/p/claude.md", "---\nmode: ../global/rules\n---\n");
        let injection = s.prepare();
        assert!(injection.warnings[0].starts_with("mode of p not loaded: mode \"../global/rules\""), "{:?}", injection.warnings);
        s.finish();
    }

    #[test]
    fn a_closed_group_receives_no_mode() {
        let s = setup("mode-closed");
        s.memory_file("global/rules.md", "RULE");
        s.memory_file("modes/deleguer.md", "DELEGATE");
        s.memory_file("projets/p/claude.md", "---\naccounts: work\nmode: deleguer\n---\n");
        prepare_closed(&s.memory, &s.data, "p", &s.project, &threshold(memory::WARNING_BYTES), AgentSet::ALL).unwrap();
        let text = fs::read_to_string(s.data.join("startup").join("closed").join("p.md")).unwrap();
        assert!(!text.contains("DELEGATE"), "{text}");
        assert!(text.starts_with("RULE"));
        s.finish();
    }

    #[test]
    fn a_refused_file_is_a_warning_and_the_rest_still_happens() {
        let s = setup("refused");
        s.memory_file("global/rules.md", "RULE");
        s.memory_file("projets/p/claude.md", "PROJECT RULES");
        fs::write(s.project.join("CLAUDE.md"), "someone else's\n").unwrap();
        let injection = s.prepare();
        assert_eq!(injection.warnings, ["CLAUDE.md: not written by kindric, left as it is"]);
        assert_eq!(fs::read_to_string(s.project.join("CLAUDE.md")).unwrap(), "someone else's\n");
        assert!(s.project.join("AGENTS.md").is_file());
        assert_eq!(injection.args.len(), 2);
        s.finish();
    }

    #[test]
    fn without_a_memory_folder_nothing_is_added_and_nothing_written() {
        let root = std::env::temp_dir().join(format!("kindric-no-memory-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let injection = for_directory(&root, &Memory::at(root.join("memory")), &root.join("data"), &root, false);
        assert_eq!(injection, Injection::default());
        assert!(!root.join("data").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn outside_every_zone_with_an_empty_memory_the_line_comes_alone() {
        let root = std::env::temp_dir().join(format!("kindric-outside-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let injection = prepare_outside(&Memory::at(root.join("memory")), &root.join("data"), &threshold(memory::WARNING_BYTES), true).unwrap();
        assert_eq!(injection.args.len(), 2);
        assert_eq!(fs::read_to_string(root.join("data/startup-outside.md")).unwrap(), format!("{OUTSIDE_LINE}\n\n{ARTIFACTS_LINE}"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn outside_every_zone_too_much_at_startup_is_a_warning() {
        let root = std::env::temp_dir().join(format!("kindric-outside-size-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("memory/global")).unwrap();
        fs::write(root.join("memory/global/rules.md"), "x".repeat(usize::try_from(memory::WARNING_BYTES).unwrap())).unwrap();
        let injection = prepare_outside(&Memory::at(root.join("memory")), &root.join("data"), &threshold(memory::WARNING_BYTES), true).unwrap();
        assert_eq!(injection.warnings, ["memory opened at startup: 30 KB, above the 30 KB warning: raise it in kindric's settings or in /c/memory-warning"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_edited_by_hand_is_a_warning() {
        assert_eq!(outcome_warning("AGENTS.md", Outcome::EditedByHand).unwrap(), "AGENTS.md: edited by hand, not regenerated");
        assert_eq!(outcome_warning("AGENTS.md", Outcome::Written), None);
        assert_eq!(outcome_warning("AGENTS.md", Outcome::Unchanged), None);
        assert_eq!(outcome_warning("AGENTS.md", Outcome::EmptySource), None);
    }

    #[test]
    fn a_broken_header_is_a_warning_and_the_session_still_gets_the_rest() {
        let s = setup("header");
        s.memory_file("global/rules.md", "RULE");
        s.memory_file("projets/p/claude.md", "---\naccess: perso\n");
        let injection = s.prepare();
        assert_eq!(injection.warnings.len(), 1);
        assert!(injection.warnings[0].contains("not generated"));
        assert_eq!(injection.args.len(), 2);
        assert_eq!(fs::read_dir(&s.project).unwrap().count(), 0);
        s.finish();
    }

    #[test]
    fn the_warning_follows_the_threshold_set() {
        let s = setup("threshold");
        s.memory_file("global/rules.md", &"x".repeat(2 * 1024));
        let low = prepare(&s.memory, &s.data, "p", &s.project, &threshold(1024), AgentSet::ALL).unwrap();
        assert_eq!(low.warnings, ["memory opened at startup: 2 KB, above the 1 KB warning: raise it in kindric's settings or in /c/memory-warning"]);
        let high = prepare(&s.memory, &s.data, "p", &s.project, &threshold(1024 * 1024), AgentSet::ALL).unwrap();
        assert!(high.warnings.is_empty(), "{:?}", high.warnings);
        s.finish();
    }

    #[test]
    fn too_much_at_startup_is_a_warning_and_nothing_is_cut() {
        let s = setup("size");
        let big = "x".repeat(usize::try_from(memory::WARNING_BYTES).unwrap() + 1);
        s.memory_file("global/rules.md", &big);
        let injection = s.prepare();
        assert_eq!(injection.warnings, ["memory opened at startup: 30 KB, above the 30 KB warning: raise it in kindric's settings or in /c/memory-warning"]);
        assert_eq!(fs::read_to_string(s.data.join("startup/p.md")).unwrap(), format!("{big}\n\n{ARTIFACTS_LINE}"));
        s.finish();
    }
}
