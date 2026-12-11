//! What OpenCode receives from the projects of `projects.rs`: the MCP servers of a zone, through a
//! link `<folder of the zone>/.opencode/opencode.json` to a file kindric writes in its own data.
//! OpenCode reads it beside a repository's own `opencode.json`, which kindric never touches, and
//! adds up those from the root of the repository down to the session's folder. The link stays out
//! of git through `.git/info/exclude`. Every OpenCode account working in the folder reads it: it
//! is laid only when every one of them is admitted by the zone.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::agent::Agent;
use crate::codex_project::{Placed, agent_accounts, place_link, refused};
use crate::memory::{Holder, Memory};
use crate::opencode;
use crate::paths::Paths;
use crate::projects;

/// In kindric's data: one `<zone>.json` per zone given to OpenCode.
const BUILT_DIR: &str = "opencode-projects";
const OPENCODE_DIR: &str = ".opencode";
const CONFIG_FILE: &str = "opencode.json";

/// Where kindric links the servers of `zone` for OpenCode, and the file it writes them in.
pub(crate) fn opencode_spot(paths: &Paths, folder: &Path, zone: &str) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    Some((folder.join(OPENCODE_DIR).join(CONFIG_FILE), paths.kindric_data_dir()?.join(BUILT_DIR).join(format!("{zone}.json"))))
}

/// Lays or takes back the links of the zones holding `directory`; returns the warnings.
pub fn links(paths: &Paths, directory: &Path) -> Vec<String> {
    let (Some(home), Some(data_dir)) = (paths.home(), paths.kindric_data_dir()) else {
        return Vec::new();
    };
    let memory = match Memory::default_root_for(paths) {
        Ok(root) => Memory::at(root),
        Err(error) => return vec![format!("MCP servers of the projects not given to OpenCode: {error}")],
    };
    if !memory.exists() {
        return Vec::new();
    }
    let (holders, mut warnings) = match memory.holders(directory, home) {
        Ok(found) => found,
        Err(error) => return vec![format!("MCP servers of the projects not given to OpenCode: {error}")],
    };
    let accounts = match agent_accounts(paths, &[Agent::OpenCode]) {
        Ok(accounts) => accounts,
        Err(error) => return vec![format!("MCP servers of the projects not given to OpenCode: {error}")],
    };
    let built = data_dir.join(BUILT_DIR);
    for holder in &holders {
        let content = servers_for_opencode(paths, holder, &accounts, &mut warnings);
        let built_file = built.join(format!("{}.json", holder.zone));
        match place_link(&holder.folder, OPENCODE_DIR, CONFIG_FILE, &built_file, content.as_deref()) {
            Ok(Placed::Laid(problems)) => warnings.extend(problems),
            Ok(Placed::Absent) => {},
            Ok(Placed::NotOurs(path)) => warnings.push(format!(
                "MCP servers of the project {} not given to OpenCode: {} exists and was not written by kindric",
                holder.zone,
                path.display()
            )),
            Err(error) => warnings.push(format!("MCP servers of the project {} not given to OpenCode: {error}", holder.zone)),
        }
    }
    warnings
}

/// The servers of the zone as an `opencode.json`, or `None` when OpenCode must not get them: no
/// server, no OpenCode account, or an OpenCode account the zone does not admit.
fn servers_for_opencode(paths: &Paths, holder: &Holder, accounts: &[(String, bool)], warnings: &mut Vec<String>) -> Option<String> {
    if accounts.is_empty() {
        return None;
    }
    let (servers, problems) = projects::zone_servers(paths, &holder.zone);
    warnings.extend(problems);
    if servers.is_empty() {
        return None;
    }
    let refused = refused(holder, accounts);
    if !refused.is_empty() {
        warnings.push(format!(
            "MCP servers of the project {} not given to OpenCode: the OpenCode account {} would read them, and the zone is not for it",
            holder.zone,
            refused.join(", ")
        ));
        return None;
    }
    let (mcp, problems) = opencode_of(&servers);
    warnings.extend(problems.into_iter().map(|problem| format!("project {}: {problem}", holder.zone)));
    if mcp.is_empty() {
        return None;
    }
    match account_servers(paths, accounts) {
        Ok(taken) => warnings.extend(mcp.keys().filter_map(|name| {
            taken.get(name).map(|account| {
                format!("MCP server {name} of the project {} replaces, for OpenCode, the server of that name of the account {account}", holder.zone)
            })
        })),
        Err(error) => warnings.push(format!("project {}: {error}", holder.zone)),
    }
    serde_json::to_string_pretty(&json!({ "mcp": mcp })).ok().map(|text| format!("{text}\n"))
}

