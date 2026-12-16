//! What Codex receives from the projects of `projects.rs`: the MCP servers of a zone, through a
//! link `<folder of the zone>/.codex/config.toml` to a file kindric writes in its own data. Codex
//! reads that file, adding up those from the root of the repository down to the session's folder,
//! only in a project the account trusts. The link stays out of git through `.git/info/exclude`.
//! Every Codex account working in the folder reads it: it is laid only when every one of them is
//! admitted by the zone, as the memory admits readers.
//!
//! The same file carries the sandbox of the project while it is on (see `sandbox`), whoever reads
//! it: it holds no secret. Codex reads nothing above the root of the repository, so a project whose
//! folder is above gets a second link, at that root, with the sandbox alone.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

use crate::agent::{self, Agent};
use crate::files;
use crate::memory::{Holder, Memory, Reader};
use crate::paths::Paths;
use crate::projects;
use crate::registry;
use crate::sandbox::{self, Sandbox};

/// In kindric's data: one `<zone>.toml` per zone given to Codex.
const BUILT_DIR: &str = "codex-projects";
/// In kindric's data: one `<zone>.toml` per sandboxed zone with a repository below its folder.
const SANDBOX_DIR: &str = "codex-sandbox";
const CODEX_DIR: &str = ".codex";
const CONFIG_FILE: &str = "config.toml";

/// Lays or takes back the links of the zones holding `directory`. Returns whether a link is in
/// place for one of them, and the warnings.
pub fn links(paths: &Paths, directory: &Path) -> (bool, Vec<String>) {
    let (Some(home), Some(data_dir)) = (paths.home(), paths.kindric_data_dir()) else {
        return (false, Vec::new());
    };
    let memory = match Memory::default_root_for(paths) {
        Ok(root) => Memory::at(root),
        Err(error) => return (false, vec![format!("MCP servers of the projects not given to Codex: {error}")]),
    };
    if !memory.exists() {
        return (false, Vec::new());
    }
    let (holders, mut warnings) = match memory.holders(directory, home) {
        Ok(found) => found,
        Err(error) => return (false, vec![format!("MCP servers of the projects not given to Codex: {error}")]),
    };
    let codex_accounts = match agent_accounts(paths, &[Agent::Codex]) {
        Ok(accounts) => accounts,
        Err(error) => return (false, vec![format!("MCP servers of the projects not given to Codex: {error}")]),
    };
    let taken = account_servers(paths, &codex_accounts);
    let built = data_dir.join(BUILT_DIR);
    let mut laid = false;
    for holder in &holders {
        let sandbox = sandbox_for_codex(paths, &memory, holder, &codex_accounts, &mut warnings);
        let servers = servers_for_codex(paths, holder, &codex_accounts, &taken, &mut warnings);
        // The sandbox first: what follows a table of TOML belongs to it.
        let text = [sandbox.map(|sandbox| sandbox.codex_config()), servers].into_iter().flatten().reduce(|text, more| text + &more);
        let built_file = built.join(format!("{}.toml", holder.zone));
        match place_link(&holder.folder, CODEX_DIR, CONFIG_FILE, &built_file, text.as_deref()) {
            Ok(Placed::Laid(problems)) => {
                laid = true;
                warnings.extend(problems);
            },
            Ok(Placed::Absent) => {},
            Ok(Placed::NotOurs(path)) => warnings.push(format!(
                "MCP servers and sandbox of the project {} not given to Codex: {} exists and was not written by kindric",
                holder.zone,
                path.display()
            )),
            Err(error) => warnings.push(format!("MCP servers and sandbox of the project {} not given to Codex: {error}", holder.zone)),
        }
    }
    if let Some(deepest) = holders.first() {
        let sandbox = sandbox_for_codex(paths, &memory, deepest, &codex_accounts, &mut Vec::new());
        laid |= sandbox_at_the_root(deepest, directory, &data_dir.join(SANDBOX_DIR), sandbox.as_ref(), &mut warnings);
    }
    (laid, warnings)
}

