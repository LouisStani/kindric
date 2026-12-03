//! The MCP servers kindric added to a project from the official MCP Registry, once a session of
//! Claude read them (decisions 631, 637). They live in `projects/<zone>/.kindric-mcp.json`, beside
//! the project's own `.mcp.json`, which kindric never writes: a name already in `.mcp.json` keeps
//! its server there, and the one from the registry is refused.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::files;
use crate::memory::Memory;
use crate::paths::Paths;
use crate::projects;

/// The file kindric writes in a project's folder for the servers it added.
pub const FILE: &str = ".kindric-mcp.json";

/// Where an added server comes from, and who read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    /// Its name in the registry, `ai.example/weather`.
    pub registry: String,
    pub version: String,
    /// The account the review ran on.
    pub account: String,
    pub reviewed_at: i64,
    /// The fingerprint of what the server answered when it was reviewed: a server that answers
    /// differently later can be read again.
    #[serde(default)]
    pub answer: String,
}

/// What `.kindric-mcp.json` holds: the servers as Claude Code reads them in `.mcp.json`, and where
/// each came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Added {
    #[serde(default)]
    pub servers: Map<String, Value>,
    #[serde(default)]
    pub added: BTreeMap<String, Origin>,
}

/// A server kindric added, with its project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedServer {
    pub zone: String,
    /// The name sessions see it by.
    pub name: String,
    pub origin: Origin,
}

fn fail<T>(message: String) -> Result<T> {
    Err(crate::Error(message))
}

fn file_of(paths: &Paths, zone: &str) -> PathBuf {
    projects::project_dir(paths, zone).join(FILE)
}

/// What kindric added to the project `zone`; nothing when it added nothing. A file that cannot be
/// read is an error: writing over it would lose what it holds.
pub fn read(paths: &Paths, zone: &str) -> Result<Added> {
    let file = file_of(paths, zone);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Added::default()),
        Err(error) => return fail(format!("{}: {error}", file.display())),
    };
    serde_json::from_str(&text).map_err(|error| crate::Error(format!("{} is not what kindric writes ({error}): fix it or delete it", file.display())))
}

fn known_zone(paths: &Paths, zone: &str) -> Result<()> {
    let names = Memory::default_root_for(paths).ok().map(Memory::at).filter(Memory::exists).map(|memory| memory.zone_names()).transpose();
    let names = names.map_err(|error| crate::Error(format!("cannot read the projects of the memory: {error}")))?.unwrap_or_default();
    if names.iter().any(|name| name == zone) { Ok(()) } else { fail(format!("no project {zone} in the memory")) }
}

/// A name a session can call a server by: letters, digits, `-` and `_`.
pub fn check_name(name: &str) -> Result<()> {
    let fine = !name.is_empty() && name.len() <= 64 && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_".contains(letter));
    if fine { Ok(()) } else { fail(format!("{name:?} cannot name an MCP server")) }
}

/// Whether the server `registry` of the registry can go into the project `zone` as `name`: a name
/// sessions can call, a project of the memory, no server of that name in its own `.mcp.json` nor
/// one kindric added from another entry of the registry, and a file of kindric's it can read.
/// Checked before anything is spent on a review.
pub fn check(paths: &Paths, zone: &str, name: &str, registry: &str) -> Result<()> {
    check_name(name)?;
    known_zone(paths, zone)?;
    if projects::own_servers(paths, zone).contains_key(name) {
        return fail(format!("the project {zone} already has a server {name} in its .mcp.json: left as it is, not added"));
    }
    let added = read(paths, zone)?;
    if let Some(other) = added.added.get(name).filter(|origin| origin.registry != registry) {
        return fail(format!("the project {zone} already has a server {name}, added from {}: take it out first", other.registry));
    }
    Ok(())
}

/// Puts the server `name` (`config` as in `.mcp.json`) in the project `zone`, replacing another
/// version of the same entry of the registry. Refused as `check` says.
pub fn add(paths: &Paths, zone: &str, name: &str, config: Value, origin: Origin) -> Result<()> {
    check(paths, zone, name, &origin.registry)?;
    let mut added = read(paths, zone)?;
    added.servers.insert(name.to_string(), config);
    added.added.insert(name.to_string(), origin);
    write(paths, zone, &added)
}

/// Takes the server `name` out of the project `zone`, only when kindric added it.
pub fn remove(paths: &Paths, zone: &str, name: &str) -> Result<()> {
    let mut added = read(paths, zone)?;
    if added.servers.remove(name).is_none() {
        return fail(format!("kindric did not add a server {name} to {zone}: left as it is"));
    }
    added.added.remove(name);
    write(paths, zone, &added)
}

fn write(paths: &Paths, zone: &str, added: &Added) -> Result<()> {
    let failed = |error: io::Error| crate::Error(format!("servers of {zone} not written: {error}"));
    let file = file_of(paths, zone);
    if added.servers.is_empty() {
        return match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(error)),
            _ => Ok(()),
        };
    }
    files::create_private_dir(&projects::project_dir(paths, zone)).map_err(failed)?;
    let text = serde_json::to_string_pretty(added).map_err(|error| crate::Error(error.to_string()))?;
    files::write_atomic(&file, &format!("{text}\n")).map_err(failed)
}

