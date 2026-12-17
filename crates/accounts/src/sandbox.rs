//! The sandbox of a project: its sessions write in the project and nowhere else; they read and
//! reach the network as before. Off unless `projects/<zone>/sandbox` exists in the configuration.
//!
//! Claude Code's own sandbox holds the shell commands, and it is required: no sandbox, no session.
//! It does not hold the tools that write a file themselves (Write, Edit): `kindric-accounts
//! sandbox-hook` refuses those, from the folders written in the same settings file. The file is one
//! per account and project, as Claude Code keeps only the last `--settings` and a session reads its
//! own again when it starts again.
//!
//! Codex's own sandbox holds its commands and its file tool alike. Codex keeps a session without the
//! sandbox it was started with, so the sandbox goes where each start reads it again: the Codex
//! configuration of the project (see `codex_project`).
//!
//! OpenCode has no sandbox: kindric gives it one (see `opencode_sandbox`).
//!
//! An account of a closed group keeps its own rules instead (see `isolation`).

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

use crate::added_servers;
use crate::codex_project::quoted;
use crate::console::hide_console;
use crate::error::{Error, Result, fail};
use crate::files;
use crate::memory::{Memory, Reader};
use crate::paths::{Paths, expand_home};
use crate::projects;
use crate::registry;
use crate::usage;

/// The command Claude Code runs before a tool writes a file, and when a session starts.
pub const SUBCOMMAND: &str = "sandbox-hook";
/// In the environment of a sandboxed session: its settings file, where the hook reads the folders.
pub const FILE_VARIABLE: &str = "KINDRIC_SANDBOX_SETTINGS";
/// In the folder of a project: the sandbox is on while it exists.
const SWITCH: &str = "sandbox";
/// The tools of Claude Code that write the file they name, outside its sandbox.
const FILE_WRITERS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];
/// The folders of kindric's data that the commands a session runs write in: `kindric ask` and
/// `kindric away`.
const KINDRIC_FOLDERS: [&str; 2] = ["overview", "away"];
/// The caches of tools, in the home folder; cargo's and the system's are found apart.
const HOME_CACHES: [&str; 5] = [".npm", ".gradle/caches", ".bun/install/cache", ".local/share/pnpm/store", "go/pkg"];
/// In cargo's folder, what is not a cache: programs, and settings that run one.
const CARGO_KEPT: [&str; 4] = ["bin", "config.toml", "credentials.toml", "env"];

/// Whether shell commands are held too. On Windows Claude Code may have no sandbox to start, and
/// would refuse to run: there, only its file tools are held.
const HOLDS_COMMANDS: bool = !cfg!(windows);

/// What a session is told when it starts.
const START: &str = "This project's sandbox is on: you may write only in the project's folders, its memory zone, the temporary folder and the caches of the build tools. Reading and the network stay open. \
When something is refused because of it (\"Read-only file system\", \"Operation not permitted\", a file outside the project, git's configuration and hooks, ssh, a service of the system), do not look for a way around it: \
give the user the exact command to run in their own terminal, say what it is for, and go on with what does not depend on it. \
In a shell command, put temporary files in a folder of your own in $TMPDIR: $CLAUDE_JOB_DIR/tmp is read-only there. \
Name the files you give to `git add`: the sandbox puts empty files at the top of the repository that `git add -A` cannot read.";

/// The same for OpenCode, whose sandbox is kindric's own (see `opencode_sandbox`).
pub(crate) const START_OPENCODE: &str = "This project's sandbox is on: you may write only in the project's folders, its memory zone, the temporary folder and the caches of the build tools. Reading and the network stay open. \
When something is refused because of it (\"Read-only file system\", \"Operation not permitted\", a file outside the project, git's configuration and hooks, the configurations of the agents), do not look for a way around it: \
give the user the exact command to run in their own terminal, say what it is for, and go on with what does not depend on it.";

/// The same where shell commands are not held.
const START_FILES: &str = "This project's sandbox is on: write only in the project's folders, its memory zone, the temporary folder and the caches of the build tools. Reading and the network stay open. \
Your file tools are refused elsewhere; shell commands are not held on this system, so keep to the same folders yourself. \
For a change outside the project, give the user the exact command to run in their own terminal, and say what it is for.";

fn switch(paths: &Paths, zone: &str) -> PathBuf {
    projects::project_dir(paths, zone).join(SWITCH)
}