/// The sandbox of the zone of `holder`, when it is on and a Codex account would read it. Every one
/// of them reads the same file: the notes of the zone are writable only when it admits them all.
/// Windows: Codex's sandbox there is not checked yet.
fn sandbox_for_codex(
    paths: &Paths,
    memory: &Memory,
    holder: &Holder,
    codex_accounts: &[(String, bool)],
    warnings: &mut Vec<String>,
) -> Option<Sandbox> {
    if codex_accounts.is_empty() || cfg!(windows) {
        return None;
    }
    sandbox::of_zone(paths, memory, &holder.zone, refused(holder, codex_accounts).is_empty()).unwrap_or_else(|error| {
        warnings.push(format!("sandbox of the project {} not given to Codex: {error}", holder.zone));
        None
    })
}

/// Links `sandbox` at the root Codex reads from for a session in `directory` (its repository, else
/// the folder itself) when the folder of `holder` is above it; without a sandbox, takes the link
/// back. Returns whether it is in place.
fn sandbox_at_the_root(holder: &Holder, directory: &Path, built: &Path, sandbox: Option<&Sandbox>, warnings: &mut Vec<String>) -> bool {
    let root = git_root(directory).map_or_else(|| directory.to_path_buf(), |(root, _)| root);
    if holder.folder.starts_with(&root) {
        return false;
    }
    let text = sandbox.map(Sandbox::codex_config);
    let failed = |reason: String| format!("sandbox of the project {} not given to Codex: {reason}", holder.zone);
    match place_link(&root, CODEX_DIR, CONFIG_FILE, &built.join(format!("{}.toml", holder.zone)), text.as_deref()) {
        Ok(Placed::Laid(problems)) => {
            warnings.extend(problems);
            return true;
        },
        // Without a sandbox to give, the user's own file is nobody's problem.
        Ok(Placed::NotOurs(path)) if text.is_some() => warnings.push(failed(format!("{} exists and was not written by kindric", path.display()))),
        Ok(_) => {},
        Err(error) => warnings.push(failed(error.to_string())),
    }
    false
}

/// The accounts that run one of `agents`, each with whether it is in a closed group.
pub(crate) fn agent_accounts(paths: &Paths, agents: &[Agent]) -> crate::error::Result<Vec<(String, bool)>> {
    let closed = registry::list_isolated(paths)?;
    Ok(registry::list_accounts(paths)?
        .into_iter()
        .filter(|name| agent::read(&paths.account_dir(name)).is_ok_and(|agent| agents.contains(&agent)))
        .map(|name| {
            let is_closed = closed.contains(&name);
            (name, is_closed)
        })
        .collect())
}

/// The servers of the zone in Codex's format, or `None` when Codex must not get them: no server,
/// no Codex account, or a Codex account the zone does not admit.
fn servers_for_codex(
    paths: &Paths,
    holder: &Holder,
    codex_accounts: &[(String, bool)],
    taken: &Result<BTreeMap<String, String>, String>,
    warnings: &mut Vec<String>,
) -> Option<String> {
    if codex_accounts.is_empty() {
        return None;
    }
    let (mut servers, problems) = projects::zone_servers(paths, &holder.zone);
    warnings.extend(problems);
    if servers.is_empty() {
        return None;
    }
    let refused = refused(holder, codex_accounts);
    if !refused.is_empty() {
        warnings.push(format!(
            "MCP servers of the project {} not given to Codex: the Codex account {} would read them, and the zone is not for it",
            holder.zone,
            refused.join(", ")
        ));
        return None;
    }
    let taken = match taken {
        Ok(taken) => taken,
        Err(error) => {
            warnings.push(format!("MCP servers of the project {} not given to Codex: {error}", holder.zone));
            return None;
        },
    };
    servers.retain(|name, _| match taken.get(name) {
        Some(account) => {
            warnings.push(format!(
                "MCP server {name} of the project {} not given to Codex: the Codex account {account} has a server of that name, and Codex would mix the two, giving the account's keys to the project's server",
                holder.zone
            ));
            false
        },
        None => true,
    });
    let (text, problems) = toml_of(&servers);
    warnings.extend(problems.into_iter().map(|problem| format!("project {}: {problem}", holder.zone)));
    (!text.is_empty()).then_some(text)
}

