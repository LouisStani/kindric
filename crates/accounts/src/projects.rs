//! What a project gives the sessions started in its folders: skills, MCP servers and mods, in
//! `projects/<zone>/` of the configuration, one folder per zone of kindric's memory. A session
//! receives the folder of its zone and those of the zones above it, as one plugin named
//! `project`, plus the mods one by one. Nothing here stops a session from starting: what goes
//! wrong comes back as a warning.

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
const MCP_FILE: &str = ".mcp.json";
const PLUGIN_ROOT: &str = "${CLAUDE_PLUGIN_ROOT}";
/// In kindric's data folder: the plugins put together for the sessions, by account and zone.
const BUILT_DIR: &str = "plugins-project";

/// The folder of what the project of `zone` gives.
pub fn project_dir(paths: &Paths, zone: &str) -> PathBuf {
    paths.projects_dir().join(zone)
}

/// The folder of the mods the project of `zone` gives, one folder each.
pub fn mods_dir(paths: &Paths, zone: &str) -> PathBuf {
    project_dir(paths, zone).join(MODS)
}

/// The options that give a conversation of `account` in `directory` what its projects hold: the
/// plugin `project`, then each mod. A member of a closed group gets only the projects whose zone
/// names it, as for the memory.
pub fn plugin_args(paths: &Paths, account: &str, directory: &Path) -> (Vec<OsString>, Vec<String>) {
    let (Some(home), Some(data_dir)) = (paths.home(), paths.kindric_data_dir()) else {
        return (Vec::new(), Vec::new());
    };
    let memory = match Memory::default_root_for(paths) {
        Ok(root) => Memory::at(root),
        Err(error) => return (Vec::new(), vec![format!("projects not loaded: {error}")]),
    };
    if !memory.exists() {
        return (Vec::new(), Vec::new());
    }
    let (sources, mut warnings) = sources_in(paths, &memory, home, account, directory);
    let Some((deepest, _)) = sources.first() else {
        return (Vec::new(), warnings);
    };
    let target = data_dir.join(BUILT_DIR).join(account).join(deepest);
    let mut args = Vec::new();
    match assemble(&sources, &target) {
        Ok((true, problems)) => {
            warnings.extend(problems);
            args.push(OsString::from("--plugin-dir"));
            args.push(target.into_os_string());
        },
        Ok((false, problems)) => warnings.extend(problems),
        Err(error) => warnings.push(format!("plugin of the projects not loaded: {}: {error}", target.display())),
    }
    let (mods, problems) = mod_dirs(&sources);
    warnings.extend(problems);
    for dir in mods {
        args.push(OsString::from("--plugin-dir"));
        args.push(dir.into_os_string());
    }
    (args, warnings)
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

/// Puts together in `target` the plugin `project` from `sources`, `(zone, folder)` the deepest
/// first: links to their skills and their MCP servers in one `.mcp.json`, the first of a name
/// winning. Whether it holds anything, and what was left out.
fn assemble(sources: &[(String, PathBuf)], target: &Path) -> io::Result<(bool, Vec<String>)> {
    let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let building = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    remove_if_present(&building)?;
    let manifest = building.join(".claude-plugin");
    files::create_private_dir(&manifest)?;
    files::write_atomic(&manifest.join("plugin.json"), &format!("{}\n", serde_json::json!({ "name": PLUGIN_NAME, "version": "0.0.0" })))?;

    let skills: Vec<PathBuf> = sources.iter().flat_map(|(_, dir)| shared::skills_in(&dir.join(SKILLS))).collect();
    let mut warnings = shared::link_skills(&building.join(SKILLS), &skills)?;

    let (servers, problems) = merged_servers(sources);
    warnings.extend(problems);
    if !servers.is_empty() {
        let text = serde_json::to_string_pretty(&serde_json::json!({ "mcpServers": servers })).map_err(io::Error::other)?;
        files::write_atomic(&building.join(MCP_FILE), &format!("{text}\n"))?;
    }

    remove_if_present(target)?;
    fs::rename(&building, target)?;
    Ok((!skills.is_empty() || !servers.is_empty(), warnings))
}

/// The MCP servers of the zone `zone` alone, `${CLAUDE_PLUGIN_ROOT}` read as its folder, and what
/// could not be read.
pub fn zone_servers(paths: &Paths, zone: &str) -> (Map<String, Value>, Vec<String>) {
    merged_servers(&[(zone.to_string(), project_dir(paths, zone))])
}

/// The servers of the `.mcp.json` of `sources`, then those kindric added from the registry
/// (`.kindric-mcp.json`), `${CLAUDE_PLUGIN_ROOT}` read as the folder of the project that has
/// them. A file that cannot be read leaves its servers out.
fn merged_servers(sources: &[(String, PathBuf)]) -> (Map<String, Value>, Vec<String>) {
    let mut merged = Map::new();
    let mut warnings = Vec::new();
    for (zone, dir) in sources {
        let root = dir.to_string_lossy();
        let own = servers_in(zone, dir, MCP_FILE, &mut warnings);
        let added = added_servers::as_reviewed(zone, dir, &mut warnings);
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
}
