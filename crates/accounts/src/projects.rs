//! What a project gives the sessions started in its folders: skills, MCP servers and mods, in
//! `projects/<zone>/` of the configuration, one folder per zone of kindric's memory. A session
//! receives the folder of its zone and those of the zones above it, as one plugin named
//! `project`, plus the mods one by one, then the global mods of `global/plugins/` that every
//! Claude Code session gets. Nothing here stops a session from starting: what goes wrong comes
//! back as a warning.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::added_servers;
use crate::files;
use crate::memory::{Memory, Reader};
use crate::paths::Paths;
use crate::registry;
use crate::shared;

/// The name a session sees: `project:<skill>`, `mcp__plugin_project_<server>__<tool>`.
pub const PLUGIN_NAME: &str = "project";
const SKILLS: &str = "skills";
pub(crate) const MODS: &str = "plugins";
/// In the configuration, beside `projects/`: what kindric gives every session.
const GLOBAL: &str = "global";
const MCP_FILE: &str = ".mcp.json";
const PLUGIN_ROOT: &str = "${CLAUDE_PLUGIN_ROOT}";
/// In kindric's data folder: the plugins put together for the sessions, by account and zone.
const BUILT_DIR: &str = "plugins-project";
/// The name a session sees for what every session gets: `global:<agent>`.
pub const GLOBAL_PLUGIN_NAME: &str = "global";
/// In kindric's data folder: the plugin `global` put together for the sessions, by account.
const BUILT_GLOBAL_DIR: &str = "plugins-global";
/// The agents of a project, or of every session: `<name>.md`, in Claude Code's format.
pub(crate) const AGENTS: &str = "agents";

/// The folder of what the project of `zone` gives.
pub fn project_dir(paths: &Paths, zone: &str) -> PathBuf {
    paths.projects_dir().join(zone)
}

/// The folder of the mods the project of `zone` gives, one folder each.
pub fn mods_dir(paths: &Paths, zone: &str) -> PathBuf {
    project_dir(paths, zone).join(MODS)
}

/// The folder of what kindric gives every session, whatever its folder and its account.
pub fn global_dir(paths: &Paths) -> PathBuf {
    paths.config_dir.join(GLOBAL)
}

/// The folder of the mods kindric gives every Claude Code session, whatever its folder and its
/// account, one folder each.
pub fn global_mods_dir(paths: &Paths) -> PathBuf {
    paths.config_dir.join(GLOBAL).join(MODS)
}

/// The folder of the agents kindric gives every Claude Code session, one `<name>.md` each.
pub fn global_agents_dir(paths: &Paths) -> PathBuf {
    paths.config_dir.join(GLOBAL).join(AGENTS)
}

/// The options that give a conversation of `account` in `directory` what its projects hold, the
/// plugin `project`, then the plugin `global` of the global agents and of the servers kindric added
/// to all sessions, then each mod of the projects and the global mods. A member of a closed group
/// gets only the projects whose zone names it, as for the memory; what is global goes to every
/// account. A global agent, server or mod with the name of a project's one is left out: the
/// project's is the one given.
pub fn plugin_args(paths: &Paths, account: &str, directory: &Path) -> (Vec<OsString>, Vec<String>) {
    let mut given = project_plugins(paths, account, directory);
    let global = global_plugin(paths, account, &given.agents, &given.servers, &mut given.warnings);
    let globals: Vec<PathBuf> =
        shared::skills_in(&global_mods_dir(paths)).into_iter().filter(|global| given.mods.iter().all(|taken| taken.file_name() != global.file_name())).collect();
    let args = given
        .built
        .into_iter()
        .chain(global)
        .chain(given.mods)
        .chain(globals)
        .flat_map(|dir| [OsString::from("--plugin-dir"), dir.into_os_string()])
        .collect();
    (args, given.warnings)
}

/// What the projects give a conversation: the plugin `project` put together, if it holds
/// anything, the names of its agents and servers, the mods, and what went wrong.
#[derive(Default)]
struct ProjectPlugins {
    built: Option<PathBuf>,
    agents: Vec<String>,
    servers: Vec<String>,
    mods: Vec<PathBuf>,
    warnings: Vec<String>,
}

fn project_plugins(paths: &Paths, account: &str, directory: &Path) -> ProjectPlugins {
    let (Some(home), Some(data_dir)) = (paths.home(), paths.kindric_data_dir()) else {
        return ProjectPlugins::default();
    };
    let memory = match Memory::default_root_for(paths) {
        Ok(root) => Memory::at(root),
        Err(error) => return ProjectPlugins { warnings: vec![format!("projects not loaded: {error}")], ..ProjectPlugins::default() },
    };
    if !memory.exists() {
        return ProjectPlugins::default();
    }
    let (sources, mut warnings) = sources_in(paths, &memory, home, account, directory);
    let Some((deepest, _)) = sources.first() else {
        return ProjectPlugins { warnings, ..ProjectPlugins::default() };
    };
    let target = data_dir.join(BUILT_DIR).join(account).join(deepest);
    let (mut agents, mut servers) = (Vec::new(), Vec::new());
    let built = match assemble(&sources, &target) {
        Ok(assembled) => {
            warnings.extend(assembled.warnings);
            agents = assembled.agents;
            servers = assembled.servers;
            assembled.holds.then_some(target)
        },
        Err(error) => {
            warnings.push(format!("plugin of the projects not loaded: {}: {error}", target.display()));
            None
        },
    };
    let (mods, problems) = mod_dirs(&sources);
    warnings.extend(problems);
    ProjectPlugins { built, agents, servers, mods, warnings }
}