/// The MCP servers the Codex `accounts` declare in their own `config.toml`, each with the first
/// account declaring it. Codex merges a project's server into the account's one of the same name
/// field by field: the account's token and headers would go to the project's address.
fn account_servers(paths: &Paths, accounts: &[(String, bool)]) -> Result<BTreeMap<String, String>, String> {
    let mut taken = BTreeMap::new();
    for (account, _) in accounts {
        let file = paths.account_dir(account).join(CONFIG_FILE);
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("cannot read which servers {} has: {error}", file.display())),
        };
        let config: toml::Table =
            toml::from_str(&text).map_err(|error| format!("cannot read which servers {} has: {}", file.display(), error.message()))?;
        let names = config.get("mcp_servers").and_then(toml::Value::as_table).map(|servers| servers.keys());
        for name in names.into_iter().flatten() {
            taken.entry(name.clone()).or_insert_with(|| account.clone());
        }
    }
    Ok(taken)
}

/// The accounts of `accounts` (name, in a closed group) the zone of `holder` does not admit: each
/// would read a link laid in its folder.
pub(crate) fn refused<'a>(holder: &Holder, accounts: &'a [(String, bool)]) -> Vec<&'a str> {
    accounts
        .iter()
        .filter(|(account, closed)| !Reader { account, closed: *closed }.admits(&holder.accounts))
        .map(|(account, _)| account.as_str())
        .collect()
}

/// Whether `<folder>/<dir_name>/<file_name>` is free, a link of kindric into `built`, or
/// something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Free,
    Ours,
    NotOurs,
}

pub(crate) fn spot(link: &Path, built_file: &Path) -> Spot {
    match fs::symlink_metadata(link) {
        Ok(_) if is_ours(link, built_file) => Spot::Ours,
        Ok(_) => Spot::NotOurs,
        Err(_) => Spot::Free,
    }
}

/// Where kindric links the servers of `zone` for Codex, and the file it writes them in.
pub(crate) fn codex_spot(paths: &Paths, folder: &Path, zone: &str) -> Option<(PathBuf, PathBuf)> {
    Some((folder.join(CODEX_DIR).join(CONFIG_FILE), paths.kindric_data_dir()?.join(BUILT_DIR).join(format!("{zone}.toml"))))
}

pub(crate) enum Placed {
    Laid(Vec<String>),
    Absent,
    NotOurs(PathBuf),
}

/// Writes `content` in `built_file` and links it from `<folder>/<dir_name>/<file_name>`, kept out
/// of git; without content, takes back kindric's link and the folder when it is left empty. A file
/// or link kindric did not lay is never touched.
pub(crate) fn place_link(folder: &Path, dir_name: &str, file_name: &str, built_file: &Path, content: Option<&str>) -> io::Result<Placed> {
    let placed = place(folder, dir_name, file_name, built_file, content, lay)?;
    if matches!(placed, Placed::Laid(_))
        && let Err(error) = exclude(folder, &format!("{dir_name}/{file_name}"))
    {
        return Ok(Placed::Laid(vec![format!("{} left visible to git: {error}", folder.join(dir_name).join(file_name).display())]));
    }
    Ok(placed)
}

/// `place_link` in a folder of kindric's own, an account's: no repository to keep it out of, and
/// one holding that folder (a home directory under git) is not told about it.
pub(crate) fn place_account_link(folder: &Path, dir_name: &str, file_name: &str, built_file: &Path, content: Option<&str>) -> io::Result<Placed> {
    place(folder, dir_name, file_name, built_file, content, lay)
}

