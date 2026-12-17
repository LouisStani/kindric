//! Starting Claude Code on an account.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::agent::Agent;
use crate::codex;
use crate::codex_project;
use crate::project_agents;
use crate::project_skills;
use crate::opencode;
use crate::opencode_project;
use crate::opencode_sandbox;
use crate::error::{Error, Result, fail};
use crate::injection;
use crate::isolation::{self, IsolatedSettings};
use crate::paths::Paths;
use crate::projects;
use crate::provider::{self, Provider};
use crate::registry;
use crate::sandbox;
use crate::shared;
use crate::theme;
use crate::usage;

/// Removed before starting Claude Code: a key or token exported in the shell must
/// never override the account the user picked, nor bill another one.
pub const STRIPPED_ENV: [&str; 3] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"];

#[cfg(windows)]
const CLAUDE_NAMES: [&str; 3] = ["claude.exe", "claude.cmd", "claude"];
#[cfg(not(windows))]
const CLAUDE_NAMES: [&str; 1] = ["claude"];

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The `claude` executable found in `path` (a `PATH`-style list), like `command -v`.
pub fn find_claude_in(path: &OsString) -> Option<PathBuf> {
    find_in(path, &CLAUDE_NAMES)
}

/// The first executable of `names` found in `path` (a `PATH`-style list).
pub(crate) fn find_in(path: &OsString, names: &[&str]) -> Option<PathBuf> {
    std::env::split_paths(path)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| is_executable(candidate))
}

pub fn require_claude() -> Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    match find_claude_in(&path) {
        Some(claude) => Ok(claude),
        None => fail("claude not found in PATH"),
    }
}

/// The account must be listed and its directory must exist.
pub fn require_account(paths: &Paths, name: &str) -> Result<PathBuf> {
    registry::require_existing_account(paths, name)?;
    let dir = paths.account_dir(name);
    if !dir.is_dir() {
        return fail(format!("missing directory for {name}: {}", dir.display()));
    }
    Ok(dir)
}

/// Arguments placed before the user's: the options of an isolated account, else `--settings`
/// with `settings` (the account's own file, see `usage`) or `~/.claude/settings.json` when it
/// exists, and `--mcp-config=<file>` (the `=` form: the option takes several values and would
/// swallow the next arguments otherwise). `conversation`: the launch opens one and the memory
/// gives no startup file, so an isolated account gets its rules of `global/` from `isolation`.
pub fn claude_args(
    paths: &Paths,
    isolated: Option<&IsolatedSettings>,
    settings: Option<&Path>,
    mcp_config: Option<&Path>,
    conversation: bool,
) -> Vec<OsString> {
    let mut args = Vec::new();
    let shared = paths.shared_root.join("settings.json");
    if let Some(isolated) = isolated {
        args.extend(isolated.args(conversation));
    } else if let Some(settings) = settings {
        args.push(OsString::from("--settings"));
        args.push(settings.as_os_str().to_os_string());
    } else if shared.is_file() {
        args.push(OsString::from("--settings"));
        args.push(shared.into_os_string());
    }
    if let Some(file) = mcp_config {
        let mut option = OsString::from("--mcp-config=");
        option.push(file);
        args.push(option);
    }
    args
}

pub struct Launch {
    pub command: Command,
    pub warnings: Vec<String>,
}

/// Gives the session the Claude Code theme `theme`: a copy, with the theme, of the settings file it
/// would get (see `theme`), in place of that file. What goes wrong leaves the session its usual
/// settings and says why.
fn apply_theme(
    paths: &Paths,
    name: &str,
    theme: &str,
    isolated: Option<&mut IsolatedSettings>,
    settings: &mut Option<PathBuf>,
    warnings: &mut Vec<String>,
) {
    let source = match (&isolated, &settings) {
        (Some(isolated), _) => isolated.file.clone(),
        (None, Some(file)) => file.clone(),
        (None, None) => paths.shared_root.join("settings.json"),
    };
    match theme::write_themed_settings(paths, name, Some(&source), theme) {
        Ok(file) => match isolated {
            Some(isolated) => isolated.file = file,
            None => *settings = Some(file),
        },
        Err(error) => warnings.push(format!("theme {theme} not given to the session: {error}")),
    }
}