/// Puts together the plugin `global` of `account` from the global agents and the servers kindric
/// added to all sessions, but those named in `taken_agents` and `taken_servers`, the projects' own;
/// none when nothing is left.
fn global_plugin(paths: &Paths, account: &str, taken_agents: &[String], taken_servers: &[String], warnings: &mut Vec<String>) -> Option<PathBuf> {
    let agents: Vec<PathBuf> = agents_in(&global_agents_dir(paths)).into_iter().filter(|agent| !taken_agents.contains(&agent_name(agent))).collect();
    let mut servers = added_servers::as_reviewed(None, &global_dir(paths), &added_servers::SignIns::system(), warnings);
    servers.retain(|name, _| !taken_servers.contains(name));
    if agents.is_empty() && servers.is_empty() {
        return None;
    }
    let target = paths.kindric_data_dir()?.join(BUILT_GLOBAL_DIR).join(account);
    let built = (|| {
        let building = start_plugin(&target, GLOBAL_PLUGIN_NAME)?;
        copy_agents(&building.join(AGENTS), &agents, warnings)?;
        write_servers(&building, &servers)?;
        finish_plugin(&building, &target)
    })();
    match built {
        Ok(()) => Some(target),
        Err(error) => {
            warnings.push(format!("agents and MCP servers of all sessions not loaded: {}: {error}", target.display()));
            None
        },
    }
}

/// Writes `servers` in the `.mcp.json` of the plugin being built in `building`; nothing when there
/// are none.
fn write_servers(building: &Path, servers: &Map<String, Value>) -> io::Result<()> {
    if servers.is_empty() {
        return Ok(());
    }
    let text = serde_json::to_string_pretty(&serde_json::json!({ "mcpServers": servers })).map_err(io::Error::other)?;
    files::write_atomic(&building.join(MCP_FILE), &format!("{text}\n"))
}

/// The agents directly in `dir`, `<name>.md`, sorted; none when it does not exist.
pub(crate) fn agents_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut agents: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    agents.sort();
    agents
}

/// The name a session knows an agent by: the `name:` of its header, or its file's name without
/// `.md`.
pub(crate) fn agent_name(agent: &Path) -> String {
    let stem = agent.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    match fs::read_to_string(agent) {
        Ok(text) => crate::project_agents::parse(&stem, &text).name,
        Err(_) => stem,
    }
}

/// Copies `agents` into `dir`: a copy, not a link, so that it reads the same on every system. An
/// agent that cannot be copied is left out with a warning, the others still come.
fn copy_agents(dir: &Path, agents: &[PathBuf], warnings: &mut Vec<String>) -> io::Result<()> {
    if agents.is_empty() {
        return Ok(());
    }
    files::create_private_dir(dir)?;
    for agent in agents {
        if let Some(name) = agent.file_name()
            && let Err(error) = fs::copy(agent, dir.join(name))
        {
            warnings.push(format!("agent {} left out: {error}", agent.display()));
        }
    }
    Ok(())
}

/// A fresh folder beside `target` holding the manifest of a plugin named `name`.
fn start_plugin(target: &Path, name: &str) -> io::Result<PathBuf> {
    let folder = target.file_name().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
    // The window starts several sessions at once in one process: the time tells them apart.
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_nanos()).unwrap_or_default();
    let thread = format!("{:?}", std::thread::current().id()).chars().filter(char::is_ascii_digit).collect::<String>();
    let building = target.with_file_name(format!(".{folder}.{}.{thread}.{nanos}.tmp", std::process::id()));
    remove_if_present(&building)?;
    let manifest = building.join(".claude-plugin");
    files::create_private_dir(&manifest)?;
    files::write_atomic(&manifest.join("plugin.json"), &format!("{}\n", serde_json::json!({ "name": name, "version": "0.0.0" })))?;
    Ok(building)
}

/// Puts the plugin built in `building` in the place of `target`.
fn finish_plugin(building: &Path, target: &Path) -> io::Result<()> {
    remove_if_present(target)?;
    fs::rename(building, target)
}

/// The projects `account` receives in `directory`: `(zone, folder of the project)`, the deepest
/// first, only those whose folder exists; and the zones that could not be read.
pub fn sources(paths: &Paths, account: &str, directory: &Path) -> (Vec<(String, PathBuf)>, Vec<String>) {
    let Some(home) = paths.home() else {
        return (Vec::new(), Vec::new());
    };
    match Memory::default_root_for(paths) {
        Ok(root) if Memory::at(root.clone()).exists() => sources_in(paths, &Memory::at(root), home, account, directory),
        Ok(_) => (Vec::new(), Vec::new()),
        Err(error) => (Vec::new(), vec![format!("projects not loaded: {error}")]),
    }
}

fn sources_in(paths: &Paths, memory: &Memory, home: &Path, account: &str, directory: &Path) -> (Vec<(String, PathBuf)>, Vec<String>) {
    let closed = registry::is_isolated(paths, account).unwrap_or(true);
    let (zones, mut warnings) = match memory.zones_holding(directory, home, Reader { account, closed }) {
        Ok(found) => found,
        Err(error) => return (Vec::new(), vec![format!("projects not loaded: {error}")]),
    };
    if closed {
        // The zones that cannot be read are not its business.
        warnings.clear();
    }
    let sources =
        zones.into_iter().map(|zone| (project_dir(paths, &zone), zone)).filter(|(dir, _)| dir.is_dir()).map(|(dir, zone)| (zone, dir)).collect();
    (sources, warnings)
}

