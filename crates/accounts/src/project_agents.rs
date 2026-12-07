//! What Codex and OpenCode receive of the agents of `projects.rs`. Each agent of a zone, written
//! in Claude Code's format, is converted, written in kindric's data folder and linked from
//! `<folder of the zone>/.codex/agents/<agent>.toml`, which Codex reads only in a project the
//! account trusts, and from `<folder of the zone>/.opencode/agent/<agent>.md`. The links stay out
//! of git through `.git/info/exclude`. Every account of that agent working in the folder reads
//! them: they are laid only when every one of them is admitted by the zone. A file kindric did not
//! lay is never touched.

use std::fs;
use std::path::{Path, PathBuf};

use crate::agent::Agent;
use crate::codex_project::{Placed, agent_accounts, place_link, quoted, refused};
use crate::memory::{Holder, Memory};
use crate::paths::Paths;
use crate::projects::{AGENTS, agent_name, agents_in, project_dir};

/// In kindric's data folder: the agents converted for Codex and OpenCode, by zone.
const BUILT_DIR: &str = "project-agents";

/// An agent read from Claude Code's format: the fields both other agents can take, and what they
/// cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentFile {
    pub name: String,
    pub description: String,
    /// The tools it may use; none when the file does not say, so every tool.
    pub tools: Option<Vec<String>>,
    /// The other fields of its header, which neither Codex nor OpenCode receives.
    pub dropped: Vec<String>,
    pub instructions: String,
}

/// Reads `text`, an agent named `name` in Claude Code's format: a header between `---` lines,
/// `key: value` each, `tools` a list after commas or `- ` lines, then the instructions.
pub fn parse(name: &str, text: &str) -> AgentFile {
    let mut agent = AgentFile { name: name.to_string(), description: String::new(), tools: None, dropped: Vec::new(), instructions: text.to_string() };
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return agent;
    };
    let Some(end) = rest.find("\n---") else {
        return agent;
    };
    let header = &rest[..end];
    let after = &rest[end + 4..];
    agent.instructions = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')).unwrap_or(after).to_string();
    let mut tools = Vec::new();
    let mut listing_tools = false;
    for line in header.lines() {
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            if listing_tools {
                tools.push(unquoted(item));
            }
            continue;
        }
        listing_tools = false;
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "name" => {},
            "description" => agent.description = unquoted(value),
            "tools" => {
                listing_tools = value.is_empty();
                tools.extend(value.split(',').map(unquoted).filter(|tool| !tool.is_empty()));
                agent.tools = Some(Vec::new());
            },
            "" => {},
            other => agent.dropped.push(other.to_string()),
        }
    }
    if agent.tools.is_some() {
        agent.tools = Some(tools);
    }
    agent
}

fn label(agent: Agent) -> &'static str {
    if agent == Agent::Codex { "Codex" } else { "OpenCode" }
}

fn unquoted(text: &str) -> String {
    let text = text.trim();
    let inner = text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).or_else(|| text.strip_prefix('\'').and_then(|text| text.strip_suffix('\'')));
    inner.unwrap_or(text).to_string()
}

/// The agent as Codex reads it: `name`, `description`, `developer_instructions`. Its tools are not
/// carried: Codex has no such field.
pub fn codex_toml(agent: &AgentFile) -> String {
    format!(
        "name = {}\ndescription = {}\ndeveloper_instructions = {}\n",
        quoted(&agent.name),
        quoted(&agent.description),
        quoted(&agent.instructions)
    )
}

/// The agent as OpenCode reads it: a subagent with its description and instructions. A list of
/// tools without a tool that writes or runs commands turns those off.
pub fn opencode_md(agent: &AgentFile) -> String {
    let mut header = format!("---\ndescription: {}\nmode: subagent\n", quoted(&agent.description));
    if let Some(tools) = &agent.tools {
        let has = |names: &[&str]| tools.iter().any(|tool| names.contains(&tool.as_str()));
        let mut off = Vec::new();
        if !has(&["Write", "Edit", "MultiEdit", "NotebookEdit"]) {
            off.extend(["write", "edit"]);
        }
        if !has(&["Bash"]) {
            off.push("bash");
        }
        if !off.is_empty() {
            header.push_str("tools:\n");
            for tool in off {
                header.push_str(&format!("  {tool}: false\n"));
            }
        }
    }
    format!("{header}---\n{}", agent.instructions)
}

