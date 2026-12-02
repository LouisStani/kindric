//! Groups of accounts (since 3.0.0), kept in `groups.json`. An open group adds up with the other
//! groups of its members. A closed group keeps its members out of every other group: they are
//! what the isolated accounts of 2.x were. `all` always exists and every new account joins it.
//!
//! Without `groups.json`, the groups are worked out from the account list and the old `isolated`
//! list, and nothing is written: only a command that changes a group writes the file.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Result, fail};
use crate::files;
use crate::paths::Paths;
use crate::registry;

/// The group every new account joins.
pub const ALL: &str = "all";

/// Names of the plugins kindric already passes to Claude Code (the memory, kindric's own, the
/// projects'): a group folder is a plugin of the group's name, so these would clash.
const RESERVED: [&str; 3] = ["memory", "kindric", crate::projects::PLUGIN_NAME];

/// The plugin manifest that makes a group folder a plugin, in `.claude-plugin/`.
const MANIFEST: &str = "plugin.json";

/// Inside a group folder, one plugin per folder: the mods of the group.
pub(crate) const MODS: &str = "plugins";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Groups {
    pub groups: Vec<Group>,
}

impl Groups {
    /// The groups of 2.x: `all` holds `default` and every account not isolated, and each isolated
    /// account has a closed group of its own name.
    pub fn from_legacy(accounts: &[String], isolated: &[String]) -> Self {
        let mut members = vec![registry::DEFAULT_ACCOUNT.to_string()];
        members.extend(accounts.iter().cloned());
        members.retain(|member| !isolated.contains(member));
        members.dedup();
        let mut groups = Self { groups: vec![Group { name: ALL.to_string(), closed: false, members }] };
        for account in isolated {
            if groups.is_closed_member(account) {
                continue;
            }
            let name = if groups.find(account).is_some() { format!("{account}-closed") } else { account.clone() };
            groups.groups.push(Group { name, closed: true, members: vec![account.clone()] });
        }
        groups
    }

    fn with_all(mut self) -> Self {
        if self.find(ALL).is_none() {
            self.groups.insert(0, Group { name: ALL.to_string(), closed: false, members: Vec::new() });
        }
        self
    }

    fn find(&self, name: &str) -> Option<&Group> {
        self.groups.iter().find(|group| group.name == name)
    }

    fn require(&self, name: &str) -> Result<&Group> {
        match self.find(name) {
            Some(group) => Ok(group),
            None => fail(format!("no such group: {name} (see: kindric-accounts groups)")),
        }
    }

    fn changed(&self, name: &str, change: impl FnOnce(&mut Group)) -> Self {
        let mut next = self.clone();
        if let Some(group) = next.groups.iter_mut().find(|group| group.name == name) {
            change(group);
        }
        next
    }

    /// The groups `account` is a member of.
    pub fn groups_of(&self, account: &str) -> Vec<&Group> {
        self.groups.iter().filter(|group| group.members.iter().any(|member| member == account)).collect()
    }

    pub fn is_closed_member(&self, account: &str) -> bool {
        self.groups_of(account).iter().any(|group| group.closed)
    }

    /// Whether `a` and `b` are members of the same group, open or closed: they share their MCP
    /// servers, and an isolated account may read the folder of the other.
    pub fn share_group(&self, a: &str, b: &str) -> bool {
        self.groups
            .iter()
            .any(|group| group.members.iter().any(|member| member == a) && group.members.iter().any(|member| member == b))
    }

    /// Members of closed groups, each once, in the order of the groups.
    pub fn closed_members(&self) -> Vec<String> {
        let mut members: Vec<String> = Vec::new();
        for member in self.groups.iter().filter(|group| group.closed).flat_map(|group| &group.members) {
            if !members.contains(member) {
                members.push(member.clone());
            }
        }
        members
    }

    pub fn create(&self, name: &str, closed: bool) -> Result<Self> {
        registry::validate_new_name(name)?;
        if RESERVED.contains(&name) {
            return fail(format!("'{name}' is the name of a plugin of kindric: choose another name for the group"));
        }
        if self.find(name).is_some() {
            return fail(format!("group already exists: {name}"));
        }
        let mut next = self.clone();
        next.groups.push(Group { name: name.to_string(), closed, members: Vec::new() });
        Ok(next)
    }

    /// Refused while the group has members: deleting a closed group would let its members share
    /// with the others, which nobody asked for.
    pub fn delete(&self, name: &str) -> Result<Self> {
        if name == ALL {
            return fail(format!("the group {ALL} cannot be deleted: remove accounts from it instead"));
        }
        let group = self.require(name)?;
        if !group.members.is_empty() {
            return fail(format!(
                "group {name} still has members ({}): remove them first with kindric-accounts group remove {name} <account>",
                group.members.join(", ")
            ));
        }
        let mut next = self.clone();
        next.groups.retain(|group| group.name != name);
        Ok(next)
    }

