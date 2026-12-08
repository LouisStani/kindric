//! kindric's messages server for the Claude Code sessions kindric-accounts starts. At each launch,
//! `.shared-mcp/<account>.json` declares it and is passed with `--mcp-config`. Accounts share no MCP
//! servers with each other. Claude Code's own files are only read, never written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::error::Result;
use crate::files;
use crate::paths::Paths;
use crate::registry;
use crate::usage;

type Servers = Map<String, Value>;

/// The name of kindric's messages server, as Codex and OpenCode accounts declare it too.
const MESSAGES_SERVER: &str = "kindric";

/// How long an agent lets a tool of kindric's server run: a day, the time the user has to answer
/// the window `add` opens (decision 728). Claude Code would wait about 28 h by itself; Codex's own
/// limit is not known.
pub const TOOL_TIMEOUT_SECONDS: u64 = 24 * 60 * 60;

/// Written instead of deleting: a background session keeps the `--mcp-config` path it
/// started with, and Claude Code refuses to start when that file is missing.
const EMPTY: &str = "{\"mcpServers\":{}}\n";

fn servers_of(value: Option<&Value>) -> Servers {
    value.and_then(Value::as_object).cloned().unwrap_or_default()
}

/// Whether the account declares a `kindric` server itself, user or project scope: kindric then
/// leaves it to it. An unreadable `.claude.json` counts as not declaring it.
fn declares_messages_server(paths: &Paths, name: &str) -> bool {
    let Ok(text) = fs::read_to_string(paths.account_dir(name).join(".claude.json")) else {
        return false;
    };
    let Ok(state) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let projects = state.get("projects").and_then(Value::as_object).into_iter().flat_map(|projects| projects.values());
    std::iter::once(&state)
        .chain(projects)
        .any(|scope| servers_of(scope.get("mcpServers")).contains_key(MESSAGES_SERVER))
}

/// The `kindric` in `PATH` when it runs the messages server, an older one does not.
pub fn messages_program(name: &str) -> Option<PathBuf> {
    usage::kindric_program().filter(|kindric| usage::runs_mcp_for(kindric, name))
}

fn write(file: &Path, content: &str) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        files::create_private_dir(dir)?;
    }
    files::write_atomic(file, content)
}

pub struct SharedMcp {
    /// File to pass with `--mcp-config`, if any.
    pub file: Option<PathBuf>,
    pub warnings: Vec<String>,
}

