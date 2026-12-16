//! What kindric adds to a session of an account started in a folder, item by item, with where
//! each comes from and whether the session gets it: the skills of its memory zone, and what its
//! projects give. What the agent reads by itself (plugins the user installed, `~/.codex/skills`…)
//! is not described. It reads the same choices as the launch, through the same functions: the
//! page that shows it cannot tell another story than the session lives.

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::added_servers;
use crate::agent::{self, Agent};
use crate::codex_project::{self, Spot, agent_accounts, refused, spot};
use crate::groups;
use crate::memory::{Holder, Memory, Reader};
use crate::opencode_project;
use crate::project_agents;
use crate::paths::Paths;
use crate::project_skills;
use crate::projects::{self, project_dir};
use crate::registry;
use crate::sandbox;
use crate::shared;

const MCP_FILE: &str = ".mcp.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Skill,
    Mcp,
    Mod,
    Agent,
}

/// Where an item comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Project(String),
    /// The memory zone, through its `skills.md` (Claude Code only).
    Memory(String),
    /// What kindric gives every Claude Code session (`global/plugins/`).
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Given,
    /// The same name comes first from there.
    Shadowed(Origin),
    /// Codex reads it only in a project the account trusts.
    NeedsTrust,
    /// Not given, and why.
    Blocked(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub origin: Origin,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Effective {
    pub agent: Agent,
    /// The memory zone of the session, when the account receives one.
    pub zone: Option<String>,
    pub items: Vec<Item>,
    pub warnings: Vec<String>,
}

/// What a session of `account` started in `directory` receives from kindric.
pub fn effective(paths: &Paths, account: &str, directory: &Path) -> Effective {
    let registered = registry::account_exists(paths, account).unwrap_or(false);
    let agent = if registered { agent::read(&paths.account_dir(account)).unwrap_or_default() } else { Agent::ClaudeCode };
    let mut out = Effective { agent, zone: None, items: Vec::new(), warnings: Vec::new() };
    let closed = registry::is_isolated(paths, account).unwrap_or(true);
    let memory = Memory::default_root_for(paths).ok().map(Memory::at).filter(Memory::exists);
    match agent {
        Agent::ClaudeCode => {
            if let (Some(memory), Some(home)) = (&memory, paths.home()) {
                memory_skills(memory, home, directory, Reader { account, closed }, &mut out);
            }
            claude_projects(paths, account, directory, &mut out);
        },
        Agent::Codex | Agent::OpenCode => {
            if let (Some(memory), Some(home)) = (&memory, paths.home()) {
                if let Ok(lookup) = memory.zone_for(directory, home, Reader { account, closed }) {
                    out.zone = lookup.zone.map(|zone| zone.name);
                }
                agent_projects(paths, memory, home, directory, Reader { account, closed }, agent, &mut out);
            }
            global_agents(paths, account, agent, directory, &mut out);
        },
    }
    out
}

impl Effective {
    fn push(&mut self, kind: Kind, name: impl Into<String>, origin: Origin, state: State) {
        self.items.push(Item { kind, name: name.into(), origin, state });
    }
}

fn folder_names(dir: &Path) -> Vec<String> {
    shared::skills_in(dir).iter().filter_map(|path| path.file_name().map(|name| name.to_string_lossy().into_owned())).collect()
}

/// The servers of the `.mcp.json` in `dir`, `{"mcpServers": {...}}` or the servers at the top.
fn servers_in(dir: &Path) -> io::Result<Map<String, Value>> {
    let text = match fs::read_to_string(dir.join(MCP_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error),
    };
    let parsed: Value = serde_json::from_str(&text).map_err(io::Error::other)?;
    Ok(parsed.get("mcpServers").unwrap_or(&parsed).as_object().cloned().unwrap_or_default())
}

fn memory_skills(memory: &Memory, home: &Path, directory: &Path, reader: Reader, out: &mut Effective) {
    let zone = match memory.zone_for(directory, home, reader) {
        Ok(lookup) => lookup.zone.map(|zone| zone.name),
        Err(error) => return out.warnings.push(format!("memory not read: {error}")),
    };
    out.zone.clone_from(&zone);
    let Some(zone) = zone else {
        return;
    };
    let names = match memory.skill_names(&zone) {
        Ok(names) => names,
        Err(error) => return out.warnings.push(format!("skills.md of {zone} not read: {error}")),
    };
    for name in names {
        let state = if memory.skill_dir(&name).is_some() { State::Given } else { State::Blocked(format!("skills.md: no skill named {name}")) };
        out.push(Kind::Skill, name, Origin::Memory(zone.clone()), state);
    }
}

/// The projects as the plugin `project` and the mods, the deepest first winning a name, then the
/// global agents, servers kindric added to all sessions and mods, a project's one of the same name
/// winning. Whether an added server answers as reviewed is known at the start only: one already
/// found answering otherwise is said.
fn claude_projects(paths: &Paths, account: &str, directory: &Path, out: &mut Effective) {
    let (sources, warnings) = projects::sources(paths, account, directory);
    out.warnings.extend(warnings);
    for (zone, dir) in &sources {
        for skill in folder_names(&dir.join("skills")) {
            push_project(out, Kind::Skill, &skill, zone);
        }
    }
    for (zone, dir) in &sources {
        match servers_in(dir) {
            Ok(servers) => servers.keys().for_each(|server| push_project(out, Kind::Mcp, server, zone)),
            Err(error) => out.warnings.push(format!("MCP servers of the project {zone} left out: {error}")),
        }
    }
    for (zone, dir) in &sources {
        for agent in projects::agents_in(&dir.join(projects::AGENTS)) {
            push_project(out, Kind::Agent, &projects::agent_name(&agent), zone);
        }
    }
    for (zone, dir) in &sources {
        for name in folder_names(&dir.join(projects::MODS)) {
            push_project(out, Kind::Mod, &name, zone);
        }
    }
    for agent in projects::agents_in(&projects::global_agents_dir(paths)) {
        push_global(out, Kind::Agent, projects::agent_name(&agent));
    }
    let held = held_global_servers(paths, &Map::new(), out);
    match added_servers::read(paths, None) {
        Ok(added) => added.added.into_keys().filter(|name| !held.contains(name)).for_each(|name| push_global(out, Kind::Mcp, name)),
        Err(error) => out.warnings.push(format!("MCP servers kindric added to all sessions left out: {error}")),
    }
    for name in folder_names(&projects::global_mods_dir(paths)) {
        push_global(out, Kind::Mod, name);
    }
}

/// The agents of all sessions for an account of Codex or OpenCode, as `project_agents::global_links`
/// lays them: in place of none when its folder of agents is the user's, a project's agent of the
/// same name coming first.
fn global_agents(paths: &Paths, account: &str, agent: Agent, directory: &Path, out: &mut Effective) {
    let refusal = project_agents::global_refusal(agent, &paths.account_dir(account));
    let taken = project_agents::given_by_projects(paths, directory, agent);
    let (skills, left_out) = projects::global_skills(paths);
    out.warnings.extend(left_out);
    for skill in skills {
        let name = skill.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        // Codex reads the user's own skills first, under the same name.
        let users = paths.codex_root().map(|root| root.join("skills").join(&name)).filter(|own| agent == Agent::Codex && own.exists());
        let state = match users {
            Some(own) => State::Blocked(format!("{} comes first", own.display())),
            None => State::Given,
        };
        out.push(Kind::Skill, name, Origin::Global, state);
    }
    global_servers(paths, account, agent, out);
    let (agents, left_out) = projects::global_agents(paths);
    out.warnings.extend(left_out);
    for file in agents {
        let name = projects::agent_name(&file);
        let project = || out.items.iter().find(|item| item.kind == Kind::Agent && item.name == name && matches!(item.origin, Origin::Project(_))).map(|item| item.origin.clone());
        let state = if let Some(reason) = &refusal {
            State::Blocked(reason.clone())
        } else if let Some(origin) = taken.contains(&name).then(project).flatten() {
            State::Shadowed(origin)
        } else {
            match project_agents::global_spot(paths, account, agent, &name) {
                None => State::Blocked("kindric has no data folder".into()),
                Some((link, built_file)) if spot(&link, &built_file) == Spot::NotOurs => State::Blocked(format!("{} exists and was not written by kindric", link.display())),
                Some(_) => State::Given,
            }
        };
        out.push(Kind::Agent, name, Origin::Global, state);
    }
}

/// The MCP servers of all sessions for an account of Codex or OpenCode, those kindric added and those
/// of the plugins, as the launch writes them in the account's configuration. Codex's configuration
/// is the account's whatever the folder: a project's server of the same name gives way there.
/// OpenCode reads a project's own over the account's.
fn global_servers(paths: &Paths, account: &str, agent: Agent, out: &mut Effective) {
    let (servers, problems) = projects::global_servers(paths);
    out.warnings.extend(problems);
    held_global_servers(paths, &servers, out);
    let dir = paths.account_dir(account);
    let (given, reasons) = if agent == Agent::Codex {
        crate::codex::global_server_names(&dir, &servers)
    } else {
        let (converted, reasons) = crate::opencode::opencode_servers(&servers);
        (converted.keys().cloned().collect(), reasons)
    };
    let users = agent == Agent::OpenCode && !crate::opencode::config_is_kindrics(&dir);
    for name in servers.keys() {
        let project = out.items.iter().find(|item| item.kind == Kind::Mcp && item.name == *name && matches!(item.origin, Origin::Project(_))).map(|item| item.origin.clone());
        let state = if !given.contains(name) {
            let reason = reasons.iter().find(|reason| reason.contains(&format!("server {name} "))).cloned().unwrap_or_else(|| "not converted".into());
            State::Blocked(reason)
        } else if users {
            State::Blocked("the account's opencode.json was changed by you: kindric no longer writes in it".into())
        } else if let (Agent::OpenCode, Some(origin)) = (agent, project) {
            State::Shadowed(origin)
        } else {
            State::Given
        };
        out.push(Kind::Mcp, name.clone(), Origin::Global, state);
    }
}

/// The servers kindric added to all sessions found answering otherwise than when they were
/// reviewed, but those in `given`, blocked until reviewed again; their names.
fn held_global_servers(paths: &Paths, given: &Map<String, Value>, out: &mut Effective) -> Vec<String> {
    let added = added_servers::read(paths, None).unwrap_or_default();
    let held: Vec<String> = added.added.into_iter().filter(|(name, origin)| origin.changed.is_some() && !given.contains_key(name)).map(|(name, _)| name).collect();
    for name in &held {
        out.push(Kind::Mcp, name.clone(), Origin::Global, State::Blocked("it answers otherwise than when it was reviewed: review it again in the marketplace".into()));
    }
    held
}

/// Given, or shadowed by a project that gave the name.
fn push_global(out: &mut Effective, kind: Kind, name: String) {
    let project = out.items.iter().find(|item| item.kind == kind && item.name == name && item.state == State::Given).map(|item| item.origin.clone());
    out.push(kind, name, Origin::Global, project.map_or(State::Given, State::Shadowed));
}

/// Given, or shadowed by a deeper project that gave the name first.
fn push_project(out: &mut Effective, kind: Kind, name: &str, zone: &str) {
    let first = out
        .items
        .iter()
        .find(|item| item.kind == kind && item.name == name && item.state == State::Given && matches!(item.origin, Origin::Project(_)))
        .map(|item| item.origin.clone());
    out.push(kind, name, Origin::Project(zone.to_string()), first.map_or(State::Given, State::Shadowed));
}

/// The projects as links in their folders, read by every Codex and OpenCode account there. A zone
/// that does not admit `reader` is left out, as for Claude: its names are not for this account.
fn agent_projects(paths: &Paths, memory: &Memory, home: &Path, directory: &Path, reader: Reader, agent: Agent, out: &mut Effective) {
    let (holders, warnings) = match memory.holders(directory, home) {
        Ok(found) => found,
        Err(error) => return out.warnings.push(format!("projects not read: {error}")),
    };
    out.warnings.extend(warnings);
    for holder in holders.iter().filter(|holder| reader.admits(&holder.accounts)) {
        let (items, problems) = agent_items(paths, holder, agent);
        out.items.extend(items);
        out.warnings.extend(problems);
    }
}

/// What a session of Codex or OpenCode gets of the project of `holder`, through the links laid in
/// its folder: each skill, agent and server with its state, those of its plugins after its own; a
/// plugin itself is not given.
fn agent_items(paths: &Paths, holder: &Holder, agent: Agent) -> (Vec<Item>, Vec<String>) {
    let readers_of_skills = agent_accounts(paths, &[Agent::Codex, Agent::OpenCode]).unwrap_or_default();
    let readers_of_servers = agent_accounts(paths, &[agent]).unwrap_or_default();
    let source = project_dir(paths, &holder.zone);
    let origin = || Origin::Project(holder.zone.clone());
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let (skills, left_out) = projects::zone_skills(paths, &holder.zone);
    warnings.extend(left_out);
    for skill in skills.iter().filter_map(|skill| skill.file_name().map(|name| name.to_string_lossy().into_owned())) {
        let state = link_state(holder, &readers_of_skills, &project_skills::skill_link(&holder.folder, &skill), |link| project_skills::is_ours(link, &source));
        items.push(Item { kind: Kind::Skill, name: skill, origin: origin(), state });
    }
    let (agents, left_out) = projects::zone_agents(paths, &holder.zone);
    warnings.extend(left_out);
    for file in agents {
        let name = projects::agent_name(&file);
        let state = match project_agents::agent_spot(paths, &holder.folder, &holder.zone, agent, &name) {
            None => State::Blocked("kindric has no data folder".into()),
            Some((link, built_file)) => match link_state(holder, &readers_of_servers, &link, |link| spot(link, &built_file) == Spot::Ours) {
                State::Given if agent == Agent::Codex => State::NeedsTrust,
                other => other,
            },
        };
        items.push(Item { kind: Kind::Agent, name, origin: origin(), state });
    }
    let (servers, problems) = projects::zone_servers(paths, &holder.zone);
    warnings.extend(problems);
    let spot_of = if agent == Agent::Codex { codex_project::codex_spot } else { opencode_project::opencode_spot };
    for (name, config) in &servers {
        let converted = if agent == Agent::Codex {
            codex_project::server_toml(name, config).map(|_| ())
        } else {
            opencode_project::server_of(config).map(|_| ())
        };
        let state = match (converted, spot_of(paths, &holder.folder, &holder.zone)) {
            (Err(reason), _) => State::Blocked(reason),
            (Ok(()), None) => State::Blocked("kindric has no data folder".into()),
            (Ok(()), Some((link, built_file))) => match link_state(holder, &readers_of_servers, &link, |link| spot(link, &built_file) == Spot::Ours) {
                State::Given if agent == Agent::Codex => State::NeedsTrust,
                other => other,
            },
        };
        items.push(Item { kind: Kind::Mcp, name: name.clone(), origin: origin(), state });
    }
    (items, warnings)
}

/// What each agent gets of an item of a project: `None` when no account runs that agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reach {
    pub claude: Option<State>,
    pub codex: Option<State>,
    pub opencode: Option<State>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectItem {
    pub kind: Kind,
    pub name: String,
    /// The project above whose item of that kind and name this one covers.
    pub covers: Option<String>,
    pub reach: Reach,
}

/// A project for the page: its zone, folders (`~` for the home directory), the project above it,
/// the accounts it is reserved to (none: every account outside closed groups), whether its sessions
/// write only in it (see `sandbox`) and what it gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectView {
    pub zone: String,
    pub folders: Vec<String>,
    pub parent: Option<String>,
    pub accounts: Vec<String>,
    pub sandbox: bool,
    pub items: Vec<ProjectItem>,
    pub warnings: Vec<String>,
}