/// Whether the sandbox of the project of `zone` is on.
pub fn is_on(paths: &Paths, zone: &str) -> bool {
    switch(paths, zone).exists()
}

/// Turns the sandbox of the project of `zone`, one of the memory's, on or off.
pub fn switch_project(paths: &Paths, zone: &str, on: bool) -> Result<()> {
    added_servers::known_zone(paths, zone)?;
    set(paths, zone, on).map_err(|error| Error(format!("cannot write {}: {error}", switch(paths, zone).display())))
}

/// Turns the sandbox of the project of `zone` on or off: for the next sessions of Claude Code and
/// Codex, at once for those of OpenCode.
pub fn set(paths: &Paths, zone: &str, on: bool) -> io::Result<()> {
    let switch = switch(paths, zone);
    if on {
        switch.parent().map_or(Ok(()), files::create_private_dir)?;
        return files::write_atomic(&switch, "The sessions of this project write only in it. Delete this file to turn that off.\n");
    }
    match fs::remove_file(&switch) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// What a sandboxed session may write, and what it may not inside of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Sandbox {
    pub zone: String,
    pub writable: Vec<PathBuf>,
    pub kept: Vec<PathBuf>,
}

/// The sandbox of a session of `account` in `directory`: that of the deepest project holding the
/// directory, whoever it is reserved to. `None` when it is off, in no project, or when the account
/// is in a closed group.
pub fn for_session(paths: &Paths, account: &str, directory: &Path) -> Result<Option<Sandbox>> {
    let root = Memory::default_root_for(paths).map_err(|error| Error(format!("the sandbox of the project is not known: {error}")))?;
    in_memory(paths, &Memory::at(root), account, directory)
}

fn in_memory(paths: &Paths, memory: &Memory, account: &str, directory: &Path) -> Result<Option<Sandbox>> {
    let Some(home) = paths.home() else {
        return Ok(None);
    };
    if registry::is_isolated(paths, account)? || !memory.exists() {
        return Ok(None);
    }
    let failed = |error: io::Error| Error(format!("cannot tell whether {} is in a sandboxed project: {error}", directory.display()));
    let Some(zone) = memory.zone_of(directory, home).map_err(failed)?.zone.map(|zone| zone.name) else {
        return Ok(None);
    };
    let given = memory.zone_for(directory, home, Reader { account, closed: false }).map_err(failed)?.zone;
    let notes = given.is_some_and(|given| given.name == zone);
    of_zone(paths, memory, &zone, notes)
}

/// The sandbox of the project of `zone`, with its notes in the memory writable when `notes` is
/// true; `None` when it is off.
pub(crate) fn of_zone(paths: &Paths, memory: &Memory, zone: &str, notes: bool) -> Result<Option<Sandbox>> {
    let Some(home) = paths.home().filter(|_| is_on(paths, zone)) else {
        return Ok(None);
    };
    let folders = memory.folders_of(zone, home);
    let mut writable = folders.map_err(|error| Error(format!("cannot read the folders of the project {zone}: {error}")))?;
    if notes {
        writable.push(memory.projects_dir().join(zone));
    }
    writable.extend(temporary_folders());
    if let Some(data) = paths.kindric_data_dir() {
        for folder in KINDRIC_FOLDERS.map(|folder| data.join(folder)) {
            // The sandbox opens only what exists.
            files::create_private_dir(&folder).map_err(|error| Error(format!("cannot create {}: {error}", folder.display())))?;
            writable.push(folder);
        }
    }
    let cargo = std::env::var_os("CARGO_HOME").filter(|value| !value.is_empty()).map_or_else(|| home.join(".cargo"), PathBuf::from);
    let caches = HOME_CACHES.iter().map(|cache| home.join(cache)).chain(dirs::cache_dir()).chain([cargo.clone()]);
    writable.extend(caches.filter(|cache| cache.is_dir()));
    let kept = CARGO_KEPT.iter().map(|kept| cargo.join(kept)).filter(|kept| kept.exists()).collect();
    Ok(Some(Sandbox { zone: zone.into(), writable, kept }))
}