/// What `assemble` put together: whether it holds anything, the names of its agents and servers,
/// and what was left out.
struct Assembled {
    holds: bool,
    agents: Vec<String>,
    servers: Vec<String>,
    warnings: Vec<String>,
}

/// Puts together in `target` the plugin `project` from `sources`, `(zone, folder)` the deepest
/// first: links to their skills, copies of their agents and their MCP servers in one `.mcp.json`,
/// the first of a name winning.
fn assemble(sources: &[(String, PathBuf)], target: &Path) -> io::Result<Assembled> {
    let building = start_plugin(target, PLUGIN_NAME)?;

    let skills: Vec<PathBuf> = sources.iter().flat_map(|(_, dir)| shared::skills_in(&dir.join(SKILLS))).collect();
    let mut warnings = shared::link_skills(&building.join(SKILLS), &skills)?;

    let (servers, problems) = merged_servers(sources);
    warnings.extend(problems);
    write_servers(&building, &servers)?;

    let mut agents: Vec<PathBuf> = Vec::new();
    for (zone, dir) in sources {
        for agent in agents_in(&dir.join(AGENTS)) {
            let name = agent_name(&agent);
            if agents.iter().any(|taken| agent_name(taken) == name) {
                warnings.push(format!("agent {name} of the project {zone} left out: another agent named {name} comes first ({})", agent.display()));
            } else {
                agents.push(agent);
            }
        }
    }
    copy_agents(&building.join(AGENTS), &agents, &mut warnings)?;

    finish_plugin(&building, target)?;
    let holds = !skills.is_empty() || !servers.is_empty() || !agents.is_empty();
    Ok(Assembled { holds, agents: agents.iter().map(|agent| agent_name(agent)).collect(), servers: servers.keys().cloned().collect(), warnings })
}

/// The MCP servers the zone `zone` alone gives Codex and OpenCode: its own, those kindric added
/// from the registry, then those of its plugins in order, `${CLAUDE_PLUGIN_ROOT}` read as the
/// folder of the project or of the plugin; the first of a name wins. And what could not be read.
pub fn zone_servers(paths: &Paths, zone: &str) -> (Map<String, Value>, Vec<String>) {
    let (mut merged, mut warnings) = merged_servers(&[(zone.to_string(), project_dir(paths, zone))]);
    let place = format!("of the project {zone}");
    for plugin in zone_plugins(paths, zone) {
        add_plugin_servers(&mut merged, &plugin, &place, &mut warnings);
    }
    (merged, warnings)
}

/// The MCP servers of all sessions for Codex and OpenCode: those kindric added from the registry
/// that answer as reviewed, then those of the plugins of all sessions in their order,
/// `${CLAUDE_PLUGIN_ROOT}` read as the plugin's folder, the first of a name winning; and what could
/// not be read or was held back.
pub fn global_servers(paths: &Paths) -> (Map<String, Value>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut merged = added_servers::as_reviewed(None, &global_dir(paths), &added_servers::SignIns::system(), &mut warnings);
    for plugin in shared::skills_in(&global_mods_dir(paths)) {
        add_plugin_servers(&mut merged, &plugin, "of all sessions", &mut warnings);
    }
    (merged, warnings)
}

/// The MCP servers the plugins of all sessions give, without those kindric added.
pub(crate) fn global_plugin_servers(paths: &Paths) -> Map<String, Value> {
    let mut merged = Map::new();
    for plugin in shared::skills_in(&global_mods_dir(paths)) {
        add_plugin_servers(&mut merged, &plugin, "of all sessions", &mut Vec::new());
    }
    merged
}

/// Adds to `merged` the servers of the plugin in `plugin` whose name it does not hold yet.
fn add_plugin_servers(merged: &mut Map<String, Value>, plugin: &Path, place: &str, warnings: &mut Vec<String>) {
    let root = plugin.to_string_lossy().into_owned();
    for (name, config) in plugin_servers(plugin, place, warnings) {
        if merged.contains_key(&name) {
            warnings.push(format!("MCP server {name} of the plugin {} {place} left out: one of that name comes before it", folder_name(plugin)));
        } else {
            merged.insert(name, with_root(&config, &root));
        }
    }
}

/// The plugins of the project `zone`, `plugins/<plugin>/`, sorted.
pub(crate) fn zone_plugins(paths: &Paths, zone: &str) -> Vec<PathBuf> {
    shared::skills_in(&mods_dir(paths, zone))
}

/// The skills the project `zone` gives Codex and OpenCode: its own, then those of its plugins in
/// order, the first of a folder name winning; and those left out.
pub(crate) fn zone_skills(paths: &Paths, zone: &str) -> (Vec<PathBuf>, Vec<String>) {
    let own = shared::skills_in(&project_dir(paths, zone).join(SKILLS));
    let plugins = zone_plugins(paths, zone).into_iter().map(|plugin| (shared::skills_in(&plugin.join(SKILLS)), plugin)).collect();
    first_of_each_name(&format!("of the project {zone}"), "skill", own, plugins, folder_name)
}