/// A member of a group and the program it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Member {
    pub name: String,
    pub agent: Agent,
}

/// A group for the page: open or closed, and its members. A group gives nothing (since 4.0.0).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GroupView {
    pub name: String,
    pub closed: bool,
    pub members: Vec<Member>,
}

/// Every group, in its order, with its members and the program each runs.
pub fn groups(paths: &Paths) -> io::Result<Vec<GroupView>> {
    let loaded = groups::load(paths).map_err(|error| io::Error::other(error.to_string()))?;
    let registered = registry::list_accounts(paths).unwrap_or_default();
    let views = loaded
        .groups
        .iter()
        .map(|group| {
            let members = group
                .members
                .iter()
                .map(|name| {
                    let agent = if registered.contains(name) { agent::read(&paths.account_dir(name)).unwrap_or_default() } else { Agent::ClaudeCode };
                    Member { name: name.clone(), agent }
                })
                .collect();
            GroupView { name: group.name.clone(), closed: group.closed, members }
        })
        .collect();
    Ok(views)
}

/// How bad a state is, for the worst of several folders.
fn rank(state: &State) -> u8 {
    match state {
        State::Given => 0,
        State::Shadowed(_) => 1,
        State::NeedsTrust => 2,
        State::Blocked(_) => 3,
    }
}

fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => {
            let parts: Vec<String> = rest.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
            format!("~/{}", parts.join("/"))
        },
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

/// Every zone of the memory as a project, in name order, with what it gives each agent. Claude
/// Code gets all of it as the plugin `project`; Codex and OpenCode what the links in its first
/// folder give them.
pub fn projects(paths: &Paths) -> Vec<ProjectView> {
    let (Some(memory), Some(home)) = (Memory::default_root_for(paths).ok().map(Memory::at).filter(Memory::exists), paths.home()) else {
        return Vec::new();
    };
    let zones = memory.zone_names().unwrap_or_default();
    let registered_accounts = registry::list_accounts(paths).unwrap_or_default();
    let agents: Vec<Agent> = agent_accounts(paths, &[Agent::ClaudeCode, Agent::Codex, Agent::OpenCode])
        .unwrap_or_default()
        .iter()
        .filter_map(|(name, _)| agent::read(&paths.account_dir(name)).ok())
        .collect();
    let has = |agent: Agent| agent == Agent::ClaudeCode || agents.contains(&agent);
    let mut views = Vec::new();
    for zone in zones {
        let mut warnings = Vec::new();
        let folders = memory.folders_of(&zone, home).unwrap_or_else(|error| {
            warnings.push(format!("folders not read: {error}"));
            Vec::new()
        });
        let accounts = memory.declared_accounts(&zone).unwrap_or_default();
        let parent = folders.first().and_then(|folder| {
            let (holders, _) = memory.holders(folder, home).ok()?;
            holders.into_iter().map(|holder| holder.zone).find(|other| *other != zone)
        });
        let source = project_dir(paths, &zone);
        let mut items: Vec<ProjectItem> = Vec::new();
        let claude_admitted = accounts.is_empty()
            || accounts.iter().any(|name| {
                name == registry::DEFAULT_ACCOUNT || (registered_accounts.contains(name) && agent::read(&paths.account_dir(name)).unwrap_or_default() == Agent::ClaudeCode)
            });
        let claude_state = if claude_admitted { State::Given } else { State::Blocked("the zone is not for any Claude Code account".into()) };
        let claude_reach = || Reach { claude: Some(claude_state.clone()), codex: None, opencode: None };
        for skill in folder_names(&source.join("skills")) {
            items.push(ProjectItem { kind: Kind::Skill, name: skill, covers: None, reach: claude_reach() });
        }
        match servers_in(&source) {
            Ok(servers) => items.extend(servers.keys().map(|name| ProjectItem { kind: Kind::Mcp, name: name.clone(), covers: None, reach: claude_reach() })),
            Err(error) => warnings.push(format!("MCP servers left out: {error}")),
        }
        for agent in projects::agents_in(&source.join(projects::AGENTS)) {
            items.push(ProjectItem { kind: Kind::Agent, name: projects::agent_name(&agent), covers: None, reach: claude_reach() });
        }
        for name in folder_names(&source.join(projects::MODS)) {
            let blocked = || Some(State::Blocked("only its skills, MCP servers and agents, given as the project's own; its hooks and commands are for Claude Code".into()));
            items.push(ProjectItem { kind: Kind::Mod, name, covers: None, reach: Reach { claude: Some(claude_state.clone()), codex: blocked(), opencode: blocked() } });
        }
        // The links go in the folder of the zone that holds the session: each folder counts, the
        // worst state wins, with the folder named when the zone has several.
        for folder in &folders {
            let holder = Holder { zone: zone.clone(), folder: folder.clone(), accounts: accounts.clone() };
            for agent in [Agent::Codex, Agent::OpenCode].into_iter().filter(|agent| has(*agent)) {
                let (given, problems) = agent_items(paths, &holder, agent);
                warnings.extend(problems);
                for item in given {
                    let Some(found) = items.iter_mut().find(|known| known.kind == item.kind && known.name == item.name) else { continue };
                    let slot = if agent == Agent::Codex { &mut found.reach.codex } else { &mut found.reach.opencode };
                    let state = match item.state {
                        State::Blocked(reason) if folders.len() > 1 => State::Blocked(format!("in {}: {reason}", tilde(folder, home))),
                        other => other,
                    };
                    if slot.as_ref().is_none_or(|known| rank(&state) > rank(known)) {
                        *slot = Some(state);
                    }
                }
            }
        }
        if !has(Agent::Codex) {
            items.iter_mut().for_each(|item| item.reach.codex = None);
        }
        if !has(Agent::OpenCode) {
            items.iter_mut().for_each(|item| item.reach.opencode = None);
        }
        let sandbox = sandbox::is_on(paths, &zone);
        views.push(ProjectView { zone, folders: folders.iter().map(|folder| tilde(folder, home)).collect(), parent, accounts, sandbox, items, warnings });
    }
    // A project covers what the projects above it give under the same name.
    let snapshot = views.clone();
    for view in &mut views {
        let mut above = view.parent.clone();
        while let Some(zone) = above {
            let Some(parent) = snapshot.iter().find(|other| other.zone == zone) else { break };
            for item in &mut view.items {
                if item.covers.is_none() && parent.items.iter().any(|theirs| theirs.kind == item.kind && theirs.name == item.name) {
                    item.covers = Some(zone.clone());
                }
            }
            above = parent.parent.clone();
        }
    }
    views
}