/// Sends the session to the account's provider: a copy of the settings file it would get, with the
/// provider's address, models and key helper, in place of that file. Unlike the theme, a failure
/// stops the launch: without it the session would go to Anthropic.
fn apply_provider(
    paths: &Paths,
    name: &str,
    provider: &Provider,
    isolated: Option<&mut IsolatedSettings>,
    settings: &mut Option<PathBuf>,
) -> Result<()> {
    let source = match (&isolated, &settings) {
        (Some(isolated), _) => isolated.file.clone(),
        (None, Some(file)) => file.clone(),
        (None, None) => paths.shared_root.join("settings.json"),
    };
    let Some(program) = usage::program() else {
        return fail(format!("{name} uses {}: kindric-accounts must be in PATH to give the session its key", provider.provider.name()));
    };
    let file = provider::write_settings(paths, name, Some(&source), provider, &program)?;
    match isolated {
        Some(isolated) => isolated.file = file,
        None => *settings = Some(file),
    }
    Ok(())
}

/// Keeps the session in the project of `directory` when its sandbox is on: a copy of the settings
/// file it would get, with the sandbox, in place of that file. Last, so that the file is that of
/// the account and the project: another session of the account never writes over it. A failure
/// stops the launch. An account of a closed group has no sandbox (decision 181).
fn apply_sandbox(paths: &Paths, name: &str, directory: &Path, settings: &mut Option<PathBuf>) -> Result<()> {
    if let Some(sandbox) = sandbox::for_session(paths, name, directory)? {
        let source = settings.clone().unwrap_or_else(|| paths.shared_root.join("settings.json"));
        *settings = Some(sandbox::write_settings(paths, name, Some(&source), &sandbox)?);
    }
    Ok(())
}

/// The hooks of kindric a session gets: all of them, an isolated account too (decision 822), but
/// the guard, which it does not get: the rules it holds are the user's own, not those of a closed
/// group.
fn hooks_for(isolated: bool, all: usage::KindricHooks) -> usage::KindricHooks {
    usage::KindricHooks { guard: all.guard.filter(|_| !isolated), ..all }
}

/// Prepares `claude` for `name`: links the shared configuration again (a shared
/// directory may have appeared since `add`), cleans the environment, adds the args. With
/// `conversation_dir`, the directory a conversation starts in, the memory of its zone and the
/// plugins of the account's groups are added;
/// leave it out for a subcommand of Claude Code. With `theme`, the session draws with Claude
/// Code's theme `custom:<theme>`.
pub fn prepare(
    paths: &Paths,
    name: &str,
    mcp_config: Option<&Path>,
    user_args: &[OsString],
    conversation_dir: Option<&Path>,
    theme: Option<&str>,
) -> Result<Launch> {
    let dir = require_account(paths, name)?;
    crate::groups::take_back_empty_folders(paths);
    let claude = require_claude()?;
    let mut warnings = shared::link_shared(&paths.shared_root, &dir)?;
    let mut isolated = isolation::prepare_settings(paths, name)?;
    if let Some(settings) = &isolated {
        warnings.extend(settings.warnings.iter().cloned());
    }
    // The status line that writes down how much of its limits the account used.
    let isolated_file = isolated.as_ref().map(|settings| settings.file.as_path());
    let hooks = hooks_for(isolated.is_some(), usage::kindric_hooks());
    let mut settings = usage::settings_file(paths, name, isolated_file, usage::wrapper_command().as_deref(), &hooks, &mut warnings);
    if let Some(theme) = theme {
        apply_theme(paths, name, theme, isolated.as_mut(), &mut settings, &mut warnings);
    }
    if let Some(provider) = provider::read(&dir)? {
        apply_provider(paths, name, &provider, isolated.as_mut(), &mut settings)?;
    }
    if let Some(directory) = conversation_dir {
        apply_sandbox(paths, name, directory, &mut settings)?;
    }
    let memory = conversation_dir.map(|directory| injection::for_session(paths, name, directory)).unwrap_or_default();
    // Claude Code keeps only the last `--append-system-prompt-file`: a startup file of the memory
    // carries the rules of `global/` itself.
    let global_rules = conversation_dir.is_some() && !injection::gives_startup_file(&memory);
    let args = claude_args(paths, isolated.as_ref(), settings.as_deref(), mcp_config, global_rules);
    warnings.extend(memory.warnings);
    let (project_plugins, project_warnings) = conversation_dir.map(|directory| projects::plugin_args(paths, name, directory)).unwrap_or_default();
    warnings.extend(project_warnings);
    // Console: the user types in it.
    let mut command = Command::new(claude);
    for variable in STRIPPED_ENV {
        command.env_remove(variable);
    }
    command.env("CLAUDE_CONFIG_DIR", &dir).args(args).args(memory.args).args(project_plugins).args(user_args);
    Ok(Launch { command, warnings })
}