/// `place_link`, laying with `lay_file`: a link, or a copy where links of files are refused.
fn place(
    folder: &Path,
    dir_name: &str,
    file_name: &str,
    built_file: &Path,
    content: Option<&str>,
    lay_file: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<Placed> {
    let built = built_file.parent().unwrap_or(built_file);
    let link = folder.join(dir_name).join(file_name);
    // Read before `built_file` is written again: a copy is kindric's while it equals it.
    let copy = match fs::symlink_metadata(&link) {
        Ok(_) if is_ours(&link, built_file) => Some(!is_link(&link)),
        Ok(_) => return Ok(Placed::NotOurs(link)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let Some(text) = content else {
        if copy.is_some() {
            fs::remove_file(&link)?;
            // Only when empty: whatever else is in it stays.
            let _ = fs::remove_dir(folder.join(dir_name));
        }
        return Ok(Placed::Absent);
    };
    files::create_private_dir(built)?;
    files::write_atomic(built_file, text)?;
    match copy {
        None => {
            fs::create_dir_all(folder.join(dir_name))?;
            lay_file(built_file, &link)?;
        },
        Some(true) => files::write_atomic(&link, text)?,
        Some(false) => {},
    }
    Ok(Placed::Laid(Vec::new()))
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
}

/// A link of kindric into the folder of `built_file`, or a copy of it that nobody changed.
pub(crate) fn is_ours(link: &Path, built_file: &Path) -> bool {
    if is_link(link) {
        let built = built_file.parent().unwrap_or(built_file);
        return fs::read_link(link).is_ok_and(|target| target.starts_with(built));
    }
    fs::read(link).is_ok_and(|bytes| fs::read(built_file).is_ok_and(|built| built == bytes))
}

#[cfg(unix)]
fn lay(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// A link needs developer mode or administrator rights; without them, a copy, as `shared.rs` does
/// for the accounts. kindric refreshes it at each launch while it is unchanged.
#[cfg(windows)]
fn lay(target: &Path, link: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(target, link).or_else(|_| copy_file(target, link))
}

#[cfg_attr(unix, allow(dead_code))]
fn copy_file(target: &Path, link: &Path) -> io::Result<()> {
    fs::copy(target, link).map(|_| ())
}

/// The root of the git repository holding `dir`, and its `.git` (a folder, or a file in a worktree).
pub(crate) fn git_root(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    dir.ancestors().map(|folder| (folder.to_path_buf(), folder.join(".git"))).find(|(_, dot_git)| dot_git.exists())
}

/// The folder git keeps `info/exclude` in: `.git`, or for a worktree the common folder its
/// `.git` file leads to. Read from the files, no git command.
pub(crate) fn common_git_dir(root: &Path, dot_git: &Path) -> io::Result<PathBuf> {
    if dot_git.is_dir() {
        return Ok(dot_git.to_path_buf());
    }
    let text = fs::read_to_string(dot_git)?;
    let pointed = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))
        .map(str::trim)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{} names no gitdir", dot_git.display())))?;
    let git_dir = root.join(pointed);
    match fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => Ok(git_dir.join(common.trim())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(git_dir),
        Err(error) => Err(error),
    }
}

/// Adds `relative`, a path under `folder` written with `/`, to `info/exclude` of the repository
/// holding `folder`, once. Outside a repository, nothing to do.
pub(crate) fn exclude(folder: &Path, relative: &str) -> io::Result<()> {
    let Some((root, dot_git)) = git_root(folder) else {
        return Ok(());
    };
    let below_root = folder.strip_prefix(&root).map_err(io::Error::other)?;
    let mut line = String::new();
    for component in below_root.components() {
        if let Component::Normal(name) = component {
            line.push('/');
            line.push_str(&name.to_string_lossy());
        }
    }
    line.push('/');
    line.push_str(relative);
    let file = common_git_dir(&root, &dot_git)?.join("info").join("exclude");
    let existing = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    if existing.lines().any(|known| known.trim() == line) {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
    files::write_atomic(&file, &format!("{existing}{separator}{line}\n"))
}

/// A text or a key of TOML. JSON writes a string with the escapes TOML reads the same way.
/// DEL, which JSON leaves as it is, is escaped too: TOML refuses it bare.
pub(crate) fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into()).replace('\u{7f}', "\\u007f")
}

fn key(name: &str) -> String {
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        name.to_string()
    } else {
        quoted(name)
    }
}

/// The `[mcp_servers.<name>]` tables of `servers`, written as Claude Code reads them in `.mcp.json`.
/// A server Codex cannot run, or with a value of the wrong kind, is left out with a warning; a
/// field Codex has no use for is left out too.
fn toml_of(servers: &Map<String, Value>) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut warnings = Vec::new();
    for (name, config) in servers {
        match server_toml(name, config) {
            Ok((table, ignored)) => {
                text.push_str(&table);
                warnings.extend(ignored.into_iter().map(|field| format!("field {field} of the MCP server {name} left out for Codex")));
            },
            Err(reason) => warnings.push(format!("MCP server {name} left out for Codex: {reason}")),
        }
    }
    (text, warnings)
}