/// The agents the project `zone` gives Codex and OpenCode: its own, then those of its plugins in
/// order, the first of a name winning; and those left out.
pub(crate) fn zone_agents(paths: &Paths, zone: &str) -> (Vec<PathBuf>, Vec<String>) {
    let own = agents_in(&project_dir(paths, zone).join(AGENTS));
    let plugins = zone_plugins(paths, zone).into_iter().map(|plugin| (agents_in(&plugin.join(AGENTS)), plugin)).collect();
    first_of_each_name(&format!("of the project {zone}"), "agent", own, plugins, agent_name)
}

/// The skills the plugins of all sessions give Codex and OpenCode, in the order of the plugins, the
/// first of a folder name winning; and those left out.
pub(crate) fn global_skills(paths: &Paths) -> (Vec<PathBuf>, Vec<String>) {
    let plugins = shared::skills_in(&global_mods_dir(paths)).into_iter().map(|plugin| (shared::skills_in(&plugin.join(SKILLS)), plugin)).collect();
    first_of_each_name("of all sessions", "skill", Vec::new(), plugins, folder_name)
}

/// The agents of all sessions for Codex and OpenCode: those of `global/agents/`, then those of the
/// plugins of all sessions, the first of a name winning; and those left out.
pub(crate) fn global_agents(paths: &Paths) -> (Vec<PathBuf>, Vec<String>) {
    let own = agents_in(&global_agents_dir(paths));
    let plugins = shared::skills_in(&global_mods_dir(paths)).into_iter().map(|plugin| (agents_in(&plugin.join(AGENTS)), plugin)).collect();
    first_of_each_name("of all sessions", "agent", own, plugins, agent_name)
}

/// `own`, then the items of each plugin, the first of a name winning, with a warning for each one
/// left out; `place` says where they come from (`of the project <zone>`, `of all sessions`).
fn first_of_each_name(place: &str, kind: &str, own: Vec<PathBuf>, plugins: Vec<(Vec<PathBuf>, PathBuf)>, name_of: impl Fn(&Path) -> String) -> (Vec<PathBuf>, Vec<String>) {
    let mut kept: Vec<(String, PathBuf)> = Vec::new();
    let mut warnings = Vec::new();
    let all = own.into_iter().map(|item| (item, None)).chain(plugins.into_iter().flat_map(|(items, plugin)| items.into_iter().map(move |item| (item, Some(plugin.clone())))));
    for (item, plugin) in all {
        let name = name_of(&item);
        if kept.iter().any(|(taken, _)| *taken == name) {
            let whose = plugin.map_or_else(String::new, |plugin| format!(" of the plugin {}", folder_name(&plugin)));
            warnings.push(format!("{kind} {name}{whose} {place} left out for Codex and OpenCode: one of that name comes before it"));
        } else {
            kept.push((name, item));
        }
    }
    (kept.into_iter().map(|(_, item)| item).collect(), warnings)
}

fn folder_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The MCP servers the plugin in `plugin` declares, as Claude Code reads them: its `.mcp.json`,
/// then the `mcpServers` of its manifest, given there or as the paths of files in the plugin.
fn plugin_servers(plugin: &Path, place: &str, warnings: &mut Vec<String>) -> Map<String, Value> {
    let mut servers = Map::new();
    let mut take = |value: &Value| {
        if let Some(found) = value.get("mcpServers").unwrap_or(value).as_object() {
            for (name, config) in found.iter().filter(|(_, config)| config.is_object()) {
                servers.entry(name.clone()).or_insert_with(|| config.clone());
            }
        }
    };
    let mut read = |file: &Path| -> Option<Value> {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                warnings.push(format!("MCP servers of the plugin {} {place} left out: {}: {error}", folder_name(plugin), file.display()));
                return None;
            },
        };
        serde_json::from_str(&text)
            .map_err(|error| warnings.push(format!("MCP servers of the plugin {} {place} left out: {}: {error}", folder_name(plugin), file.display())))
            .ok()
    };
    let mut files = vec![plugin.join(MCP_FILE)];
    let mut inline = Vec::new();
    if let Some(declared) = read(&plugin.join(".claude-plugin").join("plugin.json")).and_then(|manifest| manifest.get("mcpServers").cloned()) {
        let paths: Vec<&str> = match &declared {
            Value::String(path) => vec![path.as_str()],
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        // A path that leaves the plugin is not read.
        files.extend(paths.into_iter().map(Path::new).filter(|path| path.components().all(|part| matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir))).map(|path| plugin.join(path)));
        if declared.is_object() {
            inline.push(declared);
        }
    }
    for file in files {
        if let Some(value) = read(&file) {
            take(&value);
        }
    }
    inline.iter().for_each(&mut take);
    servers
}

/// The servers of the `.mcp.json` of `sources`, then those kindric added from the registry
/// (`.kindric-mcp.json`), `${CLAUDE_PLUGIN_ROOT}` read as the folder of the project that has
/// them. A file that cannot be read leaves its servers out.
fn merged_servers(sources: &[(String, PathBuf)]) -> (Map<String, Value>, Vec<String>) {
    let mut merged = Map::new();
    let mut warnings = Vec::new();
    let sign_ins = added_servers::SignIns::system();
    for (zone, dir) in sources {
        let root = dir.to_string_lossy();
        let own = servers_in(zone, dir, MCP_FILE, &mut warnings);
        let added = added_servers::as_reviewed(Some(zone), dir, &sign_ins, &mut warnings);
        for (name, config) in own.into_iter().chain(added) {
            if merged.contains_key(&name) {
                warnings.push(format!("MCP server {name} of the project {zone} left out: a deeper project or its .mcp.json has one of that name"));
            } else {
                merged.insert(name, with_root(&config, &root));
            }
        }
    }
    (merged, warnings)
}