    /// `account` must already be known to the caller: an account of the list, or `default`.
    pub fn add(&self, name: &str, account: &str) -> Result<Self> {
        let group = self.require(name)?;
        if group.members.iter().any(|member| member == account) {
            return Ok(self.clone());
        }
        let others: Vec<&Group> = self.groups_of(account);
        if let Some(closed) = others.iter().find(|other| other.closed) {
            return fail(format!(
                "{account} is in the closed group {}, so it can be in no other group: kindric-accounts group remove {} {account} first",
                closed.name, closed.name
            ));
        }
        if group.closed && !others.is_empty() {
            let names: Vec<&str> = others.iter().map(|other| other.name.as_str()).collect();
            return fail(format!(
                "{name} is a closed group, so its members can be in no other group, and {account} is in {}: remove it from them first",
                names.join(", ")
            ));
        }
        Ok(self.changed(name, |group| group.members.push(account.to_string())))
    }

    pub fn remove(&self, name: &str, account: &str) -> Result<Self> {
        self.require(name)?;
        Ok(self.changed(name, |group| group.members.retain(|member| member != account)))
    }

    pub fn set_closed(&self, name: &str, closed: bool) -> Result<Self> {
        let group = self.require(name)?;
        if closed {
            let shared: Vec<&String> = group.members.iter().filter(|member| self.groups_of(member).len() > 1).collect();
            if let Some(member) = shared.first() {
                return fail(format!(
                    "{member} is also in another group, and the members of a closed group can be in no other group: remove it from the others first"
                ));
            }
        }
        Ok(self.changed(name, |group| group.closed = closed))
    }

    /// The groups without `account`, removed from the account list.
    pub fn forget(&self, account: &str) -> Self {
        let mut next = self.clone();
        for group in &mut next.groups {
            group.members.retain(|member| member != account);
        }
        next
    }
}

fn parse(text: &str, paths: &Paths) -> Result<Groups> {
    match serde_json::from_str::<Groups>(text) {
        Ok(groups) => Ok(groups.with_all()),
        Err(error) => fail(format!("cannot read {}: {error}; fix it, or delete it to get the groups of 2.x back", paths.groups_file().display())),
    }
}

/// The groups: `groups.json`, else those of 2.x worked out from the account list and the
/// `isolated` list. Never writes.
pub fn load(paths: &Paths) -> Result<Groups> {
    let file = paths.groups_file();
    match fs::read_to_string(&file) {
        Ok(text) => parse(&text, paths),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(Groups::from_legacy(&registry::list_accounts(paths)?, &files::read_lines(&paths.isolated_file())?))
        },
        Err(error) => fail(format!("cannot read {}: {error}", file.display())),
    }
}

pub fn save(paths: &Paths, groups: &Groups) -> Result<()> {
    files::create_private_dir(&paths.config_dir)?;
    let text = serde_json::to_string_pretty(groups).map_err(|error| crate::Error(error.to_string()))?;
    let file = paths.groups_file();
    if let Err(error) = files::write_atomic(&file, &format!("{text}\n")) {
        return fail(format!("cannot write {}: {error}", file.display()));
    }
    Ok(())
}

/// Applies `change` to the groups and writes them when they changed. Returns the groups before
/// and after.
pub fn update(paths: &Paths, change: impl FnOnce(&Groups) -> Result<Groups>) -> Result<(Groups, Groups)> {
    let before = load(paths)?;
    let after = change(&before)?;
    if after != before || !paths.groups_file().exists() {
        save(paths, &after)?;
    }
    Ok((before, after))
}

pub fn group_dir(paths: &Paths, name: &str) -> PathBuf {
    paths.groups_dir().join(name)
}

fn manifest_of(dir: &std::path::Path) -> PathBuf {
    dir.join(".claude-plugin").join(MANIFEST)
}

/// Makes the folder of `name` a plugin of Claude Code, once: an existing manifest is left alone.
pub fn ensure_dir(paths: &Paths, name: &str) -> io::Result<PathBuf> {
    let dir = group_dir(paths, name);
    let manifest = manifest_of(&dir);
    if !manifest.exists() {
        files::create_private_dir(&dir.join(".claude-plugin"))?;
        files::write_atomic(&manifest, &format!("{}\n", serde_json::json!({ "name": name, "version": "0.0.0" })))?;
    }
    Ok(dir)
}

/// Creates the group and its folder. Returns the folder.
pub fn create_group(paths: &Paths, name: &str, closed: bool) -> Result<PathBuf> {
    update(paths, |groups| groups.create(name, closed))?;
    folder_of_new_group(paths, name)
}