/// Where each agent lays its links: `(agent, folder under the zone's, folder of the links, extension)`.
const SPOTS: [(Agent, &str, &str, &str); 2] = [(Agent::Codex, ".codex", "agents", "toml"), (Agent::OpenCode, ".opencode", "agent", "md")];

/// Where kindric links the agent `name` of a zone whose folder is `folder` for `agent`, and the
/// file it writes it in; none for Claude Code, which gets the agents another way.
pub(crate) fn agent_spot(paths: &Paths, folder: &Path, zone: &str, agent: Agent, name: &str) -> Option<(PathBuf, PathBuf)> {
    let (_, outer, inner, extension) = SPOTS.iter().find(|spot| spot.0 == agent)?;
    let file = format!("{name}.{extension}");
    let built = paths.kindric_data_dir()?.join(BUILT_DIR).join(zone).join(outer.trim_start_matches('.')).join(&file);
    Some((folder.join(outer).join(inner).join(file), built))
}

/// Lays or takes back the agent links of the zones holding `directory`; returns the warnings.
pub fn links(paths: &Paths, directory: &Path) -> Vec<String> {
    let (Some(home), Some(data_dir)) = (paths.home(), paths.kindric_data_dir()) else {
        return Vec::new();
    };
    let memory = match Memory::default_root_for(paths) {
        Ok(root) => Memory::at(root),
        Err(error) => return vec![format!("agents of the projects not given to Codex and OpenCode: {error}")],
    };
    if !memory.exists() {
        return Vec::new();
    }
    let (holders, mut warnings) = match memory.holders(directory, home) {
        Ok(found) => found,
        Err(error) => return vec![format!("agents of the projects not given to Codex and OpenCode: {error}")],
    };
    for (agent, outer, inner, extension) in SPOTS {
        let readers = match agent_accounts(paths, &[agent]) {
            Ok(readers) => readers,
            Err(error) => {
                warnings.push(format!("agents of the projects not given to {}: {error}", label(agent)));
                continue;
            },
        };
        for holder in &holders {
            let built = data_dir.join(BUILT_DIR).join(&holder.zone).join(outer.trim_start_matches('.'));
            let wanted = wanted_agents(paths, holder, &readers, agent, &mut warnings);
            sync(holder, &holder.folder.join(outer), inner, extension, &built, &wanted, agent, &mut warnings);
        }
    }
    warnings
}

/// The agents of the zone converted for `agent`, `(file name, text)`: none when no account runs
/// it, or one that does is not admitted by the zone.
fn wanted_agents(paths: &Paths, holder: &Holder, readers: &[(String, bool)], agent: Agent, warnings: &mut Vec<String>) -> Vec<(String, String)> {
    if readers.is_empty() {
        return Vec::new();
    }
    let files = agents_in(&project_dir(paths, &holder.zone).join(AGENTS));
    let refused = refused(holder, readers);
    if !files.is_empty() && !refused.is_empty() {
        warnings.push(format!(
            "agents of the project {} not given to {}: the account {} would read them, and the zone is not for it",
            holder.zone,
            label(agent),
            refused.join(", ")
        ));
        return Vec::new();
    }
    let mut wanted = Vec::new();
    for file in files {
        let name = agent_name(&file);
        match fs::read_to_string(&file) {
            Ok(text) => {
                let parsed = parse(&name, &text);
                let converted = if agent == Agent::Codex { codex_toml(&parsed) } else { opencode_md(&parsed) };
                wanted.push((name, converted));
            },
            Err(error) => warnings.push(format!("agent {name} of the project {} not given to {}: {error}", holder.zone, label(agent))),
        }
    }
    wanted
}