/// Prepares `codex` for the Codex account `name`: links what it shares with `~/.codex` again,
/// gives it kindric's hooks and messages server (see `codex::prepare_kindric`),
/// removes the keys of the shell, sets
/// `CODEX_HOME` to the account's directory. `user_args` go
/// to `codex` as they are (`login`, `resume`…).
pub fn prepare_codex(paths: &Paths, name: &str, user_args: &[OsString]) -> Result<Launch> {
    let dir = require_account(paths, name)?;
    crate::groups::take_back_empty_folders(paths);
    let codex = codex::require_codex()?;
    let mut warnings = match paths.codex_root() {
        Some(codex_root) => shared::link_entries(&codex_root, &dir, &shared::CODEX_SHARED_ENTRIES)?,
        None => Vec::new(),
    };
    warnings.extend(codex::prepare_kindric(paths, &codex, &dir, name, registry::is_isolated(paths, name)?));
    warnings.extend(agent_instructions(paths, name, Agent::Codex, user_args));
    warnings.extend(codex_project_servers(paths, name, &codex, &dir, user_args));
    warnings.extend(project_skill_links(paths, user_args));
    warnings.extend(global_agent_links(paths, name, Agent::Codex, user_args));
    // Console: the user types in it.
    let mut command = codex::command(&codex, &dir);
    command.args(codex_sandbox(paths, name, user_args)?).args(user_args);
    Ok(Launch { command, warnings })
}

/// Prepares `opencode` for the OpenCode account `name`: its folders, `kindric-shell`, its
/// configuration and links again (see `opencode::prepare`), then its XDG directories and a clean
/// environment. `user_args` go to `opencode` as they are (`auth login`, `run`…).
pub fn prepare_opencode(paths: &Paths, name: &str, user_args: &[OsString]) -> Result<Launch> {
    let dir = require_account(paths, name)?;
    crate::groups::take_back_empty_folders(paths);
    let program = opencode::require_opencode()?;
    let mut warnings = opencode::prepare(paths, &dir)?;
    warnings.extend(agent_instructions(paths, name, Agent::OpenCode, user_args));
    warnings.extend(project_skill_links(paths, user_args));
    warnings.extend(global_agent_links(paths, name, Agent::OpenCode, user_args));
    warnings.extend(opencode_project_servers(paths, user_args));
    opencode_sandbox_check(paths, name, user_args)?;
    // Console: the user types in it.
    let mut command = opencode::command(&program, &dir);
    command.args(user_args);
    Ok(Launch { command, warnings })
}

/// The instructions of the zone of the current directory, written for a session of `agent` that
/// `user_args` open. Only when every argument is an option: a subcommand (`login`, `resume`) opens
/// no new session, and a prompt is not told apart from one.
fn agent_instructions(paths: &Paths, name: &str, agent: Agent, user_args: &[OsString]) -> Vec<String> {
    match session_dir(user_args) {
        Some(Ok(directory)) => injection::write_for_agent(paths, name, agent, &directory),
        Some(Err(error)) => vec![format!("instructions not written: current directory: {error}")],
        None => Vec::new(),
    }
}

