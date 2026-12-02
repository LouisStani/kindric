//! What kindric adds to a session of an account started in a folder, item by item, with where
//! each comes from and whether the session gets it: the skills, MCP servers and mods of its
//! groups, the MCP servers its group neighbours share, the skills of its memory zone, and what its
//! projects give. What the agent reads by itself (plugins the user installed, `~/.codex/skills`…)
//! is not described. It reads the same choices as the launch, through the same functions: the
//! page that shows it cannot tell another story than the session lives.

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::agent::{self, Agent};
use crate::codex_project::{self, Spot, agent_accounts, refused, spot};
use crate::groups;
use crate::mcp;
use crate::memory::{Holder, Memory, Reader};
use crate::opencode_project;
use crate::paths::Paths;
use crate::project_skills;
use crate::projects::{self, project_dir};
use crate::registry;
use crate::shared;

const MCP_FILE: &str = ".mcp.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Skill,
    Mcp,
    Mod,
}

/// Where an item comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Group(String),
    /// An MCP server another account of a shared group gives (Claude Code only).
    Neighbor(String),
    Project(String),
    /// The memory zone, through its `skills.md` (Claude Code only).
    Memory(String),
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
            // The implicit `default` gets neither groups nor shared servers, as its launch.
            if registered {
                claude_groups(paths, account, &mut out);
                neighbors(paths, account, &mut out);
            }
            if let (Some(memory), Some(home)) = (&memory, paths.home()) {
                memory_skills(memory, home, directory, Reader { account, closed }, &mut out);
            }
            claude_projects(paths, account, directory, &mut out);
        },
        Agent::Codex | Agent::OpenCode => {
            agent_groups(paths, account, &mut out);
            if let (Some(memory), Some(home)) = (&memory, paths.home()) {
                if let Ok(lookup) = memory.zone_for(directory, home, Reader { account, closed }) {
                    out.zone = lookup.zone.map(|zone| zone.name);
                }
                agent_projects(paths, memory, home, directory, Reader { account, closed }, agent, &mut out);
            }
        },
    }
    out
}

impl Effective {
    fn push(&mut self, kind: Kind, name: impl Into<String>, origin: Origin, state: State) {
        self.items.push(Item { kind, name: name.into(), origin, state });
    }