impl Sandbox {
    /// The folders Codex may write in. It has no list of what to keep inside of one: a folder
    /// holding something kept gives way to its other folders. Codex keeps `.git`, `.codex` and
    /// `.agents` of each by itself.
    fn codex_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        for folder in self.writable.iter().filter(|folder| folder.is_dir()) {
            if !self.kept.iter().any(|kept| kept.starts_with(folder)) {
                roots.push(folder.clone());
                continue;
            }
            let inside = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
            let mut inside: Vec<PathBuf> = inside.filter(|path| path.is_dir() && !self.kept.contains(path)).collect();
            inside.sort();
            roots.extend(inside);
        }
        roots
    }

    /// What Codex's configuration says of this sandbox: the keys, and their values in TOML.
    fn codex_settings(&self) -> [(&'static str, String); 3] {
        let roots: Vec<String> = self.codex_roots().iter().map(|root| quoted(&root.to_string_lossy())).collect();
        [
            ("sandbox_mode", quoted("workspace-write")),
            ("sandbox_workspace_write.network_access", "true".into()),
            ("sandbox_workspace_write.writable_roots", format!("[{}]", roots.join(", "))),
        ]
    }

    /// The sandbox as the start of a Codex configuration file: tables may follow.
    pub(crate) fn codex_config(&self) -> String {
        let lines: String = self.codex_settings().iter().map(|(key, value)| format!("{key} = {value}\n")).collect();
        format!("{lines}\n")
    }

    /// The sandbox as options of `codex`, which win over its configuration files.
    pub fn codex_args(&self) -> Vec<OsString> {
        self.codex_settings().iter().flat_map(|(key, value)| ["-c".into(), format!("{key}={value}").into()]).collect()
    }
}

/// The system's temporary folder, and `/tmp`, which programs name themselves.
fn temporary_folders() -> Vec<PathBuf> {
    let mut folders = vec![std::env::temp_dir()];
    let shared = PathBuf::from("/tmp");
    if cfg!(unix) && !folders.contains(&shared) {
        folders.push(shared);
    }
    folders
}

/// Changes the object `object[key]` with `change`; it starts empty when it is missing or not one.
fn change_object(object: &mut Map<String, Value>, key: &str, change: impl FnOnce(&mut Map<String, Value>)) {
    let mut inner = match object.remove(key) {
        Some(Value::Object(inner)) => inner,
        _ => Map::new(),
    };
    change(&mut inner);
    object.insert(key.into(), Value::Object(inner));
}

/// Adds `added` to the list `object[key]`, after what it holds.
fn extend_list(object: &mut Map<String, Value>, key: &str, added: impl IntoIterator<Item = Value>) {
    let mut list = match object.remove(key) {
        Some(Value::Array(list)) => list,
        _ => Vec::new(),
    };
    for value in added {
        if !list.contains(&value) {
            list.push(value);
        }
    }
    object.insert(key.into(), Value::Array(list));
}

fn texts(paths: &[PathBuf]) -> impl Iterator<Item = Value> {
    paths.iter().map(|path| Value::from(path.to_string_lossy()))
}

/// `settings` (the text of a settings file, or none) with the sandbox `sandbox`, its hook `hook`
/// (a command line) and `file`, where these settings go. What else they hold is kept.
/// With `commands` false, shell commands stay free: the hook alone holds the file tools.
fn with_sandbox(
    settings: Option<&str>,
    sandbox: &Sandbox,
    hook: &str,
    file: &Path,
    commands: bool,
) -> std::result::Result<String, String> {
    let mut settings = match settings.map(serde_json::from_str::<Map<String, Value>>) {
        Some(Ok(settings)) => settings,
        Some(Err(error)) => return Err(error.to_string()),
        None => Map::new(),
    };
    change_object(&mut settings, "sandbox", |block| {
        if commands {
            block.insert("enabled".into(), true.into());
            block.insert("failIfUnavailable".into(), true.into());
        }
        block.insert("allowUnsandboxedCommands".into(), false.into());
        // The session asks before its commands as it did without the sandbox.
        block.entry("autoAllowBashIfSandboxed").or_insert(false.into());
        change_object(block, "filesystem", |filesystem| {
            extend_list(filesystem, "allowWrite", texts(&sandbox.writable));
            extend_list(filesystem, "denyWrite", texts(&sandbox.kept));
        });
        // Reading and the network stay open: keys can be read, the ssh agent and the local servers
        // can be reached.
        change_object(block, "credentials", |credentials| {
            credentials.entry("preset").or_insert("none".into());
        });
        change_object(block, "network", |network| {
            network.entry("allowAllUnixSockets").or_insert(true.into());
            network.entry("allowLocalBinding").or_insert(true.into());
            // Without it, Claude Code asks for each domain. A strict list is the user's own rule.
            if network.get("strictAllowlist") != Some(&Value::Bool(true)) {
                extend_list(network, "allowedDomains", ["*".into()]);
            }
        });
    });
    change_object(&mut settings, "env", |env| {
        env.insert(FILE_VARIABLE.into(), file.to_string_lossy().into());
    });
    let command = json!({ "type": "command", "command": hook });
    change_object(&mut settings, "hooks", |hooks| {
        extend_list(hooks, "PreToolUse", [json!({ "matcher": FILE_WRITERS.join("|"), "hooks": [command] })]);
        extend_list(hooks, "SessionStart", [json!({ "hooks": [command] })]);
    });
    Ok(format!("{}\n", Value::Object(settings)))
}