fn folder_of_new_group(paths: &Paths, name: &str) -> Result<PathBuf> {
    match ensure_dir(paths, name) {
        Ok(dir) => Ok(dir),
        Err(error) => fail(format!("group {name} created, but not its folder {}: {error}", group_dir(paths, name).display())),
    }
}

/// Deletes the group, and its folder when it holds nothing but what kindric-accounts wrote.
/// Returns the folder when it was kept.
pub fn delete_group(paths: &Paths, name: &str) -> Result<Option<PathBuf>> {
    update(paths, |groups| groups.delete(name))?;
    Ok(remove_dir_if_ours(paths, name))
}

/// Takes back the folder of a deleted group when it holds nothing but its manifest. Returns the
/// folder when something of the user's keeps it: the group is no longer a plugin, its files stay.
fn remove_dir_if_ours(paths: &Paths, name: &str) -> Option<PathBuf> {
    let dir = group_dir(paths, name);
    let manifest = manifest_of(&dir);
    let _ = fs::remove_file(&manifest);
    let _ = fs::remove_dir(manifest.parent().unwrap_or(&dir));
    match fs::remove_dir(&dir) {
        Ok(()) => None,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some(dir),
    }
}

/// A change of the groups made by the page of kindric-desktop, under the rules of
/// `kindric-accounts group …`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum Change {
    /// Out of `from`, into `to`.
    Move { account: String, from: String, to: String },
    /// Into `to`, staying in its other groups.
    AlsoAdd { account: String, to: String },
    Remove { account: String, from: String },
    /// A new group holding `members`. Closed, it takes them out of their other groups.
    Create { name: String, closed: bool, members: Vec<String> },
    SetClosed { name: String, closed: bool },
    Delete { name: String },
}

impl Change {
    /// The groups after the change, or why it is refused. Nothing is written.
    pub fn apply(&self, groups: &Groups) -> Result<Groups> {
        match self {
            Self::Move { account, from, to } => {
                if !groups.require(from)?.members.contains(account) {
                    return fail(format!("{account} is not in group {from}"));
                }
                if from == to {
                    return Ok(groups.clone());
                }
                // Out first: a member of a closed group may then join an open one.
                groups.remove(from, account)?.add(to, account)
            },
            Self::AlsoAdd { account, to } => groups.add(to, account),
            Self::Remove { account, from } => groups.remove(from, account),
            Self::Create { name, closed, members } => {
                let mut next = groups.create(name, *closed)?;
                for member in members {
                    if *closed {
                        let others: Vec<String> = next.groups_of(member).iter().map(|group| group.name.clone()).collect();
                        for other in others {
                            next = next.remove(&other, member)?;
                        }
                    }
                    next = next.add(name, member)?;
                }
                Ok(next)
            },
            Self::SetClosed { name, closed } => groups.set_closed(name, *closed),
            Self::Delete { name } => groups.delete(name),
        }
    }

    fn accounts(&self) -> Vec<&str> {
        match self {
            Self::Move { account, .. } | Self::AlsoAdd { account, .. } | Self::Remove { account, .. } => vec![account.as_str()],
            Self::Create { members, .. } => members.iter().map(String::as_str).collect(),
            Self::SetClosed { .. } | Self::Delete { .. } => Vec::new(),
        }
    }
}

/// The groups before and after a change, and what to tell about their folders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Changed {
    pub before: Groups,
    pub after: Groups,
    pub notes: Vec<String>,
}

/// Applies `change` and writes the groups once, then makes the folder of a new group and takes
/// back that of a deleted one.
pub fn change(paths: &Paths, change: &Change) -> Result<Changed> {
    for account in change.accounts() {
        require_member(paths, account)?;
    }
    let (before, after) = update(paths, |groups| change.apply(groups))?;
    tidy_folders(paths, before, after)
}

/// Undoes a change: writes `previous` back while the groups are still `expected`, what the change
/// left. Refused when they changed since, so that nothing done in between is lost.
pub fn restore(paths: &Paths, expected: &Groups, previous: &Groups) -> Result<Changed> {
    let (before, after) = update(paths, |current| {
        if current == expected {
            Ok(previous.clone())
        } else {
            fail("the groups changed since (by kindric-accounts or another window): undo refused, change them again from the page")
        }
    })?;
    tidy_folders(paths, before, after)
}

fn tidy_folders(paths: &Paths, before: Groups, after: Groups) -> Result<Changed> {
    let mut notes = Vec::new();
    for group in after.groups.iter().filter(|group| before.find(&group.name).is_none()) {
        folder_of_new_group(paths, &group.name)?;
    }
    for group in before.groups.iter().filter(|group| after.find(&group.name).is_none()) {
        if let Some(dir) = remove_dir_if_ours(paths, &group.name) {
            notes.push(format!("the files of {} stay in {}: delete them yourself if you no longer need them", group.name, dir.display()));
        }
    }
    Ok(Changed { before, after, notes })
}