/// Why a server kindric signed in to is not given: its sign-in reaches Claude Code only.
const SIGNED_IN: &str = "it needs the sign-in kindric keeps, which only Claude Code gets for now";

pub(crate) fn server_toml(name: &str, config: &Value) -> Result<(String, Vec<String>), String> {
    let config = config.as_object().ok_or("its settings are not an object")?;
    if let Some(kind) = config.get("type").and_then(Value::as_str).filter(|kind| !matches!(*kind, "stdio" | "http")) {
        return Err(format!("type {kind} is not one Codex runs"));
    }
    if config.contains_key("headersHelper") {
        return Err(SIGNED_IN.into());
    }
    let header = format!("[mcp_servers.{}]", key(name));
    let mut lines = vec![header.clone()];
    let mut tables = String::new();
    let mut ignored = Vec::new();
    for (field, value) in config {
        match field.as_str() {
            "type" => {},
            "command" | "url" => lines.push(format!("{field} = {}", quoted(text_of(field, value)?))),
            "args" => {
                let items = value.as_array().ok_or("args is not a list")?;
                let items: Result<Vec<String>, String> = items.iter().map(|item| text_of("args", item).map(quoted)).collect();
                lines.push(format!("args = [{}]", items?.join(", ")));
            },
            "env" | "headers" => {
                let entries = value.as_object().ok_or(format!("{field} is not an object"))?;
                let table = if field == "env" { "env" } else { "http_headers" };
                tables.push_str(&format!("\n[mcp_servers.{}.{table}]\n", key(name)));
                for (entry, item) in entries {
                    tables.push_str(&format!("{} = {}\n", key(entry), quoted(text_of(field, item)?)));
                }
            },
            _ => ignored.push(field.clone()),
        }
    }
    if lines.len() == 1 {
        return Err("it has neither a command nor a url".into());
    }
    Ok((format!("{}\n{tables}\n", lines.join("\n")), ignored))
}