/// The settings file of the sessions of `name` in the sandbox of `zone`. A folder of its own: names
/// of zones are the user's.
fn settings_file(paths: &Paths, name: &str, zone: &str) -> PathBuf {
    paths.data_root.join(".shared-settings").join("sandbox").join(name).join(format!("{zone}.json"))
}

/// Writes `source` (the settings the session of `name` would get, or none) with `sandbox` added.
/// Returns the file to give with `--settings`. A failure must stop the launch: the session would
/// write anywhere.
pub fn write_settings(paths: &Paths, name: &str, source: Option<&Path>, sandbox: &Sandbox) -> Result<PathBuf> {
    let program = hook_program(&sandbox.zone)?;
    write_settings_with(paths, name, source, sandbox, &format!("\"{}\" {SUBCOMMAND}", program.display()))
}

fn write_settings_with(paths: &Paths, name: &str, source: Option<&Path>, sandbox: &Sandbox, hook: &str) -> Result<PathBuf> {
    let text = match source.map(fs::read_to_string) {
        None => None,
        Some(Ok(text)) => Some(text),
        Some(Err(error)) if error.kind() == io::ErrorKind::NotFound => None,
        Some(Err(error)) => return fail(format!("cannot read the settings of {name}: {error}")),
    };
    let file = settings_file(paths, name, &sandbox.zone);
    let content = with_sandbox(text.as_deref(), sandbox, hook, &file, HOLDS_COMMANDS).map_err(|error| Error(format!("the settings of {name}: {error}")))?;
    file.parent()
        .map_or(Ok(()), files::create_private_dir)
        .and_then(|()| files::write_atomic(&file, &content))
        .map_err(|error| Error(format!("cannot write {}: {error}", file.display())))?;
    Ok(file)
}

/// The kindric-accounts that holds the sessions of `zone`.
pub(crate) fn hook_program(zone: &str) -> Result<PathBuf> {
    match usage::program().filter(|program| answers(program)) {
        Some(program) => Ok(program),
        None => fail(format!("the sandbox of {zone} is on and no kindric-accounts in PATH has `{SUBCOMMAND}`: update kindric, or turn the sandbox off")),
    }
}

/// Whether `program` knows the hook: an older one shows its usage and exits with another code.
fn answers(program: &Path) -> bool {
    let mut probe = Command::new(program);
    hide_console(&mut probe);
    probe.arg(SUBCOMMAND).env_remove(FILE_VARIABLE).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    probe.status().is_ok_and(|status| status.success())
}

/// What the hook reads in the settings file of its session.
pub(crate) struct Held {
    pub writable: Vec<PathBuf>,
    pub kept: Vec<PathBuf>,
}

fn held(settings: &str, home: &Path) -> std::result::Result<Held, String> {
    let settings: Value = serde_json::from_str(settings).map_err(|error| error.to_string())?;
    let list = |key: &str| -> Vec<PathBuf> {
        let paths = settings.pointer(&format!("/sandbox/filesystem/{key}")).and_then(Value::as_array);
        paths.into_iter().flatten().filter_map(Value::as_str).map(|path| expand_home(path, home)).filter(|path| path.is_absolute()).collect()
    };
    Ok(Held { writable: list("allowWrite"), kept: list("denyWrite") })
}

/// What Claude Code itself has a session write, outside the project: its notes on the project, its
/// plans, and the temporary folder of a background session (`job`).
fn of_claude_code(input: &Value, job: Option<&OsStr>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    let transcripts = input.get("transcript_path").and_then(Value::as_str).map(Path::new).and_then(Path::parent);
    if let Some(transcripts) = transcripts {
        folders.push(transcripts.join("memory"));
        // `<account>/projects/<folder>/<session>.jsonl`.
        folders.extend(transcripts.parent().and_then(Path::parent).map(|account| account.join("plans")));
    }
    folders.extend(job.filter(|job| !job.is_empty()).map(|job| Path::new(job).join("tmp")));
    folders
}