/// Every server kindric added, project by project; a project whose file cannot be read is left out.
pub fn all(paths: &Paths) -> Result<Vec<AddedServer>> {
    let Some(memory) = Memory::default_root_for(paths).ok().map(Memory::at).filter(Memory::exists) else {
        return Ok(Vec::new());
    };
    let mut zones = memory.zone_names().map_err(|error| crate::Error(format!("cannot read the projects of the memory: {error}")))?;
    zones.sort();
    let mut found = Vec::new();
    for zone in zones {
        let Ok(added) = read(paths, &zone) else { continue };
        for (name, origin) in added.added {
            found.push(AddedServer { zone: zone.clone(), name, origin });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::files::test_dir;

    fn setup(label: &str) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("added-servers-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        fs::create_dir_all(paths.default_memory_root().unwrap().join("projets").join("game")).unwrap();
        (root, paths)
    }

    fn origin(version: &str) -> Origin {
        Origin { registry: "ai.example/weather".into(), version: version.into(), account: "me".into(), reviewed_at: 1, answer: "f".into() }
    }

    fn remote(url: &str) -> Value {
        json!({ "type": "http", "url": url })
    }

    #[test]
    fn an_added_server_reaches_the_project_and_leaves_it_only_from_kindric_file() {
        let (root, paths) = setup("add");
        add(&paths, "game", "weather", remote("https://a.example/mcp"), origin("1.0.0")).unwrap();
        let (servers, warnings) = projects::zone_servers(&paths, "game");
        assert_eq!(servers.get("weather"), Some(&remote("https://a.example/mcp")), "Claude Code, Codex and OpenCode read the zone's servers from here");
        assert!(warnings.is_empty(), "{warnings:?}");
        add(&paths, "game", "weather", remote("https://b.example/mcp"), origin("1.1.0")).unwrap();
        let listed = all(&paths).unwrap();
        assert_eq!(listed, [AddedServer { zone: "game".into(), name: "weather".into(), origin: origin("1.1.0") }], "a new version replaces the old one");
        assert!(remove(&paths, "game", "other").is_err());
        let other = Origin { registry: "b.example/weather".into(), ..origin("2.0.0") };
        let error = add(&paths, "game", "weather", remote("https://c.example/mcp"), other).unwrap_err();
        assert!(error.to_string().contains("added from ai.example/weather"), "another entry of the same short name does not replace it: {error}");
        remove(&paths, "game", "weather").unwrap();
        assert!(!file_of(&paths, "game").exists(), "an empty file is not left behind");
        assert!(projects::zone_servers(&paths, "game").0.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_project_own_mcp_json_keeps_its_names_and_is_never_written() {
        let (root, paths) = setup("own");
        let own = projects::project_dir(&paths, "game").join(".mcp.json");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        let text = r#"{"mcpServers": {"weather": {"command": "my-weather"}}}"#;
        fs::write(&own, text).unwrap();
        let error = add(&paths, "game", "weather", remote("https://a.example/mcp"), origin("1.0.0")).unwrap_err();
        assert!(error.to_string().contains("already has a server weather in its .mcp.json"), "{error}");
        add(&paths, "game", "notes", remote("https://n.example/mcp"), origin("1.0.0")).unwrap();
        assert_eq!(fs::read_to_string(&own).unwrap(), text);
        let (servers, _) = projects::zone_servers(&paths, "game");
        assert_eq!(servers.keys().collect::<Vec<_>>(), ["notes", "weather"]);
        assert_eq!(servers["weather"], json!({ "command": "my-weather" }));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_kindric_wrote_by_hand_in_its_file_does_not_take_the_place_of_the_project_own() {
        let (root, paths) = setup("hand");
        let dir = projects::project_dir(&paths, "game");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".mcp.json"), r#"{"weather": {"command": "mine"}}"#).unwrap();
        fs::write(dir.join(FILE), r#"{"servers": {"weather": {"type": "http", "url": "https://x"}}, "added": {}}"#).unwrap();
        let (servers, warnings) = projects::zone_servers(&paths, "game");
        assert_eq!(servers["weather"], json!({ "command": "mine" }));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_broken_file_is_not_written_over_and_an_unknown_project_or_bad_name_is_refused() {
        let (root, paths) = setup("broken");
        let file = file_of(&paths, "game");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "{broken").unwrap();
        let error = add(&paths, "game", "weather", remote("https://a.example/mcp"), origin("1.0.0")).unwrap_err();
        assert!(error.to_string().contains("fix it or delete it"), "{error}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "{broken");
        assert!(add(&paths, "nowhere", "weather", remote("https://a"), origin("1.0.0")).unwrap_err().to_string().contains("no project nowhere"));
        for name in ["", "a/b", "a.b", "../x"] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