fn text_of<'a>(field: &str, value: &'a Value) -> Result<&'a str, String> {
    value.as_str().ok_or(format!("{field} holds something other than text"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;
    use crate::projects::project_dir;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A configuration, a memory and a home under a fresh folder, with the Codex accounts given,
    /// and `~/repo` a repository (a `.git` folder) holding the zone `api` at `~/repo/api`.
    fn setup(label: &str, codex: &[&str]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("codex-project-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for account in codex {
            fs::create_dir_all(paths.account_dir(account)).unwrap();
            agent::write(&paths.account_dir(account), Agent::Codex).unwrap();
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        fs::create_dir_all(root.join("home/repo/.git/info")).unwrap();
        fs::create_dir_all(root.join("home/repo/api/src")).unwrap();
        zone(&root, "api", "directory: ~/repo/api");
        (root, paths)
    }

    fn zone(root: &Path, name: &str, header: &str) {
        write(&root.join("home/.kindric/memory/projets").join(name).join("claude.md"), &format!("---\n{header}\n---\n"));
    }

    fn servers(paths: &Paths, zone: &str, json: &str) {
        write(&project_dir(paths, zone).join(".mcp.json"), json);
    }

    fn link(root: &Path) -> PathBuf {
        root.join("home/repo/api/.codex/config.toml")
    }

    const ECHO: &str = r#"{"mcpServers": {"echo": {"command": "${CLAUDE_PLUGIN_ROOT}/echo", "args": ["-v"]}}}"#;

    #[test]
    fn a_stdio_server_becomes_a_table_with_its_env() {
        let servers: Map<String, Value> =
            serde_json::from_str(r#"{"db.local": {"command": "run \"it\"", "args": ["a", "b"], "env": {"KEY": "v"}, "cwd": "/x"}}"#).unwrap();
        let (text, warnings) = toml_of(&servers);
        assert_eq!(text, "[mcp_servers.\"db.local\"]\nargs = [\"a\", \"b\"]\ncommand = \"run \\\"it\\\"\"\n\n[mcp_servers.\"db.local\".env]\nKEY = \"v\"\n\n");
        assert_eq!(warnings, ["field cwd of the MCP server db.local left out for Codex"]);
    }

    #[test]
    fn a_server_kindric_signed_in_to_is_left_out() {
        let servers: Map<String, Value> = serde_json::from_str(r#"{"buffer": {"type": "http", "url": "https://a", "headersHelper": "k mcp-token buffer"}}"#).unwrap();
        let (text, warnings) = toml_of(&servers);
        assert_eq!(text, "");
        assert_eq!(warnings, [format!("MCP server buffer left out for Codex: {SIGNED_IN}")]);
    }

    #[test]
    fn an_http_server_keeps_its_headers_and_an_sse_one_is_left_out() {
        let servers: Map<String, Value> = serde_json::from_str(
            r#"{"docs": {"type": "http", "url": "https://a", "headers": {"Authorization": "Bearer t"}}, "old": {"type": "sse", "url": "https://b"}}"#,
        )
        .unwrap();
        let (text, warnings) = toml_of(&servers);
        assert_eq!(text, "[mcp_servers.docs]\nurl = \"https://a\"\n\n[mcp_servers.docs.http_headers]\nAuthorization = \"Bearer t\"\n\n");
        assert_eq!(warnings, ["MCP server old left out for Codex: type sse is not one Codex runs"]);
    }

    #[test]
    fn the_link_is_laid_in_the_folder_of_the_zone_and_excluded_once() {
        let (root, paths) = setup("laid", &["cx"]);
        servers(&paths, "api", ECHO);
        let (laid, warnings) = links(&paths, &root.join("home/repo/api/src"));
        assert!(laid);
        assert!(warnings.is_empty(), "{warnings:?}");
        let text = fs::read_to_string(link(&root)).unwrap();
        let project = project_dir(&paths, "api").to_string_lossy().into_owned();
        assert!(text.contains(&format!("command = {}", quoted(&format!("{project}/echo")))), "{text}");
        assert!(fs::symlink_metadata(link(&root)).unwrap().file_type().is_symlink());
        links(&paths, &root.join("home/repo/api"));
        assert_eq!(fs::read_to_string(root.join("home/repo/.git/info/exclude")).unwrap(), "/api/.codex/config.toml\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_worktree_excludes_in_the_common_folder() {
        let (root, paths) = setup("worktree", &["cx"]);
        servers(&paths, "tree", ECHO);
        let main_git = root.join("home/repo/.git");
        fs::create_dir_all(main_git.join("worktrees/wt")).unwrap();
        fs::write(main_git.join("worktrees/wt/commondir"), "../..\n").unwrap();
        fs::create_dir_all(root.join("home/wt")).unwrap();
        fs::write(root.join("home/wt/.git"), format!("gitdir: {}\n", main_git.join("worktrees/wt").display())).unwrap();
        zone(&root, "tree", "directory: ~/wt");
        let (laid, warnings) = links(&paths, &root.join("home/wt"));
        assert!(laid, "{warnings:?}");
        assert_eq!(fs::read_to_string(main_git.join("info/exclude")).unwrap(), "/.codex/config.toml\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_kindric_did_not_write_is_left_as_it_is() {
        let (root, paths) = setup("not-ours", &["cx"]);
        servers(&paths, "api", ECHO);
        write(&link(&root), "[mcp_servers.mine]\n");
        let (laid, warnings) = links(&paths, &root.join("home/repo/api"));
        assert!(!laid);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("was not written by kindric"), "{warnings:?}");
        assert_eq!(fs::read_to_string(link(&root)).unwrap(), "[mcp_servers.mine]\n");
        servers(&paths, "api", "{}");
        links(&paths, &root.join("home/repo/api"));
        assert!(link(&root).is_file(), "never taken back either");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_without_servers_takes_its_link_back() {
        let (root, paths) = setup("taken-back", &["cx"]);
        servers(&paths, "api", ECHO);
        links(&paths, &root.join("home/repo/api"));
        servers(&paths, "api", "{}");
        assert_eq!(links(&paths, &root.join("home/repo/api")), (false, Vec::new()));
        assert!(fs::symlink_metadata(link(&root)).is_err());
        assert!(!root.join("home/repo/api/.codex").exists(), "the empty folder kindric made goes too");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_codex_account_the_zone_does_not_admit_stops_the_link() {
        let (root, paths) = setup("closed", &["cx", "work"]);
        crate::groups::update(&paths, |groups| groups.remove(crate::groups::ALL, "work")?.create("job", true)?.add("job", "work")).unwrap();
        servers(&paths, "api", ECHO);
        let (laid, warnings) = links(&paths, &root.join("home/repo/api"));
        assert!(!laid);
        assert!(warnings[0].contains("the Codex account work would read them"), "{warnings:?}");
        assert!(fs::symlink_metadata(link(&root)).is_err());
        zone(&root, "api", "directory: ~/repo/api\naccounts: work, cx");
        assert!(links(&paths, &root.join("home/repo/api")).0, "a zone naming both");
        zone(&root, "api", "directory: ~/repo/api\naccounts: work");
        assert!(!links(&paths, &root.join("home/repo/api")).0, "cx would read a zone reserved to work");
        assert!(fs::symlink_metadata(link(&root)).is_err(), "the link laid before is taken back");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn where_a_link_is_refused_a_copy_is_laid_refreshed_and_taken_back_while_unchanged() {
        let root = test_dir::fresh("codex-copy");
        let (folder, built_file) = (root.join("zone"), root.join("built/zone.toml"));
        let link = folder.join(".codex/config.toml");
        let place_copy = |content| place(&folder, ".codex", "config.toml", &built_file, content, copy_file).unwrap();
        assert!(matches!(place_copy(Some("a = 1\n")), Placed::Laid(_)));
        assert!(!fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(spot(&link, &built_file), Spot::Ours);
        place_copy(Some("a = 2\n"));
        assert_eq!(fs::read_to_string(&link).unwrap(), "a = 2\n", "an unchanged copy is refreshed");
        assert!(matches!(place_copy(None), Placed::Absent));
        assert!(!folder.join(".codex").exists(), "an unchanged copy is taken back with its empty folder");

        place_copy(Some("a = 3\n"));
        fs::write(&link, "a = 3\nmine = true\n").unwrap();
        assert_eq!(spot(&link, &built_file), Spot::NotOurs);
        assert!(matches!(place_copy(Some("a = 4\n")), Placed::NotOurs(_)));
        assert!(matches!(place_copy(None), Placed::NotOurs(_)));
        assert_eq!(fs::read_to_string(&link).unwrap(), "a = 3\nmine = true\n", "a copy the user changed is never touched");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_server_named_as_one_of_a_codex_account_is_left_out_in_every_way_toml_writes_it() {
        let (root, paths) = setup("taken", &["cx", "work"]);
        servers(&paths, "api", r#"{"echo": {"command": "e"}, "docs": {"type": "http", "url": "https://d"}, "db": {"command": "b"}, "free": {"command": "f"}}"#);
        write(&paths.account_dir("cx").join("config.toml"), "model = \"m\"\nmcp_servers = { echo = { url = \"https://mine\", bearer_token_env_var = \"T\" } }\n");
        write(&paths.account_dir("work").join("config.toml"), "mcp_servers.docs.command = \"d\"\nmcp_servers = { db = { command = \"b\" } }\n");
        let (laid, warnings) = links(&paths, &root.join("home/repo/api"));
        assert!(!laid, "{warnings:?}");
        assert!(warnings[0].contains("cannot read which servers"), "a key defined twice is not TOML: {warnings:?}");

        write(&paths.account_dir("work").join("config.toml"), "mcp_servers.docs.command = \"d\"\n[mcp_servers.\"db\"]\ncommand = \"b\"\n");
        let (laid, warnings) = links(&paths, &root.join("home/repo/api"));
        assert!(laid, "{warnings:?}");
        let text = fs::read_to_string(link(&root)).unwrap();
        assert_eq!(text, "[mcp_servers.free]\ncommand = \"f\"\n\n");
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        for (server, account) in [("db", "work"), ("docs", "work"), ("echo", "cx")] {
            assert!(
                warnings.iter().any(|warning| warning.starts_with(&format!("MCP server {server} of the project api not given to Codex: the Codex account {account} has"))),
                "{server}: {warnings:?}"
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_account_config_codex_cannot_read_stops_the_servers_of_the_project() {
        let (root, paths) = setup("unreadable", &["cx"]);
        servers(&paths, "api", ECHO);
        links(&paths, &root.join("home/repo/api"));
        write(&paths.account_dir("cx").join("config.toml"), "[mcp_servers.echo\n");
        let (laid, warnings) = links(&paths, &root.join("home/repo/api"));
        assert!(!laid);
        assert!(warnings[0].starts_with("MCP servers of the project api not given to Codex: cannot read which servers"), "{warnings:?}");
        assert!(fs::symlink_metadata(link(&root)).is_err(), "the link laid before is taken back");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_sandbox_goes_before_the_servers_and_leaves_with_its_switch() {
        let (root, paths) = setup("sandbox", &["cx"]);
        servers(&paths, "api", ECHO);
        sandbox::set(&paths, "api", true).unwrap();
        let inside = root.join("home/repo/api/src");
        let (laid, warnings) = links(&paths, &inside);
        assert!(laid && warnings.is_empty(), "{warnings:?}");
        let config = |file: PathBuf| toml::from_str::<toml::Table>(&fs::read_to_string(file).unwrap()).unwrap();
        let read = config(link(&root));
        assert_eq!(read["sandbox_mode"].as_str(), Some("workspace-write"));
        assert!(read["mcp_servers"].get("echo").is_some());
        assert!(!root.join("home/repo/.codex").exists(), "the folder of the zone is in the repository: one link is enough");

        servers(&paths, "api", "{}");
        assert!(links(&paths, &inside).0, "the sandbox alone");
        assert!(config(link(&root)).get("mcp_servers").is_none());
        sandbox::set(&paths, "api", false).unwrap();
        assert_eq!(links(&paths, &inside), (false, Vec::new()));
        assert!(!root.join("home/repo/api/.codex").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_repository_below_the_folder_of_the_zone_gets_the_sandbox_alone() {
        let (root, paths) = setup("sandbox-above", &["cx"]);
        zone(&root, "all", "directory: ~/all");
        servers(&paths, "all", ECHO);
        let repository = root.join("home/all/game");
        fs::create_dir_all(repository.join(".git/info")).unwrap();
        fs::create_dir_all(repository.join("src")).unwrap();
        let link = repository.join(".codex/config.toml");
        links(&paths, &repository.join("src"));
        assert!(!repository.join(".codex").exists(), "nothing while the sandbox is off");

        sandbox::set(&paths, "all", true).unwrap();
        let (laid, warnings) = links(&paths, &repository.join("src"));
        assert!(laid && warnings.is_empty(), "{warnings:?}");
        let text = fs::read_to_string(&link).unwrap();
        assert!(text.contains("workspace-write") && !text.contains("mcp_servers"), "{text}");
        assert_eq!(fs::read_to_string(repository.join(".git/info/exclude")).unwrap(), "/.codex/config.toml\n");
        sandbox::set(&paths, "all", false).unwrap();
        links(&paths, &repository);
        assert!(!repository.join(".codex").exists());

        write(&link, "model = \"mine\"\n");
        assert!(links(&paths, &repository).1.is_empty(), "the user's file is not a problem while the sandbox is off");
        sandbox::set(&paths, "all", true).unwrap();
        let (_, warnings) = links(&paths, &repository);
        assert!(warnings[0].contains("was not written by kindric"), "{warnings:?}");
        assert_eq!(fs::read_to_string(&link).unwrap(), "model = \"mine\"\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_notes_of_a_zone_are_not_opened_to_an_account_it_does_not_admit() {
        let (root, paths) = setup("sandbox-notes", &["cx", "work"]);
        sandbox::set(&paths, "api", true).unwrap();
        let notes = root.join("home/.kindric/memory/projets/api").to_string_lossy().into_owned();
        links(&paths, &root.join("home/repo/api"));
        assert!(fs::read_to_string(link(&root)).unwrap().contains(&notes));
        zone(&root, "api", "directory: ~/repo/api\naccounts: work");
        links(&paths, &root.join("home/repo/api"));
        let text = fs::read_to_string(link(&root)).unwrap();
        assert!(text.contains("workspace-write") && !text.contains(&notes), "{text}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_without_a_codex_account() {
        let (root, paths) = setup("no-codex", &[]);
        servers(&paths, "api", ECHO);
        assert_eq!(links(&paths, &root.join("home/repo/api")), (false, Vec::new()));
        assert!(!root.join("home/repo/api/.codex").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