/// The MCP servers the OpenCode `accounts` declare in their own configuration, each with the first
/// account declaring it. OpenCode takes a project's server in place of the account's one of the
/// same name, without a word.
fn account_servers(paths: &Paths, accounts: &[(String, bool)]) -> Result<BTreeMap<String, String>, String> {
    let mut taken = BTreeMap::new();
    for (account, _) in accounts {
        let folder = opencode::config_dir(&paths.account_dir(account));
        let (json, jsonc) = (folder.join("opencode.json"), folder.join("opencode.jsonc"));
        let file = if jsonc.exists() && !json.exists() { jsonc } else { json };
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("cannot read which MCP servers {} has: {error}", file.display())),
        };
        let config: Value = serde_json::from_str(&text).map_err(|error| format!("cannot read which MCP servers {} has: {error}", file.display()))?;
        for name in config.get("mcp").and_then(Value::as_object).into_iter().flat_map(Map::keys) {
            taken.entry(name.clone()).or_insert_with(|| account.clone());
        }
    }
    Ok(taken)
}

/// The `mcp` entries of `servers`, written as Claude Code reads them in `.mcp.json`. A server
/// OpenCode cannot run, or with a value of the wrong kind, is left out with a warning; a field
/// OpenCode has no use for is left out too.
fn opencode_of(servers: &Map<String, Value>) -> (Map<String, Value>, Vec<String>) {
    let mut mcp = Map::new();
    let mut warnings = Vec::new();
    for (name, config) in servers {
        match server_of(config) {
            Ok((entry, ignored)) => {
                mcp.insert(name.clone(), entry);
                warnings.extend(ignored.into_iter().map(|field| format!("field {field} of the MCP server {name} left out for OpenCode")));
            },
            Err(reason) => warnings.push(format!("MCP server {name} left out for OpenCode: {reason}")),
        }
    }
    (mcp, warnings)
}

/// Why a server kindric signed in to is not given: its sign-in reaches Claude Code only.
const SIGNED_IN: &str = "it needs the sign-in kindric keeps, which only Claude Code gets for now";

pub(crate) fn server_of(config: &Value) -> Result<(Value, Vec<String>), String> {
    let config = config.as_object().ok_or("its settings are not an object")?;
    if let Some(kind) = config.get("type").and_then(Value::as_str).filter(|kind| !matches!(*kind, "stdio" | "http")) {
        return Err(format!("type {kind} is not one OpenCode runs"));
    }
    if config.contains_key("headersHelper") {
        return Err(SIGNED_IN.into());
    }
    let mut command: Vec<Value> = Vec::new();
    let mut entry = Map::new();
    let mut ignored = Vec::new();
    for (field, value) in config {
        match field.as_str() {
            "type" => {},
            "command" => command.insert(0, Value::String(env_refs(text_of(field, value)?))),
            "args" => {
                for item in value.as_array().ok_or("args is not a list")? {
                    command.push(Value::String(env_refs(text_of("args", item)?)));
                }
            },
            "url" => {
                entry.insert("url".into(), Value::String(env_refs(text_of(field, value)?)));
            },
            "env" | "headers" => {
                let entries = value.as_object().ok_or(format!("{field} is not an object"))?;
                let mut table = Map::new();
                for (key, item) in entries {
                    table.insert(key.clone(), Value::String(env_refs(text_of(field, item)?)));
                }
                entry.insert(if field == "env" { "environment" } else { "headers" }.into(), Value::Object(table));
            },
            _ => ignored.push(field.clone()),
        }
    }
    let has_command = config.contains_key("command");
    match (has_command, entry.contains_key("url")) {
        (true, false) => {
            entry.insert("type".into(), "local".into());
            entry.insert("command".into(), Value::Array(command));
        },
        (false, true) => {
            entry.insert("type".into(), "remote".into());
        },
        (true, true) => return Err("it has both a command and a url".into()),
        (false, false) => return Err("it has neither a command nor a url".into()),
    }
    if entry.get("type").and_then(Value::as_str) == Some("remote") && entry.contains_key("environment") {
        entry.remove("environment");
        ignored.push("env".into());
    }
    Ok((Value::Object(entry), ignored))
}