/// Keeps in `<outer>/<inner>` one link per agent of `wanted`: kindric's links to agents no longer
/// wanted are taken out, anything else is left as it is.
#[allow(clippy::too_many_arguments)]
fn sync(holder: &Holder, outer: &Path, inner: &str, extension: &str, built: &Path, wanted: &[(String, String)], agent: Agent, warnings: &mut Vec<String>) {
    let suffix = format!(".{extension}");
    if let Ok(entries) = fs::read_dir(outer.join(inner)) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(name) = file.strip_suffix(&suffix) else {
                continue;
            };
            if !wanted.iter().any(|(wanted, _)| wanted == name) {
                // Not kindric's: `place_link` leaves it.
                let _ = place_link(outer, inner, &file, &built.join(&file), None);
            }
        }
    }
    for (name, text) in wanted {
        let file = format!("{name}{suffix}");
        match place_link(outer, inner, &file, &built.join(&file), Some(text)) {
            Ok(Placed::Laid(problems)) => warnings.extend(problems),
            Ok(Placed::Absent) => {},
            Ok(Placed::NotOurs(path)) => {
                warnings.push(format!("agent {name} of the project {} not given to {}: {} exists and was not written by kindric", holder.zone, label(agent), path.display()))
            },
            Err(error) => warnings.push(format!("agent {name} of the project {} not given to {}: {error}", holder.zone, label(agent))),
        }
    }
    // Only when empty: whatever else is in it stays.
    let _ = fs::remove_dir(outer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent;
    use crate::files::{self, test_dir};

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A configuration, a memory and a home under a fresh folder, with the accounts given, and
    /// `~/repo` a repository (a `.git` folder) holding the zone `api` at `~/repo/api`.
    fn setup(label: &str, accounts: &[(&str, Agent)], header: &str) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("project-agents-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for (account, kind) in accounts {
            fs::create_dir_all(paths.account_dir(account)).unwrap();
            agent::write(&paths.account_dir(account), *kind).unwrap();
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        fs::create_dir_all(root.join("home/repo/.git/info")).unwrap();
        fs::create_dir_all(root.join("home/repo/api/src")).unwrap();
        write(&root.join("home/.kindric/memory/projets/api/claude.md"), &format!("---\n{header}\n---\n"));
        (root, paths)
    }

    const REVIEWER: &str = "---\nname: reviewer\ndescription: \"Reviews a diff\"\ntools: Read, Grep\nmodel: haiku\n---\nList the bugs.\nSay \"done\".\n";

    #[test]
    fn an_agent_of_claude_code_reads_its_header_and_keeps_its_instructions() {
        let agent = parse("reviewer", REVIEWER);
        assert_eq!(agent.description, "Reviews a diff");
        assert_eq!(agent.tools, Some(vec!["Read".to_string(), "Grep".to_string()]));
        assert_eq!(agent.dropped, vec!["model".to_string()]);
        assert_eq!(agent.instructions, "List the bugs.\nSay \"done\".\n");
        let listed = parse("writer", "---\ndescription: d\ntools:\n  - Write\n  - Bash\n---\nWrite.\n");
        assert_eq!(listed.tools, Some(vec!["Write".to_string(), "Bash".to_string()]));
        let bare = parse("bare", "Just do it.\n");
        assert_eq!((bare.description.as_str(), bare.tools.clone(), bare.instructions.as_str()), ("", None, "Just do it.\n"));
    }

    #[test]
    fn codex_gets_name_description_and_instructions_and_opencode_a_subagent_without_the_tools_it_lacks() {
        let agent = parse("reviewer", REVIEWER);
        let toml: toml::Value = toml::from_str(&codex_toml(&agent)).unwrap();
        assert_eq!(toml["name"].as_str(), Some("reviewer"));
        assert_eq!(toml["description"].as_str(), Some("Reviews a diff"));
        assert_eq!(toml["developer_instructions"].as_str(), Some("List the bugs.\nSay \"done\".\n"));
        assert_eq!(
            opencode_md(&agent),
            "---\ndescription: \"Reviews a diff\"\nmode: subagent\ntools:\n  write: false\n  edit: false\n  bash: false\n---\nList the bugs.\nSay \"done\".\n"
        );
        let writer = parse("writer", "---\ndescription: d\ntools: Read, Edit, Bash\n---\nWrite.\n");
        assert_eq!(opencode_md(&writer), "---\ndescription: \"d\"\nmode: subagent\n---\nWrite.\n");
        assert_eq!(opencode_md(&parse("bare", "Do.\n")), "---\ndescription: \"\"\nmode: subagent\n---\nDo.\n", "no list: every tool");
    }

    fn codex_link(root: &Path, name: &str) -> PathBuf {
        root.join("home/repo/api/.codex/agents").join(format!("{name}.toml"))
    }

    fn opencode_link(root: &Path, name: &str) -> PathBuf {
        root.join("home/repo/api/.opencode/agent").join(format!("{name}.md"))
    }

    #[test]
    fn each_agent_is_linked_for_codex_and_opencode_kept_out_of_git_and_taken_back() {
        let (root, paths) = setup("laid", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)], "directory: ~/repo/api");
        write(&project_dir(&paths, "api").join("agents/reviewer.md"), REVIEWER);
        write(&project_dir(&paths, "api").join("agents/helper.md"), "---\ndescription: helps\n---\nHelp.\n");
        assert_eq!(links(&paths, &root.join("home/repo/api/src")), Vec::<String>::new());
        assert!(fs::read_to_string(codex_link(&root, "reviewer")).unwrap().contains("developer_instructions"));
        assert!(fs::read_to_string(opencode_link(&root, "helper")).unwrap().contains("mode: subagent"));
        let exclude = fs::read_to_string(root.join("home/repo/.git/info/exclude")).unwrap();
        for line in ["/api/.codex/agents/reviewer.toml", "/api/.codex/agents/helper.toml", "/api/.opencode/agent/reviewer.md", "/api/.opencode/agent/helper.md"] {
            assert!(exclude.lines().any(|known| known == line), "{line} in {exclude}");
        }

        fs::remove_file(project_dir(&paths, "api").join("agents/helper.md")).unwrap();
        links(&paths, &root.join("home/repo/api"));
        assert!(fs::symlink_metadata(codex_link(&root, "helper")).is_err());
        assert!(fs::symlink_metadata(opencode_link(&root, "helper")).is_err());
        assert!(codex_link(&root, "reviewer").is_file());

        fs::remove_file(project_dir(&paths, "api").join("agents/reviewer.md")).unwrap();
        links(&paths, &root.join("home/repo/api"));
        assert!(!root.join("home/repo/api/.codex").exists() && !root.join("home/repo/api/.opencode").exists(), "empty folders go");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_of_the_user_is_never_touched_and_a_zone_not_for_an_account_gives_nothing() {
        let (root, paths) = setup("user", &[("cx", Agent::Codex)], "directory: ~/repo/api");
        write(&project_dir(&paths, "api").join("agents/reviewer.md"), REVIEWER);
        write(&codex_link(&root, "reviewer"), "mine");
        write(&codex_link(&root, "own"), "mine too");
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("agent reviewer of the project api not given to Codex") && warnings[0].contains("not written by kindric"));
        assert_eq!(fs::read_to_string(codex_link(&root, "reviewer")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(codex_link(&root, "own")).unwrap(), "mine too");
        assert!(!root.join("home/repo/api/.opencode").exists(), "no OpenCode account, no link");
        fs::remove_dir_all(root).unwrap();

        let (root, paths) = setup("refused", &[("cx", Agent::Codex)], "directory: ~/repo/api\naccounts: someone");
        write(&project_dir(&paths, "api").join("agents/reviewer.md"), REVIEWER);
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert!(warnings.iter().any(|warning| warning.contains("the account cx would read them")), "{warnings:?}");
        assert!(fs::symlink_metadata(codex_link(&root, "reviewer")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