/// Prepares the MCP file of `name`: kindric's messages server, run by `kindric`. A member of a
/// closed group gets it too, and the server gives it its artifacts only, no messages; it always
/// gets a file, empty when there is no server to give. Nothing is declared for an account that
/// declares `kindric` itself, nor without `kindric`. A write failure means Claude Code starts
/// without the server.
pub fn prepare(paths: &Paths, name: &str, kindric: Option<&Path>) -> Result<SharedMcp> {
    let file = paths.shared_mcp_file(name);
    let closed = registry::is_isolated(paths, name)?;
    let Some(kindric) = kindric.filter(|_| !declares_messages_server(paths, name)) else {
        if closed {
            let file = write(&file, EMPTY).ok().map(|()| file);
            return Ok(SharedMcp { file, warnings: Vec::new() });
        }
        if file.exists() {
            let _ = write(&file, EMPTY);
        }
        return Ok(SharedMcp { file: None, warnings: Vec::new() });
    };
    // Claude Code tells the server its session and account by the environment it starts it with.
    let server = serde_json::json!({ "type": "stdio", "command": kindric, "args": ["mcp"], "timeout": TOOL_TIMEOUT_SECONDS * 1000 });
    let content = format!("{}\n", serde_json::json!({ "mcpServers": { MESSAGES_SERVER: server } }));
    match write(&file, &content) {
        Ok(()) => Ok(SharedMcp { file: Some(file), warnings: Vec::new() }),
        Err(error) => Ok(SharedMcp { file: None, warnings: vec![format!("messages server not given to the session: {error}")] }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;

    fn setup(label: &str, accounts: &[(&str, Option<&str>)]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(label);
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.clone());
        files::create_private_dir(&paths.config_dir).unwrap();
        for (name, state) in accounts {
            files::append_line(&paths.registry_file(), name).unwrap();
            fs::create_dir_all(paths.account_dir(name)).unwrap();
            if let Some(state) = state {
                fs::write(paths.account_dir(name).join(".claude.json"), state).unwrap();
            }
        }
        (root, paths)
    }

    fn shared(paths: &Paths, name: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(paths.shared_mcp_file(name)).unwrap()).unwrap()
    }

    fn kindric() -> PathBuf {
        PathBuf::from("/bin/kindric")
    }

    #[test]
    fn the_messages_server_comes_from_kindric_and_nothing_from_the_other_accounts() {
        let (root, paths) = setup("mcp-messages", &[
            ("me", Some("{}")),
            ("mate", Some(r#"{"mcpServers":{"kindric":{"command":"kindric","args":["mcp"]},"buffer":{}}}"#)),
        ]);
        fs::write(paths.groups_file(), r#"{"groups":[{"name":"all","members":["me","mate"]}]}"#).unwrap();
        let result = prepare(&paths, "me", Some(&kindric())).unwrap();
        assert_eq!(result.file, Some(paths.shared_mcp_file("me")));
        assert_eq!(
            shared(&paths, "me")["mcpServers"],
            serde_json::json!({ "kindric": { "type": "stdio", "command": "/bin/kindric", "args": ["mcp"], "timeout": 86_400_000 } })
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_member_of_a_closed_group_gets_kindric_alone_and_always_a_file() {
        let (root, paths) = setup("mcp-closed", &[("work1", Some("{}")), ("work2", Some(r#"{"mcpServers":{"slack":{}}}"#))]);
        fs::write(paths.groups_file(), r#"{"groups":[{"name":"work","closed":true,"members":["work1","work2"]}]}"#).unwrap();
        let result = prepare(&paths, "work1", Some(&kindric())).unwrap();
        assert_eq!(result.file, Some(paths.shared_mcp_file("work1")));
        assert_eq!(
            shared(&paths, "work1")["mcpServers"],
            serde_json::json!({ "kindric": { "type": "stdio", "command": "/bin/kindric", "args": ["mcp"], "timeout": 86_400_000 } }),
            "kindric's server only, nothing of its mate"
        );
        let without = prepare(&paths, "work1", None).unwrap();
        assert_eq!(without.file, Some(paths.shared_mcp_file("work1")), "still a file for a session that resumes");
        assert_eq!(fs::read_to_string(paths.shared_mcp_file("work1")).unwrap(), EMPTY);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_account_that_declares_kindric_itself_keeps_its_own() {
        for (label, state) in [
            ("mcp-own-user", r#"{"mcpServers":{"kindric":{"command":"mine"}}}"#),
            ("mcp-own-project", r#"{"projects":{"/p":{"mcpServers":{"kindric":{}}}}}"#),
        ] {
            let (root, paths) = setup(label, &[("me", Some(state))]);
            assert_eq!(prepare(&paths, "me", Some(&kindric())).unwrap().file, None, "{label}");
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn without_kindric_an_old_file_is_emptied_and_none_is_passed() {
        let (root, paths) = setup("mcp-none", &[("me", None)]);
        prepare(&paths, "me", Some(&kindric())).unwrap();
        let result = prepare(&paths, "me", None).unwrap();
        assert_eq!(result.file, None);
        assert_eq!(fs::read_to_string(paths.shared_mcp_file("me")).unwrap(), EMPTY);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unreadable_claude_json_still_gets_the_messages_server() {
        let (root, paths) = setup("mcp-broken", &[("me", Some(r#"{"mcpServers": {"#))]);
        assert_eq!(prepare(&paths, "me", Some(&kindric())).unwrap().file, Some(paths.shared_mcp_file("me")));
        assert_eq!(shared(&paths, "me")["mcpServers"]["kindric"]["command"], "/bin/kindric");
        fs::remove_dir_all(root).unwrap();
    }
}