/// The servers of the project `zone`'s own `.mcp.json`, without those kindric added.
pub(crate) fn own_servers(paths: &Paths, zone: &str) -> Map<String, Value> {
    servers_in(zone, &project_dir(paths, zone), MCP_FILE, &mut Vec::new())
}

/// The servers of `file` in `dir`: `.mcp.json` holds `{"mcpServers": {...}}` or the servers at the
/// top, as Claude Code takes both; `.kindric-mcp.json` holds them in `servers`.
fn servers_in(zone: &str, dir: &Path, file: &str, warnings: &mut Vec<String>) -> Map<String, Value> {
    let text = match fs::read_to_string(dir.join(file)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Map::new(),
        Err(error) => {
            warnings.push(format!("MCP servers of the project {zone} left out: {file}: {error}"));
            return Map::new();
        },
    };
    let parsed: Value = match serde_json::from_str(&text) {
        Ok(parsed) => parsed,
        Err(error) => {
            warnings.push(format!("MCP servers of the project {zone} left out: {file}: {error}"));
            return Map::new();
        },
    };
    let servers = if file == MCP_FILE { parsed.get("mcpServers").or(Some(&parsed)) } else { parsed.get("servers") };
    match servers.and_then(Value::as_object) {
        Some(servers) => servers.clone(),
        None => {
            warnings.push(format!("MCP servers of the project {zone} left out: {file} holds no servers"));
            Map::new()
        },
    }
}

/// `value` with `${CLAUDE_PLUGIN_ROOT}` replaced by `root` in every text it holds.
fn with_root(value: &Value, root: &str) -> Value {
    match value {
        Value::String(text) => Value::String(text.replace(PLUGIN_ROOT, root)),
        Value::Array(items) => Value::Array(items.iter().map(|item| with_root(item, root)).collect()),
        Value::Object(entries) => Value::Object(entries.iter().map(|(key, item)| (key.clone(), with_root(item, root))).collect()),
        other => other.clone(),
    }
}

/// The mods of `sources`, `plugins/<mod>/`, the first of a folder name winning.
fn mod_dirs(sources: &[(String, PathBuf)]) -> (Vec<PathBuf>, Vec<String>) {
    let mut mods: Vec<PathBuf> = Vec::new();
    let mut warnings = Vec::new();
    for (zone, dir) in sources {
        for candidate in shared::skills_in(&dir.join(MODS)) {
            let name = candidate.file_name();
            if mods.iter().any(|taken| taken.file_name() == name) {
                warnings.push(format!("mod {} of the project {zone} left out: a deeper project has one of that name", candidate.display()));
            } else {
                mods.push(candidate);
            }
        }
    }
    (mods, warnings)
}