/// The MCP servers of the projects of the current directory, linked where Codex reads them, for a
/// session that `user_args` open, as in `agent_instructions`.
fn codex_project_servers(paths: &Paths, name: &str, codex: &Path, dir: &Path, user_args: &[OsString]) -> Vec<String> {
    let directory = match session_dir(user_args) {
        Some(Ok(directory)) => directory,
        Some(Err(error)) => return vec![format!("MCP servers of the projects not given to Codex: current directory: {error}")],
        None => return Vec::new(),
    };
    let (laid, mut warnings) = codex_project::links(paths, &directory);
    if laid {
        warnings.extend(codex::project_trust_warning(codex, dir, name, &directory));
    }
    warnings
}

/// The options that hold a session of the Codex account `name` in the sandbox of the project of the
/// current directory. Not for a session of the daemon (`--remote`), which holds it itself.
fn codex_sandbox(paths: &Paths, name: &str, user_args: &[OsString]) -> Result<Vec<OsString>> {
    if cfg!(windows) || user_args.iter().any(|arg| arg == "--remote") {
        return Ok(Vec::new());
    }
    let directory = std::env::current_dir().map_err(|error| Error(format!("current directory: {error}")))?;
    Ok(sandbox::for_session(paths, name, &directory)?.map(|sandbox| sandbox.codex_args()).unwrap_or_default())
}

/// The skills and agents of the projects of the current directory, linked where Codex and OpenCode read
/// them, for a session that `user_args` open.
fn project_skill_links(paths: &Paths, user_args: &[OsString]) -> Vec<String> {
    match session_dir(user_args) {
        Some(Ok(directory)) => [project_skills::links(paths, &directory), project_agents::links(paths, &directory)].concat(),
        Some(Err(error)) => vec![format!("skills and agents of the projects not given: current directory: {error}")],
        None => Vec::new(),
    }
}

/// The agents of all sessions, linked where the account `name` of `agent` reads its own, for a
/// session that `user_args` open: a project of the current directory gives its own in place of one
/// of the same name.
fn global_agent_links(paths: &Paths, name: &str, agent: Agent, user_args: &[OsString]) -> Vec<String> {
    match session_dir(user_args) {
        Some(Ok(directory)) => project_agents::global_links(paths, name, agent, &directory),
        Some(Err(error)) => vec![format!("agents of all sessions not given: current directory: {error}")],
        None => Vec::new(),
    }
}

/// The MCP servers of the projects of the current directory, linked where OpenCode reads them,
/// for a session that `user_args` open.
fn opencode_project_servers(paths: &Paths, user_args: &[OsString]) -> Vec<String> {
    match session_dir(user_args) {
        Some(Ok(directory)) => opencode_project::links(paths, &directory),
        Some(Err(error)) => vec![format!("MCP servers of the projects not given to OpenCode: current directory: {error}")],
        None => Vec::new(),
    }
}

/// Refuses a session of the OpenCode account `name` that the sandbox of the project of the current
/// directory would not hold. `run` opens one too; with `--standalone` it starts a server of its own,
/// which always has the plugin.
fn opencode_sandbox_check(paths: &Paths, name: &str, user_args: &[OsString]) -> Result<()> {
    let opens = session_dir(user_args).is_some() || user_args.iter().any(|arg| arg == "run");
    if !opens || user_args.iter().any(|arg| arg == "--standalone") {
        return Ok(());
    }
    let directory = std::env::current_dir().map_err(|error| Error(format!("current directory: {error}")))?;
    opencode_sandbox::check(paths, name, &directory)
}

/// The current directory, when every argument is an option: `codex` opens a session there.
fn session_dir(user_args: &[OsString]) -> Option<std::io::Result<PathBuf>> {
    if user_args.iter().any(|arg| !arg.to_string_lossy().starts_with('-')) {
        return None;
    }
    Some(std::env::current_dir())
}

/// The name of the program `command` starts, for its error messages.
fn program_name(command: &Command) -> String {
    Path::new(command.get_program()).file_name().map_or_else(|| "the program".into(), |name| name.to_string_lossy().into_owned())
}