/// `--plugin-dir` for the folder of each group of `account`, and for the mods of the group when
/// it has some, so that its sessions get the skills, MCP servers and mods of their groups.
/// A problem costs the plugins and is a warning: the session still starts.
pub fn plugin_args(paths: &Paths, account: &str) -> (Vec<OsString>, Vec<String>) {
    let groups = match load(paths) {
        Ok(groups) => groups,
        Err(error) => return (Vec::new(), vec![format!("plugins of the groups not loaded: {error}")]),
    };
    let mut args = Vec::new();
    let mut warnings = Vec::new();
    for group in groups.groups_of(account) {
        let dir = match ensure_dir(paths, &group.name) {
            Ok(dir) => dir,
            Err(error) => {
                warnings.push(format!("plugin of the group {} not loaded: {}: {error}", group.name, group_dir(paths, &group.name).display()));
                continue;
            },
        };
        args.push(OsString::from("--plugin-dir"));
        args.push(dir.clone().into_os_string());
        let mods = dir.join(MODS);
        let has_mods = fs::read_dir(&mods).is_ok_and(|mut entries| entries.any(|entry| entry.is_ok_and(|entry| entry.path().is_dir())));
        if has_mods {
            args.push(OsString::from("--plugin-dir"));
            args.push(mods.into_os_string());
        }
    }
    (args, warnings)
}

/// How a server of a group is reached, as its `.mcp.json` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transport {
    Stdio { command: String, args: Vec<String>, env: BTreeMap<String, String> },
    Http { url: String, headers: BTreeMap<String, String> },
}

/// An MCP server of a group, for an agent that does not read the group's folder as a plugin
/// (Codex, OpenCode). `name` is `<group>-<server>`, so that two groups never clash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupServer {
    pub name: String,
    pub transport: Transport,
}

/// Where Claude Code puts the folder of the plugin, in a `.mcp.json` of a plugin.
const PLUGIN_ROOT: &str = "${CLAUDE_PLUGIN_ROOT}";

fn strings(value: Option<&serde_json::Value>, root: &str) -> Vec<String> {
    let items = value.and_then(serde_json::Value::as_array).map(Vec::as_slice).unwrap_or_default();
    items.iter().filter_map(serde_json::Value::as_str).map(|text| text.replace(PLUGIN_ROOT, root)).collect()
}

fn string_map(value: Option<&serde_json::Value>, root: &str) -> BTreeMap<String, String> {
    let Some(entries) = value.and_then(serde_json::Value::as_object) else {
        return BTreeMap::new();
    };
    entries.iter().filter_map(|(key, value)| Some((key.clone(), value.as_str()?.replace(PLUGIN_ROOT, root)))).collect()
}

/// One server of a `.mcp.json`, or why it is left out.
pub(crate) fn server(group: &str, name: &str, config: &serde_json::Value, root: &str) -> std::result::Result<GroupServer, String> {
    let kind = config.get("type").and_then(serde_json::Value::as_str).unwrap_or("stdio");
    let text = |key: &str| config.get(key).and_then(serde_json::Value::as_str).map(|text| text.replace(PLUGIN_ROOT, root));
    let transport = match (kind, text("command"), text("url")) {
        ("stdio", Some(command), _) => Transport::Stdio { command, args: strings(config.get("args"), root), env: string_map(config.get("env"), root) },
        ("http", _, Some(url)) => Transport::Http { url, headers: string_map(config.get("headers"), root) },
        ("sse", _, _) => return Err(format!("server {name} of the group {group} uses SSE, which Codex and OpenCode do not take from a group: left out")),
        _ => return Err(format!("server {name} of the group {group} has no command or url: left out")),
    };
    Ok(GroupServer { name: format!("{group}-{name}"), transport })
}

/// The servers of `text`, the `.mcp.json` of `group` in `root`: `{"mcpServers": {...}}`, or the
/// servers themselves at the top, as Claude Code takes both.
fn parse_servers(group: &str, text: &str, root: &str) -> (Vec<GroupServer>, Vec<String>) {
    let parsed: serde_json::Value = match serde_json::from_str(text) {
        Ok(parsed) => parsed,
        Err(error) => return (Vec::new(), vec![format!("MCP servers of the group {group} left out: .mcp.json: {error}")]),
    };
    let servers = parsed.get("mcpServers").unwrap_or(&parsed);
    let Some(servers) = servers.as_object() else {
        return (Vec::new(), vec![format!("MCP servers of the group {group} left out: .mcp.json holds no servers")]);
    };
    let mut found = Vec::new();
    let mut warnings = Vec::new();
    for (name, config) in servers {
        match server(group, name, config, root) {
            Ok(server) => found.push(server),
            Err(warning) => warnings.push(warning),
        }
    }
    (found, warnings)
}