/// Whether `file` sets what runs outside the sandbox: the settings Claude Code, Codex and OpenCode
/// read in a project, which could loosen it, and git's configuration and hooks. The sandbox keeps commands from them too.
fn runs_outside(file: &Path) -> bool {
    // Windows and macOS find a file whatever the case of its name.
    let names: Vec<String> = file.components().map(|component| component.as_os_str().to_string_lossy().to_lowercase()).collect();
    let of_opencode = names.last().is_some_and(|name| matches!(name.as_str(), "opencode.json" | "opencode.jsonc"));
    of_opencode
        || names.windows(2).any(|pair| {
            matches!(
                (pair[0].as_str(), pair[1].as_str()),
                (".claude", "settings.json" | "settings.local.json")
                    | (".git", "config" | "hooks")
                    | (".codex", "config.toml")
                    | (".opencode", "plugin" | "plugins")
            )
        })
}

/// Why the tool call `input` (Claude Code's hook input) is refused: a file it may not write.
fn refusal(input: &Value, held: &Held, job: Option<&OsStr>) -> Option<String> {
    let tool = input.get("tool_name")?.as_str()?;
    if !FILE_WRITERS.contains(&tool) {
        return None;
    }
    let tool_input = input.get("tool_input")?;
    let file = tool_input.get("file_path").or_else(|| tool_input.get("notebook_path")).and_then(Value::as_str)?;
    let base = input.get("cwd").and_then(Value::as_str).map(PathBuf::from).unwrap_or_default();
    refused_file(&base.join(file), held, &of_claude_code(input, job))
}

/// Why a session may not change `file`, held by `held`; `own`: the folders its agent has it write in.
pub(crate) fn refused_file(file: &Path, held: &Held, own: &[PathBuf]) -> Option<String> {
    let target = resolved(file);
    let within = |folders: &[PathBuf]| folders.iter().any(|folder| target.starts_with(resolved(folder)));
    if within(&held.kept) || runs_outside(&target) {
        return Some(format!("{} changes what runs outside the project's sandbox: ask the user to change it.", target.display()));
    }
    if within(&held.writable) || within(own) {
        return None;
    }
    Some(format!("{} is outside the project, whose sandbox is on: write in the project, or ask the user to do it.", target.display()))
}

/// `path` with `.` and `..` taken away and its longest existing part through its links.
fn resolved(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {},
            Component::ParentDir => {
                plain.pop();
            },
            other => plain.push(other),
        }
    }
    let mut rest = Vec::new();
    let mut existing = plain.as_path();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |path, part| path.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            },
            _ => return plain,
        }
    }
}

/// What `kindric-accounts sandbox-hook` answers to `input`: the instruction when the session
/// starts, a refusal, or nothing. What it cannot read is refused, so that no write goes through by
/// mistake. Out of a sandboxed session (no `settings`), it answers nothing.
pub fn hook_answer(paths: &Paths, input: &str, settings: Option<&OsStr>, job: Option<&OsStr>) -> Option<String> {
    let settings = Path::new(settings?);
    let answered = serde_json::from_str::<Value>(input).map_err(|error| format!("what Claude Code sent: {error}")).and_then(|input| {
        if input.get("hook_event_name").and_then(Value::as_str) == Some("SessionStart") {
            return Ok(Some(json!({ "hookEventName": "SessionStart", "additionalContext": if HOLDS_COMMANDS { START } else { START_FILES } })));
        }
        let text = fs::read_to_string(settings).map_err(|error| format!("{}: {error}", settings.display()))?;
        let held = held(&text, paths.home().unwrap_or(Path::new(""))).map_err(|error| format!("{}: {error}", settings.display()))?;
        Ok(refusal(&input, &held, job).map(|reason| deny(&reason)))
    });
    let output = answered.unwrap_or_else(|error| Some(deny(&format!("kindric-accounts {SUBCOMMAND} could not read {error}"))))?;
    Some(json!({ "hookSpecificOutput": output }).to_string())
}