/// Ctrl+C reaches every process attached to the console. While waiting for Claude Code,
/// kindric-accounts handles it by doing nothing, so only Claude Code reacts. A handler is
/// used rather than ignoring the signal, because ignoring it would be inherited.
#[cfg(windows)]
fn survive_ctrl_c() {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
    unsafe extern "system" fn handler(kind: u32) -> windows_sys::core::BOOL {
        windows_sys::core::BOOL::from(kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT)
    }
    // SAFETY: registers a handler that only reads its argument.
    unsafe {
        SetConsoleCtrlHandler(Some(handler), 1);
    }
}

/// Windows has no exec: starts Claude Code, Codex or OpenCode, waits, and returns its exit code.
#[cfg(windows)]
pub fn run_and_wait(mut command: Command) -> Result<i32> {
    survive_ctrl_c();
    let status = command.status().map_err(|error| crate::error::Error(format!("cannot start {}: {error}", program_name(&command))))?;
    Ok(status.code().unwrap_or(1))
}

/// Replaces this process with Claude Code, Codex or OpenCode; returns only if that failed.
#[cfg(unix)]
pub fn exec(mut command: Command) -> crate::error::Error {
    use std::os::unix::process::CommandExt;
    let error = command.exec();
    crate::error::Error(format!("cannot start {}: {error}", program_name(&command)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;
    use std::fs;

    #[test]
    fn settings_and_mcp_config_come_first_in_the_equals_form() {
        let root = test_dir::fresh("args");
        let paths = Paths::from_roots(root.join("c"), root.join("d"), root.clone());
        assert!(claude_args(&paths, None, None, None, true).is_empty());
        fs::create_dir_all(&paths.shared_root).unwrap();
        fs::write(paths.shared_root.join("settings.json"), "{}").unwrap();
        let args = claude_args(&paths, None, None, Some(Path::new("/x/work.json")), true);
        let settings = paths.shared_root.join("settings.json").into_os_string();
        assert_eq!(args, [OsString::from("--settings"), settings, OsString::from("--mcp-config=/x/work.json")]);
        // The account's own file, with the status line that follows its usage, comes instead.
        let own = claude_args(&paths, None, Some(Path::new("/x/own.json")), None, true);
        assert_eq!(own, [OsString::from("--settings"), OsString::from("/x/own.json")]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_isolated_account_gets_every_hook_but_the_guard() {
        let all = usage::KindricHooks {
            unread: Some("k unread".into()),
            away: Some("k away-hook".into()),
            wake: Some("k wait-message".into()),
            permission: Some("k permission-hook".into()),
            start: Some("k overview-start".into()),
            artifacts: Some("k artifact-check".into()),
            tasks: Some("k task-check".into()),
            question: Some("k question-check".into()),
            guard: Some("k guard-hook".into()),
            kindric_tools: true,
            manage: Some("k manage-start".into()),
        };
        let isolated = hooks_for(true, all.clone());
        assert_eq!(isolated, usage::KindricHooks { guard: None, ..all.clone() }, "the user's own rules stay out of a closed group");
        assert_eq!(hooks_for(false, all.clone()), all, "a shared account gets them all");
        assert_eq!(hooks_for(true, usage::KindricHooks::default()), usage::KindricHooks::default(), "none when kindric has none");
    }

    #[test]
    fn the_settings_of_an_isolated_account_replace_the_shared_ones() {
        let root = test_dir::fresh("isolated-args");
        let paths = Paths::from_roots(root.join("c"), root.join("d"), root.clone());
        fs::create_dir_all(&paths.shared_root).unwrap();
        fs::write(paths.shared_root.join("settings.json"), "{}").unwrap();
        let isolated = IsolatedSettings {
            file: PathBuf::from("/x/isolated.json"),
            global_rules: Some(PathBuf::from("/x/isolated.md")),
            warnings: Vec::new(),
        };
        let args = claude_args(&paths, Some(&isolated), None, None, true);
        assert_eq!(args, isolated.args(true));
        assert_eq!(claude_args(&paths, Some(&isolated), None, None, false), isolated.args(false));
        assert!(!args.contains(&paths.shared_root.join("settings.json").into_os_string()));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn claude_is_found_only_when_executable() {
        use std::os::unix::fs::PermissionsExt;
        let root = test_dir::fresh("find");
        let (empty, bin) = (root.join("empty"), root.join("bin"));
        fs::create_dir_all(&empty).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("claude"), "#!/bin/sh\n").unwrap();
        let path = std::env::join_paths([&empty, &bin]).unwrap();
        assert_eq!(find_claude_in(&path), None);
        fs::set_permissions(bin.join("claude"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_claude_in(&path), Some(bin.join("claude")));
        fs::remove_dir_all(root).unwrap();
    }

    fn theme_of(file: &Path) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&fs::read_to_string(file).unwrap()).unwrap()
    }

    #[test]
    fn a_themed_session_gets_a_copy_of_the_file_it_would_get() {
        let root = test_dir::fresh("theme-plain");
        let paths = Paths::from_roots(root.join("c"), root.join("d"), root.join("home"));
        fs::create_dir_all(&paths.shared_root).unwrap();
        fs::write(paths.shared_root.join("settings.json"), r#"{"model": "opus"}"#).unwrap();
        let mut warnings = Vec::new();
        // No file of its own: the shared settings are copied.
        let mut settings = None;
        apply_theme(&paths, "work", "kindric", None, &mut settings, &mut warnings);
        let file = settings.clone().unwrap();
        assert_eq!(file, theme::themed_settings_file(&paths, "work", "kindric"));
        assert_eq!(theme_of(&file), serde_json::json!({ "model": "opus", "theme": "custom:kindric" }));
        // Its own file (status line, hooks): that one is copied, and stays as it was.
        let own = paths.shared_settings_file("work");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, r#"{"statusLine": {"type": "command", "command": "k"}}"#).unwrap();
        let mut settings = Some(own.clone());
        apply_theme(&paths, "work", "kindric", None, &mut settings, &mut warnings);
        assert_eq!(settings.as_deref(), Some(file.as_path()));
        assert_eq!(theme_of(&file)["statusLine"]["command"], "k");
        assert_eq!(theme_of(&own), serde_json::json!({ "statusLine": { "type": "command", "command": "k" } }));
        assert!(warnings.is_empty(), "{warnings:?}");
        let args = claude_args(&paths, None, settings.as_deref(), None, true);
        assert_eq!(args, [OsString::from("--settings"), file.into_os_string()]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_isolated_session_keeps_its_rules_with_the_theme() {
        let root = test_dir::fresh("theme-isolated");
        let paths = Paths::from_roots(root.join("c"), root.join("d"), root.join("home"));
        let rules = paths.shared_settings_file("work");
        fs::create_dir_all(rules.parent().unwrap()).unwrap();
        fs::write(&rules, r#"{"permissions": {"deny": ["Read(/secret/**)"]}}"#).unwrap();
        let mut isolated = IsolatedSettings { file: rules.clone(), global_rules: None, warnings: Vec::new() };
        let mut settings = None;
        let mut warnings = Vec::new();
        apply_theme(&paths, "work", "kindric", Some(&mut isolated), &mut settings, &mut warnings);
        assert_eq!(isolated.file, theme::themed_settings_file(&paths, "work", "kindric"));
        let themed = theme_of(&isolated.file);
        assert_eq!(themed["permissions"]["deny"][0], "Read(/secret/**)");
        assert_eq!(themed["theme"], "custom:kindric");
        assert_eq!(settings, None);
        assert_eq!(claude_args(&paths, Some(&isolated), None, None, true)[1], isolated.file.clone().into_os_string());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_theme_that_cannot_be_given_leaves_the_usual_settings() {
        let root = test_dir::fresh("theme-failed");
        let paths = Paths::from_roots(root.join("c"), root.join("d"), root.join("home"));
        fs::create_dir_all(&paths.shared_root).unwrap();
        fs::write(paths.shared_root.join("settings.json"), "not json").unwrap();
        let mut settings = None;
        let mut warnings = Vec::new();
        apply_theme(&paths, "work", "kindric", None, &mut settings, &mut warnings);
        assert_eq!(settings, None);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("theme kindric not given to the session: "), "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }
}