/// Given when every reader is admitted by the zone and the link is free or kindric's.
fn link_state(holder: &Holder, readers: &[(String, bool)], link: &Path, ours: impl Fn(&Path) -> bool) -> State {
    let refused = refused(holder, readers);
    if !refused.is_empty() {
        return State::Blocked(format!("the zone is not for {}, which would read it", refused.join(", ")));
    }
    if fs::symlink_metadata(link).is_ok() && !ours(link) {
        return State::Blocked(format!("{} exists and was not written by kindric", link.display()));
    }
    State::Given
}


#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::files::{self, test_dir};

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Accounts `(name, agent)` under a fresh root, a memory with the zones `roblox` (`~/Roblox`)
    /// and `game` (`~/Roblox/game`), and `~/Roblox` a repository.
    fn setup(label: &str, accounts: &[(&str, Agent)]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("effective-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for (account, kind) in accounts {
            fs::create_dir_all(paths.account_dir(account)).unwrap();
            agent::write(&paths.account_dir(account), *kind).unwrap();
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        zone(&root, "roblox", "directory: ~/Roblox");
        zone(&root, "game", "directory: ~/Roblox/game");
        fs::create_dir_all(root.join("home/Roblox/.git/info")).unwrap();
        fs::create_dir_all(root.join("home/Roblox/game/src")).unwrap();
        (root, paths)
    }

    fn zone(root: &Path, name: &str, header: &str) {
        write(&root.join("home/.kindric/memory/projets").join(name).join("claude.md"), &format!("---\n{header}\n---\n"));
    }

    fn folder(path: &Path) {
        write(&path.join("SKILL.md"), "---\nname: x\ndescription: d\n---\n");
    }

    fn find<'a>(effective: &'a Effective, kind: Kind, name: &str, origin: &Origin) -> &'a State {
        &effective.items.iter().find(|item| item.kind == kind && item.name == name && &item.origin == origin).unwrap_or_else(|| panic!("{kind:?} {name} {origin:?} in {:?}", effective.items)).state
    }

    fn project(zone: &str) -> Origin {
        Origin::Project(zone.into())
    }

    #[test]
    fn a_claude_session_gets_its_zone_and_projects_with_their_origin_and_nothing_from_its_groups() {
        let (root, paths) = setup("claude", &[("me", Agent::ClaudeCode), ("friend", Agent::ClaudeCode)]);
        let all = groups::group_dir(&paths, groups::ALL);
        folder(&all.join("skills/review"));
        write(&all.join(MCP_FILE), r#"{"mcpServers": {"docs": {"type": "http", "url": "https://a"}}}"#);
        fs::create_dir_all(all.join("plugins/theme")).unwrap();
        write(&root.join("home/.kindric/memory/projets/game/skills.md"), "rust\nmissing\n");
        folder(&root.join("home/.kindric/memory/skills/rust"));
        folder(&project_dir(&paths, "roblox").join("skills/luau"));
        folder(&project_dir(&paths, "roblox").join("skills/shared"));
        folder(&project_dir(&paths, "game").join("skills/shared"));
        fs::create_dir_all(project_dir(&paths, "game").join("plugins/tools")).unwrap();

        let got = effective(&paths, "me", &root.join("home/Roblox/game/src"));

        assert_eq!(got.agent, Agent::ClaudeCode);
        assert_eq!(got.zone.as_deref(), Some("game"));
        assert!(got.items.iter().all(|item| !["review", "docs", "theme"].contains(&item.name.as_str())), "{:?}", got.items);
        assert_eq!(find(&got, Kind::Skill, "rust", &Origin::Memory("game".into())), &State::Given);
        assert!(matches!(find(&got, Kind::Skill, "missing", &Origin::Memory("game".into())), State::Blocked(_)));
        assert_eq!(find(&got, Kind::Skill, "shared", &project("game")), &State::Given);
        assert_eq!(find(&got, Kind::Skill, "shared", &project("roblox")), &State::Shadowed(project("game")));
        assert_eq!(find(&got, Kind::Skill, "luau", &project("roblox")), &State::Given);
        assert_eq!(find(&got, Kind::Mod, "tools", &project("game")), &State::Given);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_a_claude_session_is_told_it_gets_from_projects_is_what_the_launch_gives() {
        let (root, paths) = setup("same-as-launch", &[("me", Agent::ClaudeCode)]);
        folder(&project_dir(&paths, "roblox").join("skills/luau"));
        folder(&project_dir(&paths, "roblox").join("skills/shared"));
        folder(&project_dir(&paths, "game").join("skills/shared"));
        fs::create_dir_all(project_dir(&paths, "roblox").join("plugins/theme")).unwrap();
        fs::create_dir_all(project_dir(&paths, "game").join("plugins/theme")).unwrap();
        fs::create_dir_all(project_dir(&paths, "game").join("plugins/tools")).unwrap();
        fs::create_dir_all(projects::global_mods_dir(&paths).join("tools")).unwrap();
        fs::create_dir_all(projects::global_mods_dir(&paths).join("lint")).unwrap();
        write(&project_dir(&paths, "roblox").join("agents/tester.md"), "---\nname: tester\n---\n");
        write(&project_dir(&paths, "game").join("agents/tester.md"), "---\nname: tester\n---\n");
        write(&projects::global_agents_dir(&paths).join("tester.md"), "---\nname: tester\n---\n");
        write(&projects::global_agents_dir(&paths).join("reviewer.md"), "---\nname: reviewer\n---\n");
        write(&project_dir(&paths, "roblox").join(MCP_FILE), r#"{"studio": {"command": "s"}}"#);
        let directory = root.join("home/Roblox/game/src");

        let got = effective(&paths, "me", &directory);
        let (args, _) = projects::plugin_args(&paths, "me", &directory);

        let given = |kind: Kind| -> Vec<String> {
            let mut names: Vec<String> =
                got.items.iter().filter(|item| item.kind == kind && item.state == State::Given && matches!(item.origin, Origin::Project(_) | Origin::Global)).map(|item| item.name.clone()).collect();
            names.sort();
            names
        };
        let plugin = PathBuf::from(&args[1]);
        let mut linked = folder_names(&plugin.join("skills"));
        linked.sort();
        assert_eq!(given(Kind::Skill), linked);
        let servers: Value = serde_json::from_str(&fs::read_to_string(plugin.join(MCP_FILE)).unwrap()).unwrap();
        let mut launched_servers: Vec<String> = servers["mcpServers"].as_object().unwrap().keys().cloned().collect();
        launched_servers.sort();
        assert_eq!(given(Kind::Mcp), launched_servers);
        let global_plugin = PathBuf::from(&args[3]);
        let agents_in = |dir: &Path| projects::agents_in(&dir.join("agents")).iter().map(|agent| projects::agent_name(agent)).collect::<Vec<String>>();
        let mut launched_agents = [agents_in(&plugin), agents_in(&global_plugin)].concat();
        launched_agents.sort();
        assert_eq!(given(Kind::Agent), launched_agents);
        let mut launched_mods: Vec<String> =
            args.chunks(2).skip(2).map(|pair| Path::new(&pair[1]).file_name().unwrap().to_string_lossy().into_owned()).collect();
        launched_mods.sort();
        assert_eq!(given(Kind::Mod), launched_mods);
        assert_eq!(args.iter().filter(|arg| *arg == &OsString::from("--plugin-dir")).count(), 5);
        assert_eq!(find(&got, Kind::Agent, "tester", &Origin::Project("roblox".into())), &State::Shadowed(Origin::Project("game".into())));
        assert_eq!(find(&got, Kind::Agent, "tester", &Origin::Global), &State::Shadowed(Origin::Project("game".into())));
        assert_eq!(find(&got, Kind::Agent, "reviewer", &Origin::Global), &State::Given);
        assert_eq!(find(&got, Kind::Mod, "lint", &Origin::Global), &State::Given);
        assert_eq!(find(&got, Kind::Mod, "tools", &Origin::Global), &State::Shadowed(Origin::Project("game".into())));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_and_opencode_get_the_agents_of_all_sessions_as_the_launch_lays_them() {
        let (root, paths) = setup("global-agents", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)]);
        write(&projects::global_agents_dir(&paths).join("reviewer.md"), "---\ndescription: all\n---\nReview.\n");
        write(&projects::global_agents_dir(&paths).join("tester.md"), "---\ndescription: all\n---\nTest.\n");
        write(&project_dir(&paths, "game").join("agents/tester.md"), "---\ndescription: game\n---\nTest the game.\n");
        let directory = root.join("home/Roblox/game/src");

        let got = effective(&paths, "cx", &directory);
        assert_eq!(find(&got, Kind::Agent, "reviewer", &Origin::Global), &State::Given);
        assert_eq!(find(&got, Kind::Agent, "tester", &Origin::Global), &State::Shadowed(project("game")));
        project_agents::global_links(&paths, "cx", Agent::Codex, &directory);
        let laid: Vec<String> = fs::read_dir(paths.account_dir("cx").join("agents")).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(laid, ["reviewer.toml"], "the launch lays what the view says is given");
        assert_eq!(find(&effective(&paths, "cx", &directory), Kind::Agent, "reviewer", &Origin::Global), &State::Given, "kindric's own link");

        write(&paths.account_dir("oc").join("config/opencode/agent/reviewer.md"), "mine");
        let got = effective(&paths, "oc", &directory);
        assert!(matches!(find(&got, Kind::Agent, "reviewer", &Origin::Global), State::Blocked(reason) if reason.contains("not written by kindric")));

        fs::remove_dir_all(paths.account_dir("oc").join("config/opencode/agent")).unwrap();
        let users = root.join("home/.config/opencode/agent");
        fs::create_dir_all(&users).unwrap();
        shared::link_dir(&users, &paths.account_dir("oc").join("config/opencode/agent")).unwrap();
        let got = effective(&paths, "oc", &directory);
        assert!(matches!(find(&got, Kind::Agent, "reviewer", &Origin::Global), State::Blocked(reason) if reason.contains("does not write in")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_and_opencode_get_the_skills_of_the_plugins_of_all_sessions_after_the_users_own() {
        let (root, paths) = setup("global-skills", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)]);
        let plugin = projects::global_mods_dir(&paths).join("tools");
        folder(&plugin.join("skills/rojo"));
        folder(&plugin.join("skills/style"));
        folder(&root.join("home/.codex/skills/style"));
        let directory = root.join("home/Roblox/game/src");
        let got = effective(&paths, "cx", &directory);
        assert_eq!(find(&got, Kind::Skill, "rojo", &Origin::Global), &State::Given);
        assert!(matches!(find(&got, Kind::Skill, "style", &Origin::Global), State::Blocked(reason) if reason.contains("comes first")));
        assert_eq!(find(&effective(&paths, "oc", &directory), Kind::Skill, "style", &Origin::Global), &State::Given, "OpenCode's folder holds kindric's links only");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_servers_added_to_all_sessions_are_said_for_every_program_one_answering_otherwise_blocked() {
        let (root, paths) = setup("global-added", &[("me", Agent::ClaudeCode), ("cx", Agent::Codex), ("oc", Agent::OpenCode)]);
        let program = root.join("bin").join("server");
        write(&program, "#!run");
        for name in ["weather", "maps"] {
            let origin = added_servers::Origin { registry: format!("ai.example/{name}"), version: "1.0.0".into(), account: "me".into(), reviewed_at: 1, answer: "f".into(), listed: String::new(), changed: None };
            added_servers::add(&paths, None, name, json!({ "type": "stdio", "command": program.to_string_lossy() }), origin).unwrap();
        }
        let file = projects::global_dir(&paths).join(added_servers::FILE);
        let mut added: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        added["added"]["maps"]["changed"] = json!({ "at": 2, "blocked": false });
        fs::write(&file, added.to_string()).unwrap();
        let directory = root.join("home/elsewhere");
        for account in ["me", "cx", "oc"] {
            let got = effective(&paths, account, &directory);
            assert_eq!(find(&got, Kind::Mcp, "weather", &Origin::Global), &State::Given, "{account}");
            assert!(matches!(find(&got, Kind::Mcp, "maps", &Origin::Global), State::Blocked(reason) if reason.contains("answers otherwise")), "{account}");
            assert_eq!(got.items.iter().filter(|item| item.name == "maps").count(), 1, "{account}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_and_opencode_get_the_servers_of_the_plugins_of_all_sessions_in_the_account() {
        let (root, paths) = setup("global-servers", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)]);
        write(&projects::global_mods_dir(&paths).join("tools").join(MCP_FILE), r#"{"lint": {"command": "lint"}, "db": {"command": "db"}, "old": {"type": "sse", "url": "u"}}"#);
        write(&paths.account_dir("cx").join("config.toml"), "[mcp_servers.db]\ncommand = \"mine\"\n");
        write(&project_dir(&paths, "game").join(MCP_FILE), r#"{"lint": {"command": "game-lint"}}"#);
        let directory = root.join("home/Roblox/game/src");

        let codex = effective(&paths, "cx", &directory);
        assert_eq!(find(&codex, Kind::Mcp, "lint", &Origin::Global), &State::Given, "the account's configuration, whatever the folder");
        assert!(matches!(find(&codex, Kind::Mcp, "db", &Origin::Global), State::Blocked(reason) if reason.contains("the account has a server of that name")));
        assert!(matches!(find(&codex, Kind::Mcp, "old", &Origin::Global), State::Blocked(reason) if reason.contains("sse")));

        let opencode = effective(&paths, "oc", &directory);
        assert_eq!(find(&opencode, Kind::Mcp, "lint", &Origin::Global), &State::Shadowed(project("game")), "OpenCode reads the project's over the account's");
        assert_eq!(find(&opencode, Kind::Mcp, "db", &Origin::Global), &State::Given);
        write(&paths.account_dir("oc").join("config/opencode/opencode.json"), r#"{"model": "mine"}"#);
        let opencode = effective(&paths, "oc", &directory);
        assert!(matches!(find(&opencode, Kind::Mcp, "db", &Origin::Global), State::Blocked(reason) if reason.contains("changed by you")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_and_opencode_get_the_skills_agents_and_servers_of_the_plugins_of_a_project_as_laid() {
        let (root, paths) = setup("plugin-pieces", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)]);
        let tools = project_dir(&paths, "game").join("plugins").join("tools");
        folder(&tools.join("skills/rojo"));
        write(&tools.join("agents/builder.md"), "---\ndescription: builds\n---\nBuild.\n");
        write(&tools.join(MCP_FILE), r#"{"place": {"command": "${CLAUDE_PLUGIN_ROOT}/place"}}"#);
        let directory = root.join("home/Roblox/game/src");

        let got = effective(&paths, "cx", &directory);
        assert_eq!(find(&got, Kind::Skill, "rojo", &project("game")), &State::Given);
        assert_eq!(find(&got, Kind::Agent, "builder", &project("game")), &State::NeedsTrust);
        assert_eq!(find(&got, Kind::Mcp, "place", &project("game")), &State::NeedsTrust);
        assert!(got.items.iter().all(|item| item.kind != Kind::Mod), "the plugin itself is not given");
        let opencode = effective(&paths, "oc", &directory);
        assert_eq!(find(&opencode, Kind::Agent, "builder", &project("game")), &State::Given);

        project_skills::links(&paths, &directory);
        project_agents::links(&paths, &directory);
        let (laid, _) = codex_project::links(&paths, &directory);
        assert!(laid, "the plugin's server makes the project's config.toml");
        let game = root.join("home/Roblox/game");
        assert!(game.join(".agents/skills/rojo/SKILL.md").is_file(), "the plugin's skill is linked");
        assert!(game.join(".codex/agents/builder.toml").is_file() && game.join(".opencode/agent/builder.md").is_file());
        let config: toml::Value = toml::from_str(&fs::read_to_string(game.join(".codex/config.toml")).unwrap()).unwrap();
        assert_eq!(config["mcp_servers"]["place"]["command"].as_str(), Some(format!("{}/place", tools.to_string_lossy()).as_str()), "read as TOML: Windows' backslashes are escaped in the text");

        fs::remove_dir_all(&tools).unwrap();
        project_skills::links(&paths, &directory);
        project_agents::links(&paths, &directory);
        assert!(fs::symlink_metadata(game.join(".agents/skills/rojo")).is_err(), "a plugin removed takes its links back");
        assert!(fs::symlink_metadata(game.join(".codex/agents/builder.toml")).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_codex_project_server_needs_trust_and_a_closed_codex_account_blocks_it() {
        let (root, paths) = setup("codex", &[("cx", Agent::Codex), ("work", Agent::Codex)]);
        write(&project_dir(&paths, "game").join(MCP_FILE), r#"{"studio": {"command": "s"}, "old": {"type": "sse", "url": "u"}}"#);
        fs::create_dir_all(project_dir(&paths, "game").join("plugins/tools")).unwrap();
        folder(&project_dir(&paths, "game").join("skills/luau"));
        let directory = root.join("home/Roblox/game/src");

        let got = effective(&paths, "cx", &directory);
        assert_eq!(got.agent, Agent::Codex);
        assert_eq!(find(&got, Kind::Mcp, "studio", &project("game")), &State::NeedsTrust);
        assert!(matches!(find(&got, Kind::Mcp, "old", &project("game")), State::Blocked(reason) if reason.contains("sse")));
        assert_eq!(find(&got, Kind::Skill, "luau", &project("game")), &State::Given);
        assert!(got.items.iter().all(|item| item.kind != Kind::Mod), "Codex gets no mod");

        groups::update(&paths, |groups| groups.remove(groups::ALL, "work")?.create("job", true)?.add("job", "work")).unwrap();
        let got = effective(&paths, "cx", &directory);
        assert!(matches!(find(&got, Kind::Mcp, "studio", &project("game")), State::Blocked(reason) if reason.contains("work")));
        assert!(matches!(find(&got, Kind::Skill, "luau", &project("game")), State::Blocked(reason) if reason.contains("work")));
        let theirs = effective(&paths, "work", &directory);
        assert!(theirs.items.iter().all(|item| !matches!(item.origin, Origin::Project(_))), "a zone not for work shows it nothing: {:?}", theirs.items);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_opencode_session_gets_project_servers_without_trust_but_not_an_sse_one() {
        let (root, paths) = setup("opencode", &[("oc", Agent::OpenCode)]);
        write(&project_dir(&paths, "game").join(MCP_FILE), r#"{"studio": {"command": "s"}, "old": {"type": "sse", "url": "u"}}"#);
        let got = effective(&paths, "oc", &root.join("home/Roblox/game"));
        assert_eq!(find(&got, Kind::Mcp, "studio", &project("game")), &State::Given);
        assert!(matches!(find(&got, Kind::Mcp, "old", &project("game")), State::Blocked(_)));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_closed_account_gets_only_the_zone_that_names_it() {
        let (root, paths) = setup("closed", &[("pro", Agent::ClaudeCode), ("me", Agent::ClaudeCode)]);
        groups::update(&paths, |groups| groups.remove(groups::ALL, "pro")?.create("work", true)?.add("work", "pro")).unwrap();
        zone(&root, "job", "directory: ~/Pro\naccounts: pro");
        folder(&project_dir(&paths, "job").join("skills/work"));
        folder(&project_dir(&paths, "roblox").join("skills/luau"));
        fs::create_dir_all(root.join("home/Pro")).unwrap();

        let got = effective(&paths, "pro", &root.join("home/Pro"));
        assert_eq!(got.zone.as_deref(), Some("job"));
        assert_eq!(find(&got, Kind::Skill, "work", &project("job")), &State::Given);
        let elsewhere = effective(&paths, "pro", &root.join("home/Roblox"));
        assert!(elsewhere.items.iter().all(|item| !matches!(item.origin, Origin::Project(_))), "{:?}", elsewhere.items);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn each_project_tells_its_folder_parent_and_what_each_agent_gets() {
        let (root, paths) = setup("projects", &[("me", Agent::ClaudeCode), ("cx", Agent::Codex)]);
        folder(&project_dir(&paths, "roblox").join("skills/luau"));
        folder(&project_dir(&paths, "roblox").join("skills/shared"));
        folder(&project_dir(&paths, "game").join("skills/shared"));
        write(&project_dir(&paths, "roblox").join(MCP_FILE), r#"{"studio": {"command": "s"}}"#);
        fs::create_dir_all(project_dir(&paths, "roblox").join("plugins/theme")).unwrap();
        zone(&root, "pro", "directory: ~/Pro\naccounts: pro");

        let views = projects(&paths);

        assert_eq!(views.iter().map(|view| view.zone.as_str()).collect::<Vec<_>>(), ["game", "pro", "roblox"]);
        let game = &views[0];
        assert_eq!(game.folders, ["~/Roblox/game"]);
        assert_eq!(game.parent.as_deref(), Some("roblox"));
        assert_eq!(game.items[0].covers.as_deref(), Some("roblox"), "game's shared covers roblox's");
        assert_eq!(views[1].accounts, ["pro"]);
        assert!(views[1].items.is_empty());
        let roblox = &views[2];
        assert_eq!(roblox.parent, None);
        let reach = |name: &str| &roblox.items.iter().find(|item| item.name == name).unwrap().reach;
        assert_eq!(reach("luau"), &Reach { claude: Some(State::Given), codex: Some(State::Given), opencode: None });
        assert_eq!(reach("studio").codex, Some(State::NeedsTrust));
        assert!(matches!(&reach("theme").codex, Some(State::Blocked(_))));
        assert_eq!(reach("theme").claude, Some(State::Given));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn each_group_tells_its_members_and_the_program_each_runs() {
        let (root, paths) = setup("groups-view", &[("me", Agent::ClaudeCode), ("cx", Agent::Codex)]);
        groups::update(&paths, |groups| groups.remove(groups::ALL, registry::DEFAULT_ACCOUNT)?.create("solo", true)?.add("solo", registry::DEFAULT_ACCOUNT)).unwrap();
        let views = groups(&paths).unwrap();
        let all_view = views.iter().find(|view| view.name == groups::ALL).unwrap();
        assert!(!all_view.closed);
        assert!(all_view.members.contains(&Member { name: "cx".into(), agent: Agent::Codex }));
        let solo = views.iter().find(|view| view.name == "solo").unwrap();
        assert!(solo.closed);
        assert_eq!(solo.members, [Member { name: registry::DEFAULT_ACCOUNT.into(), agent: Agent::ClaudeCode }]);
        assert_eq!(
            serde_json::to_value(solo).unwrap(),
            json!({ "name": "solo", "closed": true, "members": [{ "name": "default", "agent": "claude-code" }] })
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_folder_of_a_zone_counts_and_the_worst_wins() {
        let (root, paths) = setup("two-folders", &[("me", Agent::ClaudeCode), ("cx", Agent::Codex)]);
        zone(&root, "multi", "directory: ~/A, ~/B");
        write(&project_dir(&paths, "multi").join(MCP_FILE), r#"{"studio": {"command": "s"}}"#);
        write(&root.join("home/B/.codex/config.toml"), "[mcp_servers.mine]\n");
        fs::create_dir_all(root.join("home/A")).unwrap();
        let views = projects(&paths);
        let multi = views.iter().find(|view| view.zone == "multi").unwrap();
        assert!(matches!(&multi.items[0].reach.codex, Some(State::Blocked(reason)) if reason.starts_with("in ~/B:")), "{:?}", multi.items[0].reach);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_reserved_to_no_claude_account_gives_claude_nothing() {
        let (root, paths) = setup("reserved-codex", &[("me", Agent::ClaudeCode), ("cx", Agent::Codex)]);
        zone(&root, "job", "directory: ~/Job\naccounts: cx");
        folder(&project_dir(&paths, "job").join("skills/work"));
        let views = projects(&paths);
        let job = views.iter().find(|view| view.zone == "job").unwrap();
        assert!(matches!(&job.items[0].reach.claude, Some(State::Blocked(_))));
        assert_eq!(job.items[0].reach.codex, Some(State::Given));
        zone(&root, "job", "directory: ~/Job\naccounts: cx, me");
        let views = projects(&paths);
        assert_eq!(views.iter().find(|view| view.zone == "job").unwrap().items[0].reach.claude, Some(State::Given));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_shape_given_to_the_page_is_fixed() {
        let item = Item { kind: Kind::Mcp, name: "docs".into(), origin: Origin::Memory("all".into()), state: State::Shadowed(Origin::Project("game".into())) };
        assert_eq!(serde_json::to_value(&item).unwrap(), json!({ "kind": "mcp", "name": "docs", "origin": { "memory": "all" }, "state": { "shadowed": { "project": "game" } } }));
        let effective = Effective { agent: Agent::Codex, zone: None, items: Vec::new(), warnings: Vec::new() };
        assert_eq!(serde_json::to_value(&effective).unwrap(), json!({ "agent": "codex", "zone": null, "items": [], "warnings": [] }));
        assert_eq!(serde_json::to_value(State::NeedsTrust).unwrap(), json!("needs-trust"));
        let project = ProjectView {
            zone: "game".into(),
            folders: vec!["~/Roblox/game".into()],
            parent: Some("roblox".into()),
            accounts: Vec::new(),
            sandbox: false,
            items: vec![ProjectItem {
                kind: Kind::Skill,
                name: "shared".into(),
                covers: Some("roblox".into()),
                reach: Reach { claude: Some(State::Given), codex: Some(State::Blocked("no".into())), opencode: None },
            }],
            warnings: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(&project).unwrap(),
            json!({ "zone": "game", "folders": ["~/Roblox/game"], "parent": "roblox", "accounts": [],
                "sandbox": false, "warnings": [],
                "items": [{ "kind": "skill", "name": "shared", "covers": "roblox", "reach": { "claude": "given", "codex": { "blocked": "no" }, "opencode": null } }] })
        );
    }
}