fn deny(reason: &str) -> Value {
    json!({ "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;

    /// A home with the project `api` in `~/Dev/api`, and the paths of kindric-accounts in it.
    fn project(label: &str) -> (PathBuf, Paths, Memory) {
        let home = test_dir::fresh(&format!("sandbox-{label}")).canonicalize().unwrap();
        let paths = Paths::from_roots(home.join("config"), home.join("data"), home.clone());
        let memory = Memory::at(home.join("memory"));
        let zone = memory.projects_dir().join("api");
        fs::create_dir_all(&zone).unwrap();
        fs::create_dir_all(home.join("Dev/api/src")).unwrap();
        fs::write(zone.join("claude.md"), "---\ndirectory: ~/Dev/api\n---\nrules\n").unwrap();
        (home, paths, memory)
    }

    fn call(tool: &str, file: &Path, cwd: &Path) -> Value {
        json!({ "hook_event_name": "PreToolUse", "tool_name": tool, "cwd": cwd, "tool_input": { "file_path": file } })
    }

    #[test]
    fn the_sandbox_is_off_until_it_is_turned_on_for_the_project() {
        let (home, paths, memory) = project("switch");
        let inside = home.join("Dev/api/src");
        assert_eq!(in_memory(&paths, &memory, "louis", &inside).unwrap(), None);
        set(&paths, "api", true).unwrap();
        assert!(is_on(&paths, "api"));
        let sandbox = in_memory(&paths, &memory, "louis", &inside).unwrap().unwrap();
        assert_eq!(sandbox.zone, "api");
        assert!(sandbox.writable.contains(&home.join("Dev/api")), "{sandbox:?}");
        assert!(sandbox.writable.contains(&memory.projects_dir().join("api")));
        for folder in KINDRIC_FOLDERS {
            let folder = home.join("data/kindric").join(folder);
            assert!(sandbox.writable.contains(&folder) && folder.is_dir(), "{sandbox:?}");
        }
        assert_eq!(in_memory(&paths, &memory, "louis", &home.join("Dev")).unwrap(), None, "in no project");
        set(&paths, "api", false).unwrap();
        set(&paths, "api", false).unwrap();
        assert_eq!(in_memory(&paths, &memory, "louis", &inside).unwrap(), None);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_a_project_of_the_memory_is_switched() {
        let (home, paths, _) = project("switch-project");
        assert!(switch_project(&paths, "../api", true).unwrap_err().to_string().contains("no project ../api"));
        fs::create_dir_all(home.join(".kindric/memory/projets/api")).unwrap();
        switch_project(&paths, "api", true).unwrap();
        assert!(is_on(&paths, "api"));
        switch_project(&paths, "api", false).unwrap();
        assert!(!is_on(&paths, "api"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn an_account_of_a_closed_group_keeps_its_own_rules() {
        let (home, paths, memory) = project("closed");
        set(&paths, "api", true).unwrap();
        let default = registry::DEFAULT_ACCOUNT;
        assert!(in_memory(&paths, &memory, default, &home.join("Dev/api")).unwrap().is_some());
        crate::groups::update(&paths, |groups| {
            groups.remove(crate::groups::ALL, default)?.create(default, true)?.add(default, default)
        })
        .unwrap();
        assert_eq!(in_memory(&paths, &memory, default, &home.join("Dev/api")).unwrap(), None);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_memory_of_a_project_reserved_to_others_is_not_opened() {
        let (home, paths, memory) = project("reserved");
        let instructions = memory.projects_dir().join("api/claude.md");
        fs::write(instructions, "---\ndirectory: ~/Dev/api\naccounts: work\n---\n").unwrap();
        set(&paths, "api", true).unwrap();
        let of = |account| in_memory(&paths, &memory, account, &home.join("Dev/api")).unwrap().unwrap().writable;
        let zone = memory.projects_dir().join("api");
        assert!(of("work").contains(&zone));
        assert!(!of("louis").contains(&zone));
        assert!(of("louis").contains(&home.join("Dev/api")), "the sandbox holds all the same");
        fs::remove_dir_all(home).unwrap();
    }

    fn sandbox() -> Sandbox {
        Sandbox { zone: "api".into(), writable: vec!["/p/api".into(), "/tmp".into()], kept: vec!["/h/.cargo/bin".into()] }
    }

    #[test]
    fn codex_gets_the_folders_around_what_is_kept() {
        let home = test_dir::fresh("sandbox-codex");
        let (project, cargo) = (home.join("api"), home.join("cargo"));
        for folder in [&project, &cargo.join("bin"), &cargo.join("registry"), &cargo.join("git")] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(cargo.join("config.toml"), "").unwrap();
        let sandbox = Sandbox {
            zone: "api".into(),
            writable: vec![project.clone(), home.join("missing"), cargo.clone()],
            kept: vec![cargo.join("bin"), cargo.join("config.toml")],
        };
        assert_eq!(sandbox.codex_roots(), [project, cargo.join("git"), cargo.join("registry")]);
        let config: toml::Table = toml::from_str(&format!("{}[mcp_servers.a]\ncommand = \"a\"\n", sandbox.codex_config())).unwrap();
        assert_eq!(config["sandbox_mode"].as_str(), Some("workspace-write"));
        assert_eq!(config["sandbox_workspace_write"]["network_access"].as_bool(), Some(true));
        assert_eq!(config["sandbox_workspace_write"]["writable_roots"].as_array().unwrap().len(), 3);
        assert_eq!(sandbox.codex_args()[..2], ["-c", "sandbox_mode=\"workspace-write\""]);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_settings_of_the_user_are_kept_and_cannot_loosen_the_sandbox() {
        let user = json!({
            "theme": "dark",
            "env": { "A": "1" },
            "hooks": { "PreToolUse": [{ "matcher": "Bash", "hooks": [] }] },
            "sandbox": {
                "enabled": false, "allowUnsandboxedCommands": true, "autoAllowBashIfSandboxed": true,
                "filesystem": { "allowWrite": ["/p/api", "/mine"], "denyRead": ["/secret"] },
                "network": { "allowedDomains": ["example.com"] }
            }
        });
        let text = with_sandbox(Some(&user.to_string()), &sandbox(), "hook", Path::new("/s/api.json"), true).unwrap();
        let settings: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(settings["theme"], "dark");
        assert_eq!(settings["env"], json!({ "A": "1", FILE_VARIABLE: "/s/api.json" }));
        let block = &settings["sandbox"];
        assert_eq!((&block["enabled"], &block["failIfUnavailable"]), (&json!(true), &json!(true)));
        assert_eq!(block["allowUnsandboxedCommands"], false);
        assert_eq!(block["autoAllowBashIfSandboxed"], true, "the user's choice");
        assert_eq!(block["filesystem"]["allowWrite"], json!(["/p/api", "/mine", "/tmp"]));
        assert_eq!(block["filesystem"]["denyWrite"], json!(["/h/.cargo/bin"]));
        assert_eq!(block["filesystem"]["denyRead"], json!(["/secret"]));
        assert_eq!(block["network"]["allowedDomains"], json!(["example.com", "*"]));
        assert_eq!(settings["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);
        assert_eq!(settings["hooks"]["SessionStart"][0]["hooks"][0]["command"], "hook");
    }

    #[test]
    fn without_settings_the_sandbox_asks_as_before_and_leaves_reading_open() {
        let text = with_sandbox(None, &sandbox(), "hook", Path::new("/s/api.json"), true).unwrap();
        let settings: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(settings["sandbox"]["autoAllowBashIfSandboxed"], false);
        assert_eq!(settings["sandbox"]["credentials"]["preset"], "none");
        assert_eq!(settings["sandbox"]["network"], json!({ "allowAllUnixSockets": true, "allowLocalBinding": true, "allowedDomains": ["*"] }));
        let strict = json!({ "sandbox": { "network": { "strictAllowlist": true, "allowedDomains": ["example.com"] } } });
        let text = with_sandbox(Some(&strict.to_string()), &sandbox(), "hook", Path::new("/s/api.json"), true).unwrap();
        let settings: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(settings["sandbox"]["network"]["allowedDomains"], json!(["example.com"]), "the user's own rule");
        // The hook leaves out a path that is not absolute, as `/p/api` on Windows.
        let project = std::env::temp_dir().join("api");
        let free = Sandbox { writable: vec![project.clone()], ..sandbox() };
        let text = with_sandbox(None, &free, "hook", Path::new("/s/api.json"), false).unwrap();
        let settings: Value = serde_json::from_str(&text).unwrap();
        assert!(settings["sandbox"].get("enabled").is_none(), "shell commands stay free");
        assert_eq!(held(&text, Path::new("/home/l")).unwrap().writable, [project], "the hook still holds the file tools");
        assert!(with_sandbox(Some("{broken"), &sandbox(), "hook", Path::new("/s"), true).is_err());
    }

    #[test]
    fn each_account_and_project_has_its_own_settings_file() {
        let (home, paths, _) = project("files");
        let source = home.join("settings.json");
        fs::write(&source, r#"{ "theme": "dark" }"#).unwrap();
        let write = |name, zone: &str, source: Option<&Path>| {
            write_settings_with(&paths, name, source, &Sandbox { zone: zone.into(), ..sandbox() }, "hook").unwrap()
        };
        let files = [write("louis", "api", Some(&source)), write("louis", "web", None), write("work", "api", Some(&home.join("none")))];
        assert!(files[0] != files[1] && files[0] != files[2] && files[1] != files[2]);
        assert!(fs::read_to_string(&files[0]).unwrap().contains("dark"));
        fs::write(&source, "{broken").unwrap();
        assert!(write_settings_with(&paths, "louis", Some(&source), &sandbox(), "hook").is_err());
        fs::remove_dir_all(home).unwrap();
    }

    /// What the hook refuses in a home holding a project; `Ok` is the sentence it gives.
    fn refused(home: &Path, file: &str) -> Option<String> {
        let held = Held { writable: vec![home.join("Dev/api"), home.join(".cargo")], kept: vec![home.join(".cargo/bin")] };
        let mut input = call("Write", Path::new(file), &home.join("Dev/api"));
        input["transcript_path"] = json!(home.join("account/projects/-Dev-api/s.jsonl"));
        refusal(&input, &held, Some(home.join("jobs/1").as_os_str()))
    }

    #[test]
    fn a_tool_writes_in_the_project_and_nowhere_else() {
        let (home, ..) = project("refusal");
        let at = |path: &str| home.join(path).to_string_lossy().into_owned();
        for allowed in [
            "src/new/main.rs".into(),
            at("Dev/api/a.txt"),
            at(".cargo/registry/x"),
            at("account/projects/-Dev-api/memory/note.md"),
            at("account/plans/plan.md"),
            at("jobs/1/tmp/script.py"),
            at("Dev/api/.claude/agents/a.md"),
            at("Dev/api/.gitignore"),
        ] {
            assert_eq!(refused(&home, &allowed), None, "{allowed}");
        }
        for outside in ["../other/a".into(), at("Dev/api-2/a"), at(".bashrc"), at("account/settings.json"), at("jobs/1/state.json")] {
            assert!(refused(&home, &outside).is_some_and(|reason| reason.contains("outside the project")), "{outside}");
        }
        for kept in [
            at(".cargo/bin/cargo"),
            ".claude/settings.json".into(),
            ".git/hooks/pre-commit".into(),
            "lib/.git/config".into(),
            ".codex/config.toml".into(),
            "opencode.json".into(),
            "lib/.opencode/opencode.jsonc".into(),
            ".opencode/plugin/mine.js".into(),
        ] {
            assert!(refused(&home, &kept).is_some_and(|reason| reason.contains("ask the user to change it")), "{kept}");
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_of_the_project_does_not_lead_out_of_it() {
        let (home, ..) = project("link");
        std::os::unix::fs::symlink(&home, home.join("Dev/api/out")).unwrap();
        assert!(refused(&home, "out/a").is_some());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_hook_tells_the_rule_refuses_and_fails_closed() {
        let (home, paths, _) = project("hook");
        let file = write_settings_with(&paths, "louis", None, &Sandbox { writable: vec![home.join("Dev/api")], ..sandbox() }, "hook").unwrap();
        let answer = |input: &str, settings: &Path| hook_answer(&paths, input, Some(settings.as_os_str()), None);
        let cwd = home.join("Dev/api");
        assert!(answer(r#"{"hook_event_name":"SessionStart"}"#, &file).unwrap().contains("sandbox is on"));
        assert_eq!(answer(&call("Write", Path::new("a"), &cwd).to_string(), &file), None);
        assert_eq!(answer(&call("Read", Path::new("/etc/hosts"), &cwd).to_string(), &file), None);
        let notebook = json!({ "tool_name": "NotebookEdit", "cwd": cwd, "tool_input": { "notebook_path": home.join("n.ipynb") } });
        for refused in [
            answer(&call("Edit", &home.join("b"), &cwd).to_string(), &file),
            answer(&notebook.to_string(), &file),
            answer("{broken", &file),
            answer(&call("Write", Path::new("a"), &cwd).to_string(), &home.join("gone.json")),
        ] {
            assert!(refused.unwrap().contains(r#""permissionDecision":"deny""#));
        }
        assert_eq!(hook_answer(&paths, "{broken", None, None), None, "not in a sandboxed session");
        fs::remove_dir_all(home).unwrap();
    }
}