    /// Given, or shadowed by the first item of that kind and name already given.
    fn push_first(&mut self, kind: Kind, name: &str, origin: Origin) {
        let first = self
            .items
            .iter()
            .find(|item| item.kind == kind && item.name == name && item.state == State::Given)
            .map(|item| item.origin.clone());
        let state = first.map_or(State::Given, State::Shadowed);
        self.push(kind, name, origin, state);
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

/// Each group is a plugin of its own: its skills and servers carry its name and never clash.
fn claude_groups(paths: &Paths, account: &str, out: &mut Effective) {
    let groups = match groups::load(paths) {
        Ok(groups) => groups,
        Err(error) => return out.warnings.push(format!("groups not read: {error}")),
    };
    for group in groups.groups_of(account) {
        let dir = groups::group_dir(paths, &group.name);
        let origin = || Origin::Group(group.name.clone());
        for skill in folder_names(&dir.join("skills")) {
            out.push(Kind::Skill, skill, origin(), State::Given);
        }
        match servers_in(&dir) {
            Ok(servers) => servers.keys().for_each(|server| out.push(Kind::Mcp, server.clone(), origin(), State::Given)),
            Err(error) => out.warnings.push(format!("MCP servers of the group {} left out: {error}", group.name)),
        }
        for name in folder_names(&dir.join(groups::MODS)) {
            out.push(Kind::Mod, name, origin(), State::Given);
        }
    }
}

/// Codex links the skills of `~/.codex/skills` before those of the groups: one of the same name
/// leaves the group's out. The reason, when so.
fn codex_own_skill(paths: &Paths, agent: Agent, skill: &str) -> Option<String> {
    let own = paths.codex_root()?.join("skills").join(skill);
    (agent == Agent::Codex && own.exists()).then(|| format!("~/.codex/skills has a skill named {skill}, which comes first"))
}

/// Codex and OpenCode get the skills of the groups as links, the first of a name winning, and
/// their servers named `<group>-<server>`, without those they cannot run.
fn agent_groups(paths: &Paths, account: &str, out: &mut Effective) {
    let groups = match groups::load(paths) {
        Ok(groups) => groups,
        Err(error) => return out.warnings.push(format!("groups not read: {error}")),
    };
    for group in groups.groups_of(account) {
        let dir = groups::group_dir(paths, &group.name);
        for skill in folder_names(&dir.join("skills")) {
            match codex_own_skill(paths, out.agent, &skill) {
                Some(reason) => out.push(Kind::Skill, skill, Origin::Group(group.name.clone()), State::Blocked(reason)),
                None => out.push_first(Kind::Skill, &skill, Origin::Group(group.name.clone())),
            }
        }
        let servers = match servers_in(&dir) {
            Ok(servers) => servers,
            Err(error) => {
                out.warnings.push(format!("MCP servers of the group {} left out: {error}", group.name));
                continue;
            },
        };
        for (name, config) in &servers {
            let state = match groups::server(&group.name, name, config, &dir.to_string_lossy()) {
                Ok(_) => State::Given,
                Err(reason) => State::Blocked(reason),
            };
            out.push(Kind::Mcp, name.clone(), Origin::Group(group.name.clone()), state);
        }
    }
}

fn neighbors(paths: &Paths, account: &str, out: &mut Effective) {
    match mcp::neighbor_servers(paths, account) {
        Ok(Some((found, warnings))) => {
            out.warnings.extend(warnings);
            // A group's servers live in its plugin, under its name: only another neighbour's server
            // of the same name comes first.
            for neighbor in found {
                let first = out
                    .items
                    .iter()
                    .find(|item| item.kind == Kind::Mcp && item.name == neighbor.server && item.state == State::Given && matches!(item.origin, Origin::Neighbor(_)))
                    .map(|item| item.origin.clone());
                out.push(Kind::Mcp, neighbor.server, Origin::Neighbor(neighbor.account), first.map_or(State::Given, State::Shadowed));
            }
        },
        Ok(None) => out.warnings.push(format!("MCP servers of the other accounts not shared: the .claude.json of {account} cannot be read")),
        Err(error) => out.warnings.push(format!("MCP servers of the other accounts not read: {error}")),
    }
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

/// The projects as the plugin `project` and the mods, the deepest first winning a name.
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
        for name in folder_names(&dir.join(groups::MODS)) {
            push_project(out, Kind::Mod, &name, zone);
        }
    }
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
/// its folder: each skill and server with its state. A project gives these agents no mod.
fn agent_items(paths: &Paths, holder: &Holder, agent: Agent) -> (Vec<Item>, Vec<String>) {
    let readers_of_skills = agent_accounts(paths, &[Agent::Codex, Agent::OpenCode]).unwrap_or_default();
    let readers_of_servers = agent_accounts(paths, &[agent]).unwrap_or_default();
    let source = project_dir(paths, &holder.zone);
    let origin = || Origin::Project(holder.zone.clone());
    let mut items = Vec::new();
    for skill in folder_names(&source.join("skills")) {
        let state = link_state(holder, &readers_of_skills, &project_skills::skill_link(&holder.folder, &skill), |link| {
            project_skills::is_ours(link, &source.join("skills"))
        });
        items.push(Item { kind: Kind::Skill, name: skill, origin: origin(), state });
    }
    let servers = match servers_in(&source) {
        Ok(servers) => servers,
        Err(error) => return (items, vec![format!("MCP servers of the project {} left out: {error}", holder.zone)]),
    };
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
    (items, Vec::new())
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
/// the accounts it is reserved to (none: every account outside closed groups) and what it gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectView {
    pub zone: String,
    pub folders: Vec<String>,
    pub parent: Option<String>,
    pub accounts: Vec<String>,
    pub items: Vec<ProjectItem>,
    pub warnings: Vec<String>,
}

/// A member of a group and the program it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Member {
    pub name: String,
    pub agent: Agent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GroupItem {
    pub kind: Kind,
    pub name: String,
    pub reach: Reach,
}

/// A group for the page: open or closed, its members, and what it gives each agent among them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GroupView {
    pub name: String,
    pub closed: bool,
    pub members: Vec<Member>,
    pub items: Vec<GroupItem>,
    pub warnings: Vec<String>,
}

/// Every group, in its order, with what it gives the agents its members run. Claude Code gets the
/// group folder as a plugin; Codex and OpenCode get its skills and the servers they can run, never
/// its mods. The implicit `default` gets nothing from its groups yet, as its launch.
pub fn groups(paths: &Paths) -> io::Result<Vec<GroupView>> {
    let loaded = groups::load(paths).map_err(|error| io::Error::other(error.to_string()))?;
    let registered = registry::list_accounts(paths).unwrap_or_default();
    let mut views = Vec::new();
    for group in &loaded.groups {
        let members: Vec<Member> = group
            .members
            .iter()
            .map(|name| {
                let agent = if registered.contains(name) { agent::read(&paths.account_dir(name)).unwrap_or_default() } else { Agent::ClaudeCode };
                Member { name: name.clone(), agent }
            })
            .collect();
        // The implicit `default` gets nothing from its groups at launch: it does not count.
        let runs = |agent: Agent| members.iter().any(|member| member.agent == agent && registered.contains(&member.name));
        let dir = groups::group_dir(paths, &group.name);
        let reach = |claude: State, others: State| Reach {
            claude: runs(Agent::ClaudeCode).then_some(claude),
            codex: runs(Agent::Codex).then(|| others.clone()),
            opencode: runs(Agent::OpenCode).then(|| others.clone()),
        };
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        for skill in folder_names(&dir.join("skills")) {
            let mut item_reach = reach(State::Given, State::Given);
            if let (Some(_), Some(reason)) = (&item_reach.codex, codex_own_skill(paths, Agent::Codex, &skill)) {
                item_reach.codex = Some(State::Blocked(reason));
            }
            items.push(GroupItem { kind: Kind::Skill, name: skill, reach: item_reach });
        }
        match servers_in(&dir) {
            Ok(servers) => {
                for (name, config) in &servers {
                    let others = match groups::server(&group.name, name, config, &dir.to_string_lossy()) {
                        Ok(_) => State::Given,
                        Err(reason) => State::Blocked(reason),
                    };
                    items.push(GroupItem { kind: Kind::Mcp, name: name.clone(), reach: reach(State::Given, others) });
                }
            },
            Err(error) => warnings.push(format!("MCP servers left out: {error}")),
        }
        for name in folder_names(&dir.join(groups::MODS)) {
            items.push(GroupItem { kind: Kind::Mod, name, reach: reach(State::Given, State::Blocked("a group gives no mod to this agent".into())) });
        }
        views.push(GroupView { name: group.name.clone(), closed: group.closed, members, items, warnings });
    }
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
        for name in folder_names(&source.join(groups::MODS)) {
            let blocked = || Some(State::Blocked("a project gives no mod to this agent".into()));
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
        views.push(ProjectView { zone, folders: folders.iter().map(|folder| tilde(folder, home)).collect(), parent, accounts, items, warnings });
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
    fn a_claude_session_gets_its_groups_neighbours_zone_and_projects_with_their_origin() {
        let (root, paths) = setup("claude", &[("me", Agent::ClaudeCode), ("friend", Agent::ClaudeCode)]);
        let all = groups::group_dir(&paths, groups::ALL);
        folder(&all.join("skills/review"));
        write(&all.join(MCP_FILE), r#"{"mcpServers": {"docs": {"type": "http", "url": "https://a"}}}"#);
        fs::create_dir_all(all.join("plugins/theme")).unwrap();
        write(&paths.account_dir("friend").join(".claude.json"), r#"{"mcpServers": {"db": {"command": "db"}}}"#);
        write(&root.join("home/.kindric/memory/projets/game/skills.md"), "rust\nmissing\n");
        folder(&root.join("home/.kindric/memory/skills/rust"));
        folder(&project_dir(&paths, "roblox").join("skills/luau"));
        folder(&project_dir(&paths, "roblox").join("skills/shared"));
        folder(&project_dir(&paths, "game").join("skills/shared"));
        fs::create_dir_all(project_dir(&paths, "game").join("plugins/tools")).unwrap();

        let got = effective(&paths, "me", &root.join("home/Roblox/game/src"));

        assert_eq!(got.agent, Agent::ClaudeCode);
        assert_eq!(got.zone.as_deref(), Some("game"));
        let all_group = Origin::Group(groups::ALL.into());
        assert_eq!(find(&got, Kind::Skill, "review", &all_group), &State::Given);
        assert_eq!(find(&got, Kind::Mcp, "docs", &all_group), &State::Given);
        assert_eq!(find(&got, Kind::Mod, "theme", &all_group), &State::Given);
        assert_eq!(find(&got, Kind::Mcp, "db", &Origin::Neighbor("friend".into())), &State::Given);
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
        write(&project_dir(&paths, "roblox").join(MCP_FILE), r#"{"studio": {"command": "s"}}"#);
        let directory = root.join("home/Roblox/game/src");

        let got = effective(&paths, "me", &directory);
        let (args, _) = projects::plugin_args(&paths, "me", &directory);

        let given = |kind: Kind| -> Vec<String> {
            let mut names: Vec<String> =
                got.items.iter().filter(|item| item.kind == kind && item.state == State::Given && matches!(item.origin, Origin::Project(_))).map(|item| item.name.clone()).collect();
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
        let mut launched_mods: Vec<String> =
            args.chunks(2).skip(1).map(|pair| Path::new(&pair[1]).file_name().unwrap().to_string_lossy().into_owned()).collect();
        launched_mods.sort();
        assert_eq!(given(Kind::Mod), launched_mods);
        assert_eq!(args.iter().filter(|arg| *arg == &OsString::from("--plugin-dir")).count(), 3);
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
    fn a_closed_account_gets_only_the_zone_that_names_it_and_no_neighbour_outside_its_group() {
        let (root, paths) = setup("closed", &[("pro", Agent::ClaudeCode), ("me", Agent::ClaudeCode)]);
        groups::update(&paths, |groups| groups.remove(groups::ALL, "pro")?.create("work", true)?.add("work", "pro")).unwrap();
        write(&paths.account_dir("me").join(".claude.json"), r#"{"mcpServers": {"db": {"command": "db"}}}"#);
        zone(&root, "job", "directory: ~/Pro\naccounts: pro");
        folder(&project_dir(&paths, "job").join("skills/work"));
        folder(&project_dir(&paths, "roblox").join("skills/luau"));
        fs::create_dir_all(root.join("home/Pro")).unwrap();

        let got = effective(&paths, "pro", &root.join("home/Pro"));
        assert_eq!(got.zone.as_deref(), Some("job"));
        assert_eq!(find(&got, Kind::Skill, "work", &project("job")), &State::Given);
        assert!(got.items.iter().all(|item| !matches!(item.origin, Origin::Neighbor(_))));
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
    fn each_group_tells_its_members_and_what_each_of_their_agents_gets() {
        let (root, paths) = setup("groups-view", &[("me", Agent::ClaudeCode), ("cx", Agent::Codex)]);
        let all = groups::group_dir(&paths, groups::ALL);
        folder(&all.join("skills/review"));
        write(&all.join(MCP_FILE), r#"{"docs": {"type": "http", "url": "u"}, "old": {"type": "sse", "url": "u"}}"#);
        fs::create_dir_all(all.join("plugins/theme")).unwrap();

        let views = groups(&paths).unwrap();

        let all_view = views.iter().find(|view| view.name == groups::ALL).unwrap();
        assert!(!all_view.closed);
        assert!(all_view.members.contains(&Member { name: "cx".into(), agent: Agent::Codex }));
        let reach = |name: &str| &all_view.items.iter().find(|item| item.name == name).unwrap().reach;
        assert_eq!(reach("review"), &Reach { claude: Some(State::Given), codex: Some(State::Given), opencode: None });
        assert_eq!(reach("docs").codex, Some(State::Given));
        assert!(matches!(&reach("old").codex, Some(State::Blocked(reason)) if reason.contains("SSE")));
        assert_eq!(reach("old").claude, Some(State::Given));
        assert!(matches!(&reach("theme").codex, Some(State::Blocked(_))));
        groups::update(&paths, |groups| groups.create("solo", false)?.add("solo", registry::DEFAULT_ACCOUNT)).unwrap();
        folder(&groups::group_dir(&paths, "solo").join("skills/lonely"));
        let views = groups(&paths).unwrap();
        let solo = views.iter().find(|view| view.name == "solo").unwrap();
        assert_eq!(solo.items[0].reach, Reach { claude: None, codex: None, opencode: None }, "the implicit default gets nothing from its groups");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_neighbour_s_server_is_given_beside_a_group_s_of_the_same_name() {
        let (root, paths) = setup("neighbour-group", &[("me", Agent::ClaudeCode), ("friend", Agent::ClaudeCode)]);
        write(&groups::group_dir(&paths, groups::ALL).join(MCP_FILE), r#"{"docs": {"command": "d"}}"#);
        write(&paths.account_dir("friend").join(".claude.json"), r#"{"mcpServers": {"docs": {"command": "d2"}}}"#);
        let got = effective(&paths, "me", &root.join("home"));
        assert_eq!(find(&got, Kind::Mcp, "docs", &Origin::Neighbor("friend".into())), &State::Given);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_codex_skill_of_its_own_leaves_out_the_group_s_of_the_same_name() {
        let (root, paths) = setup("codex-own-skill", &[("cx", Agent::Codex)]);
        folder(&groups::group_dir(&paths, groups::ALL).join("skills/review"));
        folder(&groups::group_dir(&paths, groups::ALL).join("skills/other"));
        folder(&root.join("home/.codex/skills/review"));
        let got = effective(&paths, "cx", &root.join("home"));
        let all = Origin::Group(groups::ALL.into());
        assert!(matches!(find(&got, Kind::Skill, "review", &all), State::Blocked(reason) if reason.contains(".codex/skills")));
        assert_eq!(find(&got, Kind::Skill, "other", &all), &State::Given);
        let views = groups(&paths).unwrap();
        let review = views[0].items.iter().find(|item| item.name == "review").unwrap();
        assert!(matches!(&review.reach.codex, Some(State::Blocked(_))));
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
        let item = Item { kind: Kind::Mcp, name: "docs".into(), origin: Origin::Group("all".into()), state: State::Shadowed(Origin::Project("game".into())) };
        assert_eq!(serde_json::to_value(&item).unwrap(), json!({ "kind": "mcp", "name": "docs", "origin": { "group": "all" }, "state": { "shadowed": { "project": "game" } } }));
        let effective = Effective { agent: Agent::Codex, zone: None, items: Vec::new(), warnings: Vec::new() };
        assert_eq!(serde_json::to_value(&effective).unwrap(), json!({ "agent": "codex", "zone": null, "items": [], "warnings": [] }));
        assert_eq!(serde_json::to_value(State::NeedsTrust).unwrap(), json!("needs-trust"));
        let project = ProjectView {
            zone: "game".into(),
            folders: vec!["~/Roblox/game".into()],
            parent: Some("roblox".into()),
            accounts: Vec::new(),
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
            json!({ "zone": "game", "folders": ["~/Roblox/game"], "parent": "roblox", "accounts": [], "warnings": [],
                "items": [{ "kind": "skill", "name": "shared", "covers": "roblox", "reach": { "claude": "given", "codex": { "blocked": "no" }, "opencode": null } }] })
        );
    }
}