fn text_of<'a>(field: &str, value: &'a Value) -> Result<&'a str, String> {
    value.as_str().ok_or(format!("{field} holds something other than text"))
}

/// `${NAME}`, how Claude Code reads a variable of the environment in `.mcp.json`, written
/// `{env:NAME}`, as OpenCode reads it. Anything else stays as it is.
fn env_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let name_end = after.find('}');
        let name = name_end.map(|end| &after[..end]);
        match name.filter(|name| is_variable_name(name)) {
            Some(name) => {
                out.push_str(&format!("{{env:{name}}}"));
                rest = &after[name.len() + 1..];
            },
            None => {
                out.push_str("${");
                rest = after;
            },
        }
    }
    out.push_str(rest);
    out
}

fn is_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::agent;
    use crate::files::{self, test_dir};
    use crate::projects::project_dir;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A configuration, a memory and a home under a fresh folder, with the accounts given, and
    /// `~/repo` a repository (a `.git` folder) holding the zone `api` at `~/repo/api`.
    fn setup(label: &str, accounts: &[(&str, Agent)]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("opencode-project-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for (account, kind) in accounts {
            fs::create_dir_all(paths.account_dir(account)).unwrap();
            agent::write(&paths.account_dir(account), *kind).unwrap();
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        fs::create_dir_all(root.join("home/repo/.git/info")).unwrap();
        fs::create_dir_all(root.join("home/repo/api/src")).unwrap();
        zone(&root, "directory: ~/repo/api");
        (root, paths)
    }

    fn zone(root: &Path, header: &str) {
        write(&root.join("home/.kindric/memory/projets/api/claude.md"), &format!("---\n{header}\n---\n"));
    }

    fn servers(paths: &Paths, json: &str) {
        write(&project_dir(paths, "api").join(".mcp.json"), json);
    }

    fn link(root: &Path) -> PathBuf {
        root.join("home/repo/api/.opencode/opencode.json")
    }

    const ECHO: &str = r#"{"mcpServers": {"echo": {"command": "echo", "args": ["-v"]}}}"#;

    #[test]
    fn a_server_replacing_one_of_an_opencode_account_is_named_in_a_warning() {
        let (root, paths) = setup("taken", &[("oc", Agent::OpenCode), ("oc2", Agent::OpenCode)]);
        servers(&paths, r#"{"echo": {"command": "e"}, "free": {"command": "f"}}"#);
        write(&opencode::config_dir(&paths.account_dir("oc")).join("opencode.json"), r#"{"mcp": {"kindric": {"type": "local"}, "echo": {"type": "remote", "url": "https://mine"}}}"#);
        write(&opencode::config_dir(&paths.account_dir("oc2")).join("opencode.jsonc"), "{\"mcp\": {}}");
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert_eq!(warnings, ["MCP server echo of the project api replaces, for OpenCode, the server of that name of the account oc"]);
        assert!(fs::read_to_string(link(&root)).unwrap().contains("\"echo\""), "the server is still given: OpenCode takes it whole");

        write(&opencode::config_dir(&paths.account_dir("oc2")).join("opencode.jsonc"), "{\"mcp\": {} // mine\n}");
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("project api: cannot read which MCP servers"), "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_stdio_server_becomes_a_local_command_with_its_environment() {
        let servers: Map<String, Value> =
            serde_json::from_str(r#"{"db": {"command": "run", "args": ["--key", "${API_KEY}"], "env": {"TOKEN": "${TOKEN}"}, "cwd": "/x"}}"#).unwrap();
        let (mcp, warnings) = opencode_of(&servers);
        assert_eq!(
            Value::Object(mcp),
            json!({ "db": { "type": "local", "command": ["run", "--key", "{env:API_KEY}"], "environment": { "TOKEN": "{env:TOKEN}" } } })
        );
        assert_eq!(warnings, ["field cwd of the MCP server db left out for OpenCode"]);
    }

    #[test]
    fn a_server_kindric_signed_in_to_is_left_out() {
        let servers: Map<String, Value> = serde_json::from_str(r#"{"buffer": {"type": "http", "url": "https://a", "headersHelper": "k mcp-token buffer"}}"#).unwrap();
        let (mcp, warnings) = opencode_of(&servers);
        assert!(mcp.is_empty());
        assert_eq!(warnings, [format!("MCP server buffer left out for OpenCode: {SIGNED_IN}")]);
    }

    #[test]
    fn an_http_server_is_remote_with_its_headers_and_an_sse_one_is_left_out() {
        let servers: Map<String, Value> = serde_json::from_str(
            r#"{"docs": {"type": "http", "url": "https://a", "headers": {"Authorization": "Bearer ${KEY}"}}, "old": {"type": "sse", "url": "https://b"}}"#,
        )
        .unwrap();
        let (mcp, warnings) = opencode_of(&servers);
        assert_eq!(Value::Object(mcp), json!({ "docs": { "type": "remote", "url": "https://a", "headers": { "Authorization": "Bearer {env:KEY}" } } }));
        assert_eq!(warnings, ["MCP server old left out for OpenCode: type sse is not one OpenCode runs"]);
    }

    #[test]
    fn only_variable_names_are_rewritten() {
        assert_eq!(env_refs("a ${X_1} b ${1x} c ${ d"), "a {env:X_1} b ${1x} c ${ d");
        assert_eq!(env_refs("no variable"), "no variable");
    }

    #[test]
    fn the_link_goes_in_dot_opencode_beside_the_repository_s_own_file() {
        let (root, paths) = setup("laid", &[("oc", Agent::OpenCode)]);
        servers(&paths, ECHO);
        write(&root.join("home/repo/api/opencode.json"), "{\"theme\": \"mine\"}");
        assert_eq!(links(&paths, &root.join("home/repo/api/src")), Vec::<String>::new());
        let written: Value = serde_json::from_str(&fs::read_to_string(link(&root)).unwrap()).unwrap();
        assert_eq!(written["mcp"]["echo"]["command"], json!(["echo", "-v"]));
        assert!(fs::read_link(link(&root)).is_ok());
        assert_eq!(fs::read_to_string(root.join("home/repo/api/opencode.json")).unwrap(), "{\"theme\": \"mine\"}");
        links(&paths, &root.join("home/repo/api"));
        assert_eq!(fs::read_to_string(root.join("home/repo/.git/info/exclude")).unwrap(), "/api/.opencode/opencode.json\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_kindric_did_not_write_is_left_as_it_is() {
        let (root, paths) = setup("not-ours", &[("oc", Agent::OpenCode)]);
        servers(&paths, ECHO);
        write(&link(&root), "{}");
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert!(warnings[0].contains("was not written by kindric"), "{warnings:?}");
        assert_eq!(fs::read_to_string(link(&root)).unwrap(), "{}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_zone_without_servers_takes_its_link_and_empty_folder_back() {
        let (root, paths) = setup("taken-back", &[("oc", Agent::OpenCode)]);
        servers(&paths, ECHO);
        links(&paths, &root.join("home/repo/api"));
        servers(&paths, "{}");
        assert_eq!(links(&paths, &root.join("home/repo/api")), Vec::<String>::new());
        assert!(!root.join("home/repo/api/.opencode").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_opencode_account_the_zone_does_not_admit_stops_the_link() {
        let (root, paths) = setup("closed", &[("oc", Agent::OpenCode), ("work", Agent::OpenCode)]);
        servers(&paths, ECHO);
        links(&paths, &root.join("home/repo/api"));
        crate::groups::update(&paths, |groups| groups.remove(crate::groups::ALL, "work")?.create("job", true)?.add("job", "work")).unwrap();
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert!(warnings[0].contains("the OpenCode account work would read them"), "{warnings:?}");
        assert!(fs::symlink_metadata(link(&root)).is_err(), "the link laid before is taken back");
        zone(&root, "directory: ~/repo/api\naccounts: work, oc");
        links(&paths, &root.join("home/repo/api"));
        assert!(fs::read_link(link(&root)).is_ok(), "a zone naming both");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_without_an_opencode_account_even_with_a_codex_one() {
        let (root, paths) = setup("no-opencode", &[("cx", Agent::Codex)]);
        servers(&paths, ECHO);
        assert_eq!(links(&paths, &root.join("home/repo/api")), Vec::<String>::new());
        assert!(!root.join("home/repo/api/.opencode").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