fn remove_if_present(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A configuration and a memory under a fresh folder, home inside it, with the accounts given.
    fn setup(label: &str, accounts: &[&str]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("projects-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for account in accounts {
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        (root, paths)
    }

    fn zone(root: &Path, name: &str, header: &str) {
        write(&root.join("home/.kindric/memory/projets").join(name).join("claude.md"), &format!("---\n{header}\n---\n"));
    }

    fn skill(paths: &Paths, zone: &str, name: &str) {
        write(&project_dir(paths, zone).join("skills").join(name).join("SKILL.md"), &format!("---\nname: {name}\ndescription: {zone}\n---\n"));
    }

    fn built(paths: &Paths, account: &str, zone: &str) -> PathBuf {
        paths.kindric_data_dir().unwrap().join(BUILT_DIR).join(account).join(zone)
    }

    #[test]
    fn a_session_gets_its_project_and_those_above_as_one_plugin_the_deepest_first() {
        let (root, paths) = setup("nested", &["me"]);
        zone(&root, "roblox", "directory: ~/Roblox");
        zone(&root, "game", "directory: ~/Roblox/game");
        skill(&paths, "roblox", "luau");
        skill(&paths, "roblox", "shared");
        skill(&paths, "game", "shared");
        write(&project_dir(&paths, "roblox").join(".mcp.json"), r#"{"mcpServers": {"studio": {"command": "${CLAUDE_PLUGIN_ROOT}/bin/studio", "args": ["--root", "${CLAUDE_PLUGIN_ROOT}"]}, "docs": {"type": "http", "url": "https://a"}}}"#);
        write(&project_dir(&paths, "game").join(".mcp.json"), r#"{"docs": {"type": "http", "url": "https://b"}}"#);
        fs::create_dir_all(project_dir(&paths, "roblox").join("plugins").join("theme")).unwrap();
        fs::create_dir_all(project_dir(&paths, "game").join("plugins").join("theme")).unwrap();
        fs::create_dir_all(project_dir(&paths, "game").join("plugins").join("tools")).unwrap();

        let (args, warnings) = plugin_args(&paths, "me", &root.join("home/Roblox/game/src"));

        let plugin = built(&paths, "me", "game");
        let expected: Vec<OsString> = vec![
            "--plugin-dir".into(),
            plugin.clone().into_os_string(),
            "--plugin-dir".into(),
            project_dir(&paths, "game").join("plugins").join("theme").into_os_string(),
            "--plugin-dir".into(),
            project_dir(&paths, "game").join("plugins").join("tools").into_os_string(),
        ];
        assert_eq!(args, expected);
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings.iter().any(|warning| warning.contains("another skill named shared")));
        assert!(warnings.iter().any(|warning| warning.starts_with("MCP server docs of the project roblox left out")));
        assert!(warnings.iter().any(|warning| warning.starts_with("mod ") && warning.contains("project roblox")));
        let manifest: Value = serde_json::from_str(&fs::read_to_string(plugin.join(".claude-plugin/plugin.json")).unwrap()).unwrap();
        assert_eq!(manifest["name"], "project");
        assert_eq!(fs::canonicalize(plugin.join("skills/shared")).unwrap(), fs::canonicalize(project_dir(&paths, "game").join("skills/shared")).unwrap());
        assert!(plugin.join("skills/luau/SKILL.md").is_file());
        let servers: Value = serde_json::from_str(&fs::read_to_string(plugin.join(".mcp.json")).unwrap()).unwrap();
        let roblox = project_dir(&paths, "roblox").to_string_lossy().into_owned();
        assert_eq!(servers["mcpServers"]["studio"]["command"], format!("{roblox}/bin/studio"));
        assert_eq!(servers["mcpServers"]["studio"]["args"][1], roblox);
        assert_eq!(servers["mcpServers"]["docs"]["url"], "https://b", "the deeper project wins");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_broken_mcp_file_is_a_warning_and_the_skills_still_come() {
        let (root, paths) = setup("broken", &["me"]);
        zone(&root, "api", "directory: ~/api");
        skill(&paths, "api", "rust");
        write(&project_dir(&paths, "api").join(".mcp.json"), "{broken");
        let (args, warnings) = plugin_args(&paths, "me", &root.join("home/api"));
        assert_eq!(args.len(), 2);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("MCP servers of the project api left out: .mcp.json: "));
        assert!(!built(&paths, "me", "api").join(".mcp.json").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_without_a_project_folder_or_with_an_empty_one() {
        let (root, paths) = setup("empty", &["me"]);
        zone(&root, "api", "directory: ~/api");
        assert_eq!(plugin_args(&paths, "me", &root.join("home/api")), (Vec::new(), Vec::new()), "no folder");
        fs::create_dir_all(project_dir(&paths, "api")).unwrap();
        assert_eq!(plugin_args(&paths, "me", &root.join("home/api")), (Vec::new(), Vec::new()), "an empty folder");
        assert_eq!(plugin_args(&paths, "me", &root.join("home/elsewhere")), (Vec::new(), Vec::new()), "outside every zone");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_closed_group_gets_only_the_projects_whose_zone_names_it() {
        let (root, paths) = setup("closed", &["pro", "me"]);
        crate::groups::update(&paths, |groups| groups.remove(crate::groups::ALL, "pro")?.create("work", true)?.add("work", "pro")).unwrap();
        zone(&root, "home", "directory: ~");
        zone(&root, "work", "directory: ~/Pro\naccounts: pro");
        skill(&paths, "home", "personal");
        skill(&paths, "work", "job");
        let (args, _) = plugin_args(&paths, "pro", &root.join("home/Pro"));
        assert_eq!(args, vec![OsString::from("--plugin-dir"), built(&paths, "pro", "work").into_os_string()]);
        assert!(built(&paths, "pro", "work").join("skills/job").exists());
        assert!(!built(&paths, "pro", "work").join("skills/personal").exists(), "the zone above names nobody");
        assert!(plugin_args(&paths, "pro", &root.join("home/Dev")).0.is_empty());
        let (args, _) = plugin_args(&paths, "me", &root.join("home/Pro"));
        assert_eq!(args, vec![OsString::from("--plugin-dir"), built(&paths, "me", "home").into_os_string()], "another account: the zone above");
        fs::remove_dir_all(root).unwrap();
    }

    fn agent(dir: &Path, name: &str, description: &str) {
        write(&dir.join("agents").join(format!("{name}.md")), &format!("---\nname: {name}\ndescription: {description}\n---\nDo it.\n"));
    }

    /// A server installed by kindric that needs no network to be given: its program is there.
    fn installed_server(program: &Path, name: &str) -> Value {
        serde_json::json!({ "type": "stdio", "command": program.to_string_lossy(), "args": [name] })
    }

    fn registry_origin(registry: &str) -> added_servers::Origin {
        added_servers::Origin { registry: registry.into(), version: "1.0.0".into(), account: "me".into(), reviewed_at: 1, answer: "f".into(), listed: String::new(), changed: None }
    }

    fn server_names(file: &Path) -> Vec<String> {
        let given: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let mut names: Vec<String> = given["mcpServers"].as_object().unwrap().keys().cloned().collect();
        names.sort();
        names
    }

    #[test]
    fn the_servers_added_to_all_sessions_go_to_claude_in_the_plugin_global_and_to_codex_and_opencode_a_project_keeping_its_names() {
        let (root, paths) = setup("global-added", &["me"]);
        zone(&root, "game", "directory: ~/game");
        let program = root.join("bin").join("server");
        write(&program, "#!run");
        write(&global_mods_dir(&paths).join("tools").join(MCP_FILE), r#"{"lint": {"command": "lint"}}"#);
        let refused = added_servers::add(&paths, None, "lint", installed_server(&program, "lint"), registry_origin("ai.example/lint")).unwrap_err();
        assert!(refused.to_string().contains("a plugin of all sessions already has a server lint"), "{refused}");
        added_servers::add(&paths, None, "weather", installed_server(&program, "weather"), registry_origin("ai.example/weather")).unwrap();
        added_servers::add(&paths, None, "notes", installed_server(&program, "notes"), registry_origin("ai.example/notes")).unwrap();
        assert!(global_dir(&paths).join(added_servers::FILE).is_file());
        let listed: Vec<(Option<String>, String)> = added_servers::all(&paths).unwrap().into_iter().map(|added| (added.zone, added.name)).collect();
        assert_eq!(listed, [(None, "notes".to_string()), (None, "weather".to_string())], "the page lists them under all sessions");
        write(&project_dir(&paths, "game").join(MCP_FILE), r#"{"notes": {"command": "my-notes"}}"#);

        let (servers, warnings) = global_servers(&paths);
        let mut names: Vec<&String> = servers.keys().collect();
        names.sort();
        assert_eq!(names, ["lint", "notes", "weather"], "Codex and OpenCode get them with the plugins' own: {warnings:?}");
        assert_eq!(servers["weather"], installed_server(&program, "weather"));

        let global_plugin = paths.kindric_data_dir().unwrap().join(BUILT_GLOBAL_DIR).join("me");
        let (args, warnings) = plugin_args(&paths, "me", &root.join("home/game"));
        assert!(args.contains(&global_plugin.clone().into_os_string()), "{args:?} {warnings:?}");
        assert_eq!(server_names(&global_plugin.join(MCP_FILE)), ["weather"], "the project's notes is the one given");
        assert!(!global_plugin.join(AGENTS).exists(), "no agent of all sessions");
        plugin_args(&paths, "me", &root.join("home/elsewhere"));
        assert_eq!(server_names(&global_plugin.join(MCP_FILE)), ["notes", "weather"], "no project to win there");

        added_servers::remove(&paths, None, "weather").unwrap();
        added_servers::remove(&paths, None, "notes").unwrap();
        assert!(!global_dir(&paths).join(added_servers::FILE).exists());
        let (args, _) = plugin_args(&paths, "me", &root.join("home/elsewhere"));
        assert!(!args.contains(&global_plugin.into_os_string()), "nothing left, no plugin global");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_agents_of_the_projects_come_in_the_plugin_project_the_deepest_winning_and_the_global_ones_after() {
        let (root, paths) = setup("agents", &["me"]);
        zone(&root, "roblox", "directory: ~/Roblox");
        zone(&root, "game", "directory: ~/Roblox/game");
        agent(&project_dir(&paths, "roblox"), "tester", "roblox");
        agent(&project_dir(&paths, "roblox"), "builder", "roblox");
        agent(&project_dir(&paths, "game"), "tester", "game");
        write(&project_dir(&paths, "game").join("agents").join("notes.txt"), "not an agent");
        let global = global_agents_dir(&paths);
        assert_eq!(global, paths.config_dir.join("global").join("agents"));
        agent(&paths.config_dir.join("global"), "reviewer", "global");
        agent(&paths.config_dir.join("global"), "builder", "global");

        let (args, warnings) = plugin_args(&paths, "me", &root.join("home/Roblox/game/src"));

        let plugin = built(&paths, "me", "game");
        let global_plugin = paths.kindric_data_dir().unwrap().join(BUILT_GLOBAL_DIR).join("me");
        assert_eq!(args, vec![OsString::from("--plugin-dir"), plugin.clone().into_os_string(), "--plugin-dir".into(), global_plugin.clone().into_os_string()]);
        assert_eq!(fs::read_to_string(plugin.join("agents/tester.md")).unwrap(), "---\nname: tester\ndescription: game\n---\nDo it.\n", "the deeper project wins");
        assert!(plugin.join("agents/builder.md").is_file());
        assert!(!plugin.join("agents/notes.txt").exists(), "only .md files are agents");
        assert!(warnings.iter().any(|warning| warning.starts_with("agent tester of the project roblox left out: another agent named tester comes first")), "{warnings:?}");
        let manifest: Value = serde_json::from_str(&fs::read_to_string(global_plugin.join(".claude-plugin/plugin.json")).unwrap()).unwrap();
        assert_eq!(manifest["name"], "global");
        assert!(global_plugin.join("agents/reviewer.md").is_file());
        assert!(!global_plugin.join("agents/builder.md").exists(), "a project's agent of the same name wins");

        let (elsewhere, warnings) = plugin_args(&paths, "me", &root.join("home/elsewhere"));
        assert_eq!(elsewhere, vec![OsString::from("--plugin-dir"), global_plugin.clone().into_os_string()], "outside every project");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(global_plugin.join("agents/builder.md").is_file(), "no project to win there");

        fs::remove_dir_all(&global).unwrap();
        assert!(plugin_args(&paths, "me", &root.join("home/elsewhere")).0.is_empty(), "no global agent, no plugin global");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_agent_is_known_by_the_name_of_its_header_and_two_of_one_name_give_one() {
        let (root, paths) = setup("agent-names", &["me"]);
        zone(&root, "api", "directory: ~/api");
        write(&project_dir(&paths, "api").join("agents/a.md"), "---\nname: tester\ndescription: first\n---\n");
        write(&project_dir(&paths, "api").join("agents/b.md"), "---\nname: tester\ndescription: second\n---\n");
        write(&project_dir(&paths, "api").join("agents/c.md"), "no header\n");
        assert_eq!(agent_name(&project_dir(&paths, "api").join("agents/a.md")), "tester");
        assert_eq!(agent_name(&project_dir(&paths, "api").join("agents/c.md")), "c");
        let (_, warnings) = plugin_args(&paths, "me", &root.join("home/api"));
        let plugin = built(&paths, "me", "api");
        assert!(plugin.join("agents/a.md").is_file() && !plugin.join("agents/b.md").exists(), "one agent named tester");
        assert!(warnings.iter().any(|warning| warning.contains("another agent named tester comes first")), "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_global_mod_goes_to_every_session_of_every_account_after_the_projects() {
        let (root, paths) = setup("global", &["pro", "me"]);
        crate::groups::update(&paths, |groups| groups.remove(crate::groups::ALL, "pro")?.create("work", true)?.add("work", "pro")).unwrap();
        zone(&root, "work", "directory: ~/Pro\naccounts: pro");
        let global = global_mods_dir(&paths);
        assert_eq!(global, paths.config_dir.join("global").join("plugins"));
        fs::create_dir_all(global.join("lint")).unwrap();
        fs::create_dir_all(global.join("tools")).unwrap();
        fs::create_dir_all(project_dir(&paths, "work").join("plugins").join("tools")).unwrap();
        let dir = |path: PathBuf| path.into_os_string();

        let (args, warnings) = plugin_args(&paths, "me", &root.join("home/elsewhere"));
        assert_eq!(args, vec!["--plugin-dir".into(), dir(global.join("lint")), "--plugin-dir".into(), dir(global.join("tools"))], "outside every project");
        assert!(warnings.is_empty(), "{warnings:?}");

        let (args, _) = plugin_args(&paths, "pro", &root.join("home/Pro"));
        let expected: Vec<OsString> = vec![
            "--plugin-dir".into(),
            dir(project_dir(&paths, "work").join("plugins").join("tools")),
            "--plugin-dir".into(),
            dir(global.join("lint")),
        ];
        assert_eq!(args, expected, "a closed group gets them too, and the project's tools win over the global ones");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_and_opencode_get_the_skills_agents_and_servers_of_a_project_then_of_its_plugins() {
        let (root, paths) = setup("plugin-pieces", &[]);
        let project = project_dir(&paths, "game");
        skill(&paths, "game", "luau");
        agent(&project, "tester", "the project's");
        write(&project.join(MCP_FILE), r#"{"mcpServers": {"studio": {"command": "studio"}}}"#);
        // One component at a time: on Windows, `join("plugins/lint")` mixes separators where the
        // folders read from disk do not.
        let (lint, tools) = (project.join("plugins").join("lint"), project.join("plugins").join("tools"));
        write(&lint.join("skills/luau/SKILL.md"), "---\nname: luau\ndescription: lint's\n---\n");
        write(&lint.join("skills/style/SKILL.md"), "---\nname: style\ndescription: lint's\n---\n");
        agent(&lint, "tester", "lint's");
        agent(&lint, "linter", "lint's");
        write(&lint.join(MCP_FILE), r#"{"studio": {"command": "other"}, "lint": {"command": "${CLAUDE_PLUGIN_ROOT}/bin/lint"}}"#);
        write(&tools.join(".claude-plugin/plugin.json"), r#"{"name": "tools", "mcpServers": ["./servers.json", "../../.mcp.json"]}"#);
        write(&tools.join("servers.json"), r#"{"mcpServers": {"fmt": {"command": "fmt"}}}"#);
        fs::create_dir_all(root.join("data")).unwrap();

        let (skills, warnings) = zone_skills(&paths, "game");
        assert_eq!(skills, [project.join("skills/luau"), lint.join("skills/style")], "the project's luau first, then the plugin's other skill");
        assert!(warnings.iter().any(|warning| warning.contains("skill luau of the plugin lint of the project game left out")), "{warnings:?}");

        let (agents, warnings) = zone_agents(&paths, "game");
        assert_eq!(agents, [project.join("agents/tester.md"), lint.join("agents/linter.md")]);
        assert!(warnings.iter().any(|warning| warning.contains("agent tester of the plugin lint")), "{warnings:?}");

        let (servers, warnings) = zone_servers(&paths, "game");
        assert_eq!(servers.keys().collect::<Vec<_>>(), ["fmt", "lint", "studio"]);
        assert_eq!(servers["studio"]["command"], "studio", "the project's own wins");
        assert_eq!(servers["lint"]["command"], format!("{}/bin/lint", lint.to_string_lossy()), "${{CLAUDE_PLUGIN_ROOT}} is the plugin's folder");
        assert_eq!(servers["fmt"]["command"], "fmt", "a file named by the manifest");
        assert!(warnings.iter().any(|warning| warning.contains("MCP server studio of the plugin lint")), "{warnings:?}");
        assert_eq!(warnings.len(), 1, "a path out of the plugin is not read: {warnings:?}");

        write(&tools.join(".claude-plugin/plugin.json"), r#"{"name": "tools", "mcpServers": {"web": {"url": "https://web"}}}"#);
        assert_eq!(zone_servers(&paths, "game").0["web"]["url"], "https://web", "servers given in the manifest");
        write(&tools.join(".claude-plugin/plugin.json"), "{");
        let (servers, warnings) = zone_servers(&paths, "game");
        assert!(!servers.contains_key("web") && warnings.iter().any(|warning| warning.contains("plugin tools")), "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }
}