/// The MCP servers of the groups of `account`, from the `.mcp.json` of each group folder, for
/// Codex and OpenCode. A group without one has none; a problem is a warning.
pub fn mcp_servers(paths: &Paths, account: &str) -> (Vec<GroupServer>, Vec<String>) {
    let groups = match load(paths) {
        Ok(groups) => groups,
        Err(error) => return (Vec::new(), vec![format!("MCP servers of the groups not loaded: {error}")]),
    };
    let mut servers = Vec::new();
    let mut warnings = Vec::new();
    for group in groups.groups_of(account) {
        let dir = group_dir(paths, &group.name);
        let text = match fs::read_to_string(dir.join(".mcp.json")) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                warnings.push(format!("MCP servers of the group {} left out: {error}", group.name));
                continue;
            },
        };
        let (found, problems) = parse_servers(&group.name, &text, &dir.to_string_lossy());
        servers.extend(found);
        warnings.extend(problems);
    }
    (servers, warnings)
}

/// The skill folders of the groups of `account`, `<group>/skills/<skill>`, for Codex and OpenCode,
/// in the order of the groups.
pub fn skill_dirs(paths: &Paths, account: &str) -> Vec<PathBuf> {
    let Ok(groups) = load(paths) else {
        return Vec::new();
    };
    groups.groups_of(account).iter().flat_map(|group| crate::shared::skills_in(&group_dir(paths, &group.name).join("skills"))).collect()
}

/// Refuses a member that is neither an account of the list nor `default`.
pub fn require_member(paths: &Paths, account: &str) -> Result<()> {
    if account == registry::DEFAULT_ACCOUNT {
        return Ok(());
    }
    registry::require_existing_account(paths, account)
}

/// Puts a new account in `all`, once `groups.json` exists; before, `all` already counts it.
pub fn join_all(paths: &Paths, account: &str) -> Result<()> {
    if !paths.groups_file().exists() {
        return Ok(());
    }
    update(paths, |groups| groups.add(ALL, account)).map(|_| ())
}

/// Takes a removed account out of every group, once `groups.json` exists.
pub fn forget(paths: &Paths, account: &str) -> Result<()> {
    if !paths.groups_file().exists() {
        return Ok(());
    }
    update(paths, |groups| Ok(groups.forget(account))).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;
    use std::path::PathBuf;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_string()).collect()
    }

    fn group(name: &str, closed: bool, members: &[&str]) -> Group {
        Group { name: name.to_string(), closed, members: names(members) }
    }

    fn setup(label: &str, accounts: &[&str], isolated: &[&str]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(label);
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        fs::create_dir_all(&paths.config_dir).unwrap();
        for account in accounts {
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        for account in isolated {
            files::append_line(&paths.isolated_file(), account).unwrap();
        }
        (root, paths)
    }

    #[test]
    fn the_groups_of_2x_put_each_isolated_account_in_a_closed_group_of_its_own() {
        let groups = Groups::from_legacy(&names(&["louis", "pro", "joe"]), &names(&["pro", "default"]));
        assert_eq!(groups.groups, vec![
            group(ALL, false, &["louis", "joe"]),
            group("pro", true, &["pro"]),
            group("default", true, &["default"]),
        ]);
        assert_eq!(groups.closed_members(), ["pro", "default"]);
    }

    #[test]
    fn an_isolated_account_named_all_gets_another_group_name() {
        let groups = Groups::from_legacy(&names(&["all"]), &names(&["all"]));
        assert_eq!(groups.groups[1], group("all-closed", true, &["all"]));
    }

    #[test]
    fn a_member_of_a_closed_group_joins_no_other_group() {
        let groups = Groups::from_legacy(&names(&["louis", "pro"]), &names(&["pro"]));
        let error = groups.add(ALL, "pro").unwrap_err().0;
        assert!(error.contains("closed group pro"), "{error}");
        let error = groups.add("pro", "louis").unwrap_err().0;
        assert!(error.contains("closed group") && error.contains("all"), "{error}");
        let work = groups.create("work", true).unwrap();
        assert!(work.add("work", "louis").is_err());
        let moved = work.remove(ALL, "louis").unwrap().add("work", "louis").unwrap();
        assert_eq!(moved.closed_members(), ["pro", "louis"]);
    }

    #[test]
    fn open_groups_add_up() {
        let groups = Groups::from_legacy(&names(&["louis", "try"]), &[]);
        let bench = groups.create("bench", false).unwrap().add("bench", "try").unwrap();
        let of_try: Vec<&str> = bench.groups_of("try").iter().map(|group| group.name.as_str()).collect();
        assert_eq!(of_try, [ALL, "bench"]);
        assert!(bench.closed_members().is_empty());
        assert_eq!(bench.add("bench", "try").unwrap(), bench, "adding twice changes nothing");
    }

    #[test]
    fn closing_a_group_whose_member_is_elsewhere_is_refused() {
        let groups = Groups::from_legacy(&names(&["louis"]), &[]).create("bench", false).unwrap().add("bench", "louis").unwrap();
        let error = groups.set_closed("bench", true).unwrap_err().0;
        assert!(error.starts_with("louis is also in another group"), "{error}");
        let alone = groups.remove(ALL, "louis").unwrap().set_closed("bench", true).unwrap();
        assert!(alone.is_closed_member("louis"));
        assert!(!alone.set_closed("bench", false).unwrap().is_closed_member("louis"));
    }

    #[test]
    fn only_an_empty_group_other_than_all_is_deleted() {
        let groups = Groups::from_legacy(&names(&["louis", "pro"]), &names(&["pro"]));
        assert!(groups.delete(ALL).unwrap_err().0.contains("cannot be deleted"));
        assert!(groups.delete("pro").unwrap_err().0.contains("still has members (pro)"));
        assert!(groups.delete("nope").unwrap_err().0.starts_with("no such group: nope"));
        let emptied = groups.remove("pro", "pro").unwrap().delete("pro").unwrap();
        assert_eq!(emptied.groups.len(), 1);
        assert!(groups.create("pro", false).unwrap_err().0.contains("already exists"));
        assert!(groups.create("Bad", false).is_err());
    }

    #[test]
    fn loading_without_the_file_writes_nothing_and_the_first_change_writes_it() {
        let (root, paths) = setup("groups-load", &["louis", "pro"], &["pro"]);
        let loaded = load(&paths).unwrap();
        assert_eq!(loaded.closed_members(), ["pro"]);
        assert!(!paths.groups_file().exists());
        update(&paths, |groups| groups.create("bench", false)).unwrap();
        assert_eq!(load(&paths).unwrap(), loaded.create("bench", false).unwrap());
        files::append_line(&paths.isolated_file(), "louis").unwrap();
        assert_eq!(load(&paths).unwrap().closed_members(), ["pro"], "the old list is no longer read");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_account_joins_all_and_a_removed_one_leaves_every_group() {
        let (root, paths) = setup("groups-join", &["louis"], &[]);
        join_all(&paths, "joe").unwrap();
        assert!(!paths.groups_file().exists(), "without the file, all already counts the accounts of the list");
        update(&paths, |groups| groups.create("bench", false)?.add("bench", "louis")).unwrap();
        join_all(&paths, "joe").unwrap();
        assert_eq!(load(&paths).unwrap().groups[0].members, ["default", "louis", "joe"]);
        forget(&paths, "louis").unwrap();
        assert!(load(&paths).unwrap().groups_of("louis").is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_names_of_kindrics_plugins_are_refused() {
        let groups = Groups::from_legacy(&[], &[]);
        for name in RESERVED {
            assert!(groups.create(name, false).unwrap_err().0.contains("plugin of kindric"), "{name}");
        }
    }

    #[test]
    fn accounts_share_through_any_group_in_common() {
        let groups = Groups { groups: vec![group(ALL, false, &["a", "b"]), group("duo", false, &["a", "c"]), group("work", true, &["d", "e"])] };
        assert!(groups.share_group("a", "b") && groups.share_group("c", "a") && groups.share_group("d", "e"));
        assert!(!groups.share_group("b", "c") && !groups.share_group("a", "d"));
    }

    fn plugin_dirs(args: &[OsString]) -> Vec<PathBuf> {
        args.chunks(2)
            .map(|pair| {
                assert_eq!(pair[0], "--plugin-dir");
                PathBuf::from(&pair[1])
            })
            .collect()
    }

    #[test]
    fn each_group_of_the_account_is_a_plugin_and_its_mods_come_when_it_has_some() {
        let (root, paths) = setup("groups-plugins", &["louis", "pro"], &["pro"]);
        create_group(&paths, "bench", false).unwrap();
        update(&paths, |groups| groups.add("bench", "louis")).unwrap();
        let (args, warnings) = plugin_args(&paths, "louis");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(plugin_dirs(&args), [group_dir(&paths, ALL), group_dir(&paths, "bench")]);
        let manifest: serde_json::Value = serde_json::from_str(&fs::read_to_string(manifest_of(&group_dir(&paths, ALL))).unwrap()).unwrap();
        assert_eq!(manifest, serde_json::json!({ "name": "all", "version": "0.0.0" }));

        fs::create_dir_all(group_dir(&paths, "bench").join("plugins/moda")).unwrap();
        let (args, _) = plugin_args(&paths, "louis");
        assert_eq!(plugin_dirs(&args)[2], group_dir(&paths, "bench").join("plugins"));

        let (args, _) = plugin_args(&paths, "pro");
        assert_eq!(plugin_dirs(&args), [group_dir(&paths, "pro")], "a closed group shares with its members");
        assert!(plugin_args(&paths, "nobody").0.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_manifest_written_by_the_user_is_left_alone() {
        let (root, paths) = setup("groups-manifest", &[], &[]);
        let manifest = manifest_of(&group_dir(&paths, ALL));
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(&manifest, "{\"name\":\"all\",\"version\":\"2.0.0\"}").unwrap();
        ensure_dir(&paths, ALL).unwrap();
        assert!(fs::read_to_string(&manifest).unwrap().contains("2.0.0"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_a_group_keeps_its_folder_when_the_user_put_something_in_it() {
        let (root, paths) = setup("groups-delete", &[], &[]);
        assert_eq!(create_group(&paths, "empty", false).unwrap(), group_dir(&paths, "empty"));
        assert_eq!(delete_group(&paths, "empty").unwrap(), None);
        assert!(!group_dir(&paths, "empty").exists());
        let dir = create_group(&paths, "full", false).unwrap();
        fs::create_dir_all(dir.join("skills/x")).unwrap();
        fs::write(dir.join("skills/x/SKILL.md"), "mine").unwrap();
        assert_eq!(delete_group(&paths, "full").unwrap(), Some(dir.clone()));
        assert_eq!(fs::read_to_string(dir.join("skills/x/SKILL.md")).unwrap(), "mine");
        assert!(!manifest_of(&dir).exists(), "no longer a plugin");
        assert!(load(&paths).unwrap().find("full").is_none());
        fs::remove_dir_all(root).unwrap();
    }

    fn change_of(json: &str) -> Change {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_member_of_a_closed_group_moves_to_an_open_one_but_is_not_also_added() {
        let groups = Groups { groups: vec![group(ALL, false, &["me"]), group("pro", true, &["pro"])] };
        let moved = change_of(r#"{"action": "move", "account": "pro", "from": "pro", "to": "all"}"#).apply(&groups).unwrap();
        assert_eq!(moved.groups, vec![group(ALL, false, &["me", "pro"]), group("pro", true, &[])]);
        let also = change_of(r#"{"action": "also-add", "account": "pro", "to": "all"}"#).apply(&groups);
        assert!(also.unwrap_err().to_string().contains("closed group pro"));
        let absent = change_of(r#"{"action": "move", "account": "me", "from": "pro", "to": "all"}"#).apply(&groups);
        assert!(absent.unwrap_err().to_string().contains("me is not in group pro"));
    }

    #[test]
    fn a_group_made_from_a_selection_keeps_them_in_all_when_open_and_takes_them_out_when_closed() {
        let groups = Groups { groups: vec![group(ALL, false, &["a", "b", "c"])] };
        let open = change_of(r#"{"action": "create", "name": "duo", "closed": false, "members": ["a", "b"]}"#).apply(&groups).unwrap();
        assert_eq!(open.groups, vec![group(ALL, false, &["a", "b", "c"]), group("duo", false, &["a", "b"])]);
        let closed = change_of(r#"{"action": "create", "name": "duo", "closed": true, "members": ["a", "b"]}"#).apply(&groups).unwrap();
        assert_eq!(closed.groups, vec![group(ALL, false, &["c"]), group("duo", true, &["a", "b"])]);
        let taken = change_of(r#"{"action": "create", "name": "all", "closed": false, "members": []}"#).apply(&groups);
        assert!(taken.is_err());
    }

    #[test]
    fn a_change_writes_once_makes_the_folder_and_undo_restores_unless_the_groups_changed_since() {
        let (root, paths) = setup("groups-change", &["a", "b"], &[]);
        let made = change(&paths, &change_of(r#"{"action": "create", "name": "duo", "closed": true, "members": ["a"]}"#)).unwrap();
        assert!(manifest_of(&group_dir(&paths, "duo")).exists());
        assert_eq!(load(&paths).unwrap(), made.after);
        let unknown = change(&paths, &change_of(r#"{"action": "also-add", "account": "ghost", "to": "all"}"#));
        assert!(unknown.is_err(), "an account that does not exist is refused");

        let undone = restore(&paths, &made.after, &made.before).unwrap();
        assert_eq!(load(&paths).unwrap(), made.before);
        assert_eq!(undone.after, made.before);
        assert!(!group_dir(&paths, "duo").exists(), "the folder of the undone group goes with it");

        let moved = change(&paths, &change_of(r#"{"action": "move", "account": "a", "from": "all", "to": "all"}"#)).unwrap();
        update(&paths, |groups| groups.remove(ALL, "b")).unwrap();
        let refused = restore(&paths, &moved.after, &moved.before);
        assert!(refused.unwrap_err().to_string().contains("changed since"));
        assert!(!load(&paths).unwrap().groups[0].members.contains(&"b".to_string()), "what was done in between stays");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn undoing_a_deletion_brings_the_folder_back_and_a_kept_folder_is_told() {
        let (root, paths) = setup("groups-undo-delete", &[], &[]);
        let dir = create_group(&paths, "full", false).unwrap();
        fs::create_dir_all(dir.join("skills/x")).unwrap();
        let deleted = change(&paths, &change_of(r#"{"action": "delete", "name": "full"}"#)).unwrap();
        assert_eq!(deleted.notes.len(), 1);
        assert!(deleted.notes[0].contains("stay in"), "{:?}", deleted.notes);
        restore(&paths, &deleted.after, &deleted.before).unwrap();
        assert!(manifest_of(&dir).exists(), "a plugin again");
        fs::remove_dir_all(root).unwrap();
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(key, value)| ((*key).to_string(), (*value).to_string())).collect()
    }

    #[test]
    fn the_servers_of_a_group_are_read_with_their_transport_and_its_folder() {
        let text = r#"{"mcpServers": {
            "echo": {"command": "${CLAUDE_PLUGIN_ROOT}/srv", "args": ["--dir", "${CLAUDE_PLUGIN_ROOT}"], "env": {"TOKEN": "t"}},
            "web": {"type": "http", "url": "https://x/mcp", "headers": {"Authorization": "Bearer y"}},
            "old": {"type": "sse", "url": "https://x/sse"},
            "empty": {}
        }}"#;
        let (servers, warnings) = parse_servers("bench", text, "/g/bench");
        assert_eq!(servers, vec![
            GroupServer {
                name: "bench-echo".into(),
                transport: Transport::Stdio { command: "/g/bench/srv".into(), args: vec!["--dir".into(), "/g/bench".into()], env: map(&[("TOKEN", "t")]) },
            },
            GroupServer { name: "bench-web".into(), transport: Transport::Http { url: "https://x/mcp".into(), headers: map(&[("Authorization", "Bearer y")]) } },
        ]);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings.iter().any(|warning| warning.contains("old") && warning.contains("SSE")));
        assert!(warnings.iter().any(|warning| warning.contains("empty") && warning.contains("no command")));
    }

    #[test]
    fn servers_may_sit_at_the_top_and_a_broken_file_is_a_warning() {
        let (servers, warnings) = parse_servers("g", r#"{"x": {"command": "run"}}"#, "/g");
        assert_eq!(servers[0].name, "g-x");
        assert!(warnings.is_empty());
        let (servers, warnings) = parse_servers("g", "{", "/g");
        assert!(servers.is_empty() && warnings[0].starts_with("MCP servers of the group g left out"));
    }

    #[test]
    fn an_account_gets_the_servers_and_skills_of_its_groups_only() {
        let (root, paths) = setup("groups-servers", &["louis", "pro"], &["pro"]);
        let all = ensure_dir(&paths, ALL).unwrap();
        fs::write(all.join(".mcp.json"), r#"{"mcpServers":{"a":{"command":"a"}}}"#).unwrap();
        fs::create_dir_all(all.join("skills/zeta")).unwrap();
        fs::create_dir_all(all.join("skills/alpha")).unwrap();
        fs::write(all.join("skills/not-a-skill.md"), "").unwrap();
        let work = ensure_dir(&paths, "pro").unwrap();
        fs::write(work.join(".mcp.json"), r#"{"mcpServers":{"jira":{"command":"j"}}}"#).unwrap();
        let names = |account: &str| mcp_servers(&paths, account).0.into_iter().map(|server| server.name).collect::<Vec<_>>();
        assert_eq!(names("louis"), ["all-a"]);
        assert_eq!(names("pro"), ["pro-jira"]);
        assert_eq!(skill_dirs(&paths, "louis"), [all.join("skills/alpha"), all.join("skills/zeta")]);
        assert!(skill_dirs(&paths, "pro").is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_without_all_gets_it_back_and_a_broken_file_is_an_error() {
        let (root, paths) = setup("groups-file", &[], &[]);
        fs::write(paths.groups_file(), r#"{"groups":[{"name":"work","closed":true,"members":["pro"]}]}"#).unwrap();
        let groups = load(&paths).unwrap();
        assert_eq!(groups.groups[0], group(ALL, false, &[]));
        assert_eq!(groups.closed_members(), ["pro"]);
        fs::write(paths.groups_file(), "{").unwrap();
        let error = load(&paths).unwrap_err().0;
        assert!(error.starts_with("cannot read") && error.contains("delete it"), "{error}");
        fs::remove_dir_all(root).unwrap();
    }
}
