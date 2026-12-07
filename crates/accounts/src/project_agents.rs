//! What Codex and OpenCode receive of the agents of `projects.rs`. Each agent of a zone, written
//! in Claude Code's format, is converted, written in kindric's data folder and linked from
//! `<folder of the zone>/.codex/agents/<agent>.toml`, which Codex reads only in a project the
//! account trusts, and from `<folder of the zone>/.opencode/agent/<agent>.md`. The links stay out
//! of git through `.git/info/exclude`. Every account of that agent working in the folder reads
//! them: they are laid only when every one of them is admitted by the zone. A file kindric did not
//! lay is never touched.
//!
//! The agents of all sessions (`global/agents/`) go to each Codex and OpenCode account the same
//! way, linked from the folder the account reads its own agents in, when it starts: a project's
//! agent of the same name is given in its place.

use std::fs;
use std::path::{Path, PathBuf};

use crate::agent::Agent;
use crate::codex_project::{Placed, agent_accounts, place_account_link, place_link, quoted, refused};
use crate::memory::{Holder, Memory};
use crate::opencode;
use crate::paths::Paths;
use crate::projects;
use crate::shared;

/// In kindric's data folder: the agents converted for Codex and OpenCode, by zone.
const BUILT_DIR: &str = "project-agents";
/// In kindric's data folder: the agents of all sessions converted for each Codex and OpenCode
/// account.
const BUILT_GLOBAL_DIR: &str = "global-agents";

/// How `sync` lays a link: `place_link` or `place_account_link`.
type Lay = fn(&Path, &str, &str, &Path, Option<&str>) -> std::io::Result<Placed>;

/// An agent read from Claude Code's format: the fields both other agents can take, and what they
/// cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentFile {
    pub name: String,
    pub description: String,
    /// The tools it may use; none when the file does not say, so every tool.
    pub tools: Option<Vec<String>>,
    /// The model it runs on, as written (`sonnet`, `inherit`, an id…); none when the file does
    /// not say. Neither Codex nor OpenCode receives it: their models have other names.
    pub model: Option<String>,
    /// The other fields of its header, `model` among them, which neither Codex nor OpenCode
    /// receives.
    pub dropped: Vec<String>,
    pub instructions: String,
}

/// Reads `text`, an agent whose file is named `name`, in Claude Code's format: a header between
/// two lines `---`, `key: value` each, a value going on over the indented lines below it (`|`
/// keeps their lines, `>` and a plain value join them), `tools` a list after commas, in `[...]`
/// or on `- ` lines; then the instructions. Its `name:` is kept when it can name a file.
pub fn parse(name: &str, text: &str) -> AgentFile {
    let mut agent = AgentFile { name: name.to_string(), description: String::new(), tools: None, model: None, dropped: Vec::new(), instructions: text.to_string() };
    let bare = |line: &str| line.trim_end_matches(['\r', '\n']).to_string();
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|first| bare(first) == "---") else {
        return agent;
    };
    let mut consumed = first.len();
    let mut header: Vec<String> = Vec::new();
    let mut closed = false;
    for line in lines {
        consumed += line.len();
        if bare(line) == "---" {
            closed = true;
            break;
        }
        header.push(bare(line));
    }
    if !closed {
        return agent;
    }
    agent.instructions = text[consumed..].to_string();
    // `- item` at the start of a line goes on the key above, as YAML reads a list.
    let continues = |line: &str| line.starts_with([' ', '\t', '-']) || line.trim().is_empty();
    let mut index = 0;
    while index < header.len() {
        let line = &header[index];
        index += 1;
        if continues(line) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let mut more: Vec<&str> = Vec::new();
        while index < header.len() && continues(&header[index]) {
            more.push(header[index].trim());
            index += 1;
        }
        match key {
            "name" => {
                let named = unquoted(value);
                if is_file_name(&named) {
                    agent.name = named;
                }
            },
            "description" => agent.description = scalar(value, &more),
            "tools" => agent.tools = Some(tool_list(value, &more)),
            "model" => {
                agent.model = Some(scalar(value, &more)).filter(|model| !model.is_empty());
                agent.dropped.push(key.to_string());
            },
            other => agent.dropped.push(other.to_string()),
        }
    }
    agent
}

/// A name that can name a file of its own: letters, digits, `-`, `_` and `.`, not first.
fn is_file_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter))
}

/// A value of the header with the lines that go on below it.
fn scalar(value: &str, more: &[&str]) -> String {
    let filled = || more.iter().copied().filter(|line| !line.is_empty());
    if value.starts_with('|') {
        return more.join("\n").trim_end().to_string();
    }
    if value.starts_with('>') {
        return filled().collect::<Vec<_>>().join(" ");
    }
    let mut text = unquoted(value);
    for line in filled() {
        text.push(' ');
        text.push_str(line);
    }
    text
}

/// The tools of `tools:`: `Read, Grep`, `[Read, Grep]` or `- Read` lines.
fn tool_list(value: &str, more: &[&str]) -> Vec<String> {
    let inline = value.trim_start_matches('[').trim_end_matches(']');
    let listed = more.iter().filter_map(|line| line.strip_prefix("- ").or_else(|| line.strip_prefix('-')));
    inline.split(',').chain(listed).map(unquoted).filter(|tool| !tool.is_empty()).collect()
}

fn label(agent: Agent) -> &'static str {
    if agent == Agent::Codex { "Codex" } else { "OpenCode" }
}

/// `text` without its quotes, the escapes of a double-quoted value read.
fn unquoted(text: &str) -> String {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix('\'').and_then(|text| text.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    let Some(inner) = text.strip_prefix('"').and_then(|text| text.strip_suffix('"')) else {
        return text.to_string();
    };
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(letter) = chars.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let code: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&code, 16).ok().and_then(char::from_u32) {
                    Some(letter) => out.push(letter),
                    None => out.push_str(&format!("\\u{code}")),
                }
            },
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// What the description says, or when it is empty the first line of the instructions, or the
/// name: Codex and OpenCode want one to tell when to call the agent.
fn description_of(agent: &AgentFile) -> String {
    if !agent.description.trim().is_empty() {
        return agent.description.clone();
    }
    let first = agent.instructions.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or(&agent.name);
    first.chars().take(200).collect()
}

/// What a list of tools lets an agent do: write files, run commands. `Bash(git:*)` is Bash, for
/// some commands.
fn writes_and_runs(tools: &[String]) -> (bool, bool) {
    let has = |names: &[&str]| tools.iter().any(|tool| names.contains(&tool.split('(').next().unwrap_or(tool).trim()));
    (has(&["Write", "Edit", "MultiEdit", "NotebookEdit"]), has(&["Bash"]))
}

/// The agent as Codex reads it: `name`, `description`, `developer_instructions`. Codex has no list
/// of tools: one that neither writes nor runs commands makes the role `read-only`, Codex's sandbox
/// for it; any other list is not carried.
pub fn codex_toml(agent: &AgentFile) -> String {
    let read_only = agent.tools.as_deref().is_some_and(|tools| writes_and_runs(tools) == (false, false));
    format!(
        "name = {}\ndescription = {}\ndeveloper_instructions = {}\n{}",
        quoted(&agent.name),
        quoted(&description_of(agent)),
        quoted(&agent.instructions),
        if read_only { "sandbox_mode = \"read-only\"\n" } else { "" }
    )
}

/// The agent as OpenCode reads it: a subagent with its description and instructions. A list of
/// tools without a tool that writes or runs commands turns those off.
pub fn opencode_md(agent: &AgentFile) -> String {
    let mut header = format!("---\ndescription: {}\nmode: subagent\n", quoted(&description_of(agent)));
    if let Some(tools) = &agent.tools {
        let (writes, runs) = writes_and_runs(tools);
        let mut off = Vec::new();
        if !writes {
            off.extend(["write", "edit"]);
        }
        if !runs {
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
            let folder = holder.folder.join(outer);
            let whose = format!("of the project {}", holder.zone);
            sync(&folder, inner, extension, &built, &wanted, &whose, agent, place_link, &mut warnings);
            // Only when empty: whatever else is in it stays.
            let _ = fs::remove_dir(folder);
        }
    }
    warnings
}

/// Where an account of `agent` whose folder is `account_dir` reads agents of its own: the folder
/// holding them, their folder and their extension; none for Claude Code, which gets the plugin
/// `global`.
pub(crate) fn account_spot(agent: Agent, account_dir: &Path) -> Option<(PathBuf, &'static str, &'static str)> {
    match agent {
        Agent::Codex => Some((account_dir.to_path_buf(), "agents", "toml")),
        Agent::OpenCode => Some((opencode::config_dir(account_dir), "agent", "md")),
        Agent::ClaudeCode => None,
    }
}

/// Why the account of `agent` in `account_dir` cannot get the agents of all sessions: its folder
/// of agents is a link to the user's own (OpenCode shares `agent/` with the user's configuration),
/// where kindric writes nothing. None when it can.
pub(crate) fn global_refusal(agent: Agent, account_dir: &Path) -> Option<String> {
    let (outer, inner, _) = account_spot(agent, account_dir)?;
    let folder = outer.join(inner);
    shared::is_link(&folder).then(|| {
        let target = fs::read_link(&folder).map(|target| target.display().to_string()).unwrap_or_else(|_| "another folder".into());
        format!("{} leads to {target}, a folder of yours kindric does not write in", folder.display())
    })
}

/// Where kindric links the agent `name` of all sessions for the account `account` of `agent`, and
/// the file it writes it in; none for Claude Code.
pub(crate) fn global_spot(paths: &Paths, account: &str, agent: Agent, name: &str) -> Option<(PathBuf, PathBuf)> {
    let (outer, inner, extension) = account_spot(agent, &paths.account_dir(account))?;
    let file = format!("{name}.{extension}");
    Some((outer.join(inner).join(&file), paths.kindric_data_dir()?.join(BUILT_GLOBAL_DIR).join(account).join(file)))
}

/// Lays the agents of all sessions where the account `account` of `agent` reads its own, but those
/// a project of `directory` gives under the same name, and takes back kindric's other links there;
/// returns the warnings.
pub fn global_links(paths: &Paths, account: &str, agent: Agent, directory: &Path) -> Vec<String> {
    let account_dir = paths.account_dir(account);
    let (Some((outer, inner, extension)), Some(data_dir)) = (account_spot(agent, &account_dir), paths.kindric_data_dir()) else {
        return Vec::new();
    };
    let (files, left_out) = projects::global_agents(paths);
    if let Some(reason) = global_refusal(agent, &account_dir) {
        return if files.is_empty() { Vec::new() } else { vec![format!("agents of all sessions not given to {account}: {reason}")] };
    }
    let mut warnings = left_out;
    let taken = given_by_projects(paths, directory, agent);
    let mut wanted: Vec<(String, String)> = Vec::new();
    for file in files {
        let stem = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        match fs::read_to_string(&file) {
            Ok(text) => {
                let parsed = parse(&stem, &text);
                if taken.contains(&parsed.name) || wanted.iter().any(|(name, _)| *name == parsed.name) {
                    continue;
                }
                let converted = if agent == Agent::Codex { codex_toml(&parsed) } else { opencode_md(&parsed) };
                wanted.push((parsed.name, converted));
            },
            Err(error) => warnings.push(format!("agent {stem} of all sessions not given to {account}: {error}")),
        }
    }
    let built = data_dir.join(BUILT_GLOBAL_DIR).join(account);
    sync(&outer, inner, extension, &built, &wanted, "of all sessions", agent, place_account_link, &mut warnings);
    warnings
}

/// The names of the agents the projects holding `directory` give to `agent`.
pub(crate) fn given_by_projects(paths: &Paths, directory: &Path, agent: Agent) -> Vec<String> {
    let (Some(home), Ok(root)) = (paths.home(), Memory::default_root_for(paths)) else {
        return Vec::new();
    };
    let memory = Memory::at(root);
    if !memory.exists() {
        return Vec::new();
    }
    let (Ok((holders, _)), Ok(readers)) = (memory.holders(directory, home), agent_accounts(paths, &[agent])) else {
        return Vec::new();
    };
    let mut ignored = Vec::new();
    holders.iter().flat_map(|holder| wanted_agents(paths, holder, &readers, agent, &mut ignored)).map(|(name, _)| name).collect()
}

/// The agents of the zone converted for `agent`, `(file name, text)`: none when no account runs
/// it, or one that does is not admitted by the zone.
fn wanted_agents(paths: &Paths, holder: &Holder, readers: &[(String, bool)], agent: Agent, warnings: &mut Vec<String>) -> Vec<(String, String)> {
    if readers.is_empty() {
        return Vec::new();
    }
    let (files, left_out) = projects::zone_agents(paths, &holder.zone);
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
    warnings.extend(left_out);
    let mut wanted = Vec::new();
    for file in files {
        let name = projects::agent_name(&file);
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

/// Keeps in `<outer>/<inner>` one link per agent of `wanted`, laid by `lay`: kindric's links to
/// agents no longer wanted are taken out, anything else is left as it is. `whose` names where the
/// agents come from in the warnings.
#[allow(clippy::too_many_arguments)]
fn sync(outer: &Path, inner: &str, extension: &str, built: &Path, wanted: &[(String, String)], whose: &str, agent: Agent, lay: Lay, warnings: &mut Vec<String>) {
    let suffix = format!(".{extension}");
    if let Ok(entries) = fs::read_dir(outer.join(inner)) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(name) = file.strip_suffix(&suffix) else {
                continue;
            };
            if !wanted.iter().any(|(wanted, _)| wanted == name) {
                // Not kindric's: `lay` leaves it.
                let _ = lay(outer, inner, &file, &built.join(&file), None);
                let _ = fs::remove_file(built.join(&file));
            }
        }
    }
    for (name, text) in wanted {
        let file = format!("{name}{suffix}");
        match lay(outer, inner, &file, &built.join(&file), Some(text)) {
            Ok(Placed::Laid(problems)) => warnings.extend(problems),
            Ok(Placed::Absent) => {},
            Ok(Placed::NotOurs(path)) => {
                warnings.push(format!("agent {name} {whose} not given to {}: {} exists and was not written by kindric", label(agent), path.display()))
            },
            Err(error) => warnings.push(format!("agent {name} {whose} not given to {}: {error}", label(agent))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent;
    use crate::files::{self, test_dir};
    use crate::projects::{global_agents_dir, project_dir};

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
        assert_eq!(toml["sandbox_mode"].as_str(), Some("read-only"), "Read and Grep only: Codex's read-only sandbox");
        let sandbox = |tools: &str| {
            let text = format!("---\ndescription: d\ntools: {tools}\n---\nx\n");
            toml::from_str::<toml::Value>(&codex_toml(&parse("a", &text))).unwrap().get("sandbox_mode").map(|mode| mode.to_string())
        };
        assert_eq!(sandbox("Read, Bash(git:*)"), None, "a command can write: not carried");
        assert_eq!(sandbox("Read, Edit"), None);
        assert_eq!(toml::from_str::<toml::Value>(&codex_toml(&parse("b", "Do.\n"))).unwrap().get("sandbox_mode"), None, "no list: every tool");
        assert_eq!(
            opencode_md(&agent),
            "---\ndescription: \"Reviews a diff\"\nmode: subagent\ntools:\n  write: false\n  edit: false\n  bash: false\n---\nList the bugs.\nSay \"done\".\n"
        );
        let writer = parse("writer", "---\ndescription: d\ntools: Read, Edit, Bash\n---\nWrite.\n");
        assert_eq!(opencode_md(&writer), "---\ndescription: \"d\"\nmode: subagent\n---\nWrite.\n");
        assert_eq!(opencode_md(&parse("bare", "Do.\n")), "---\ndescription: \"Do.\"\nmode: subagent\n---\nDo.\n", "no list: every tool");
    }

    #[test]
    fn a_header_reads_its_name_folded_and_quoted_values_and_its_lists() {
        let text = "---\nname: tester\ndescription: |\n  Runs the tests.\n  Use it after a change.\ntools: [Read, \"Bash(git:*)\"]\n---\nTest.\n";
        let agent = parse("file-name", text);
        assert_eq!(agent.name, "tester");
        assert_eq!(agent.description, "Runs the tests.\nUse it after a change.");
        assert_eq!(agent.tools, Some(vec!["Read".to_string(), "Bash(git:*)".to_string()]));
        assert!(!opencode_md(&agent).contains("bash: false"), "Bash(git:*) is Bash");
        let folded = parse("f", "---\ndescription: >\n  one\n  two\n---\n");
        assert_eq!(folded.description, "one two");
        let escaped = parse("e", "---\ndescription: \"say \\\"hi\\\"\\nthen go\"\n---\nGo.\n");
        assert_eq!(escaped.description, "say \"hi\"\nthen go");
        assert_eq!(parse("p", "---\nname: ../escape\n---\n").name, "p", "a name that cannot name a file is not kept");
    }

    #[test]
    fn only_a_line_of_three_dashes_closes_the_header() {
        assert_eq!(parse("a", "---\n---\nBody.\n").instructions, "Body.\n", "an empty header");
        let open = parse("b", "---\ndescription: d\n----\nBody.\n");
        assert_eq!(open.description, "", "never closed: the whole file is the instructions");
        assert_eq!(open.instructions, "---\ndescription: d\n----\nBody.\n");
    }

    #[test]
    fn an_empty_description_takes_the_first_line_and_del_is_escaped_for_toml() {
        let bare = parse("helper", "\nHelp with the release.\nThen stop.\n");
        let toml: toml::Value = toml::from_str(&codex_toml(&bare)).unwrap();
        assert_eq!(toml["description"].as_str(), Some("Help with the release."));
        assert!(opencode_md(&bare).contains("description: \"Help with the release.\""));
        let del = parse("d", "---\ndescription: a\u{7f}b\n---\nx\n");
        let toml: toml::Value = toml::from_str(&codex_toml(&del)).unwrap();
        assert_eq!(toml["description"].as_str(), Some("a\u{7f}b"));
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

    fn global_agent(paths: &Paths, file: &str, text: &str) {
        write(&global_agents_dir(paths).join(format!("{file}.md")), text);
    }

    #[test]
    fn the_agents_of_all_sessions_are_linked_in_each_account_a_project_giving_its_own_in_their_place() {
        let (root, paths) = setup("global", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)], "directory: ~/repo/api");
        // The accounts' folders under a repository, as when the home directory is one.
        fs::create_dir_all(root.join(".git/info")).unwrap();
        global_agent(&paths, "reviewer", REVIEWER);
        global_agent(&paths, "helper", "---\ndescription: all\n---\nHelp everywhere.\n");
        write(&project_dir(&paths, "api").join("agents/helper.md"), "---\ndescription: api\n---\nHelp here.\n");
        let (codex, opencode) = (paths.account_dir("cx").join("agents"), paths.account_dir("oc").join("config/opencode/agent"));

        assert_eq!(global_links(&paths, "cx", Agent::Codex, &root.join("home/repo/api/src")), Vec::<String>::new());
        assert!(fs::symlink_metadata(codex.join("reviewer.toml")).unwrap().file_type().is_symlink(), "a link into kindric's data");
        assert!(fs::read_to_string(codex.join("reviewer.toml")).unwrap().contains("developer_instructions = \"List the bugs."));
        assert!(fs::symlink_metadata(codex.join("helper.toml")).is_err(), "the project gives its own helper");
        assert!(!root.join(".git/info/exclude").exists(), "nothing written in a repository holding the account");

        assert_eq!(global_links(&paths, "cx", Agent::Codex, &root.join("home/elsewhere")), Vec::<String>::new());
        assert!(fs::read_to_string(codex.join("helper.toml")).unwrap().contains("Help everywhere."), "no project to win there");

        assert_eq!(global_links(&paths, "oc", Agent::OpenCode, &root.join("home/elsewhere")), Vec::<String>::new());
        assert!(fs::read_to_string(opencode.join("reviewer.md")).unwrap().contains("mode: subagent"));

        fs::remove_file(global_agents_dir(&paths).join("reviewer.md")).unwrap();
        global_links(&paths, "cx", Agent::Codex, &root.join("home/elsewhere"));
        assert!(fs::symlink_metadata(codex.join("reviewer.toml")).is_err(), "an agent no longer of all sessions is taken back");
        assert!(codex.join("helper.toml").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_agent_of_the_account_is_never_touched_and_a_folder_of_the_user_gets_nothing() {
        let (root, paths) = setup("global-user", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)], "directory: ~/repo/api");
        global_agent(&paths, "reviewer", REVIEWER);
        let codex = paths.account_dir("cx").join("agents");
        write(&codex.join("reviewer.toml"), "mine");
        write(&codex.join("own.toml"), "mine too");
        let warnings = global_links(&paths, "cx", Agent::Codex, &root.join("home"));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("agent reviewer of all sessions not given to Codex") && warnings[0].contains("not written by kindric"), "{warnings:?}");
        fs::remove_file(global_agents_dir(&paths).join("reviewer.md")).unwrap();
        global_links(&paths, "cx", Agent::Codex, &root.join("home"));
        assert_eq!(fs::read_to_string(codex.join("reviewer.toml")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(codex.join("own.toml")).unwrap(), "mine too");
        global_agent(&paths, "reviewer", REVIEWER);

        // OpenCode shares `agent/` with the user's own configuration: kindric writes nothing there.
        let users = root.join("home/.config/opencode/agent");
        fs::create_dir_all(&users).unwrap();
        let config = paths.account_dir("oc").join("config/opencode");
        fs::create_dir_all(&config).unwrap();
        shared::link_dir(&users, &config.join("agent")).unwrap();
        let warnings = global_links(&paths, "oc", Agent::OpenCode, &root.join("home"));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("agents of all sessions not given to oc") && warnings[0].contains("does not write in"), "{warnings:?}");
        assert_eq!(fs::read_dir(&users).unwrap().count(), 0, "the user's folder is left as it is");
        assert!(global_refusal(Agent::OpenCode, &paths.account_dir("oc")).is_some());
        assert!(global_refusal(Agent::Codex, &paths.account_dir("cx")).is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_agents_of_the_plugins_of_all_sessions_come_after_those_of_all_sessions() {
        let (root, paths) = setup("global-plugins", &[("cx", Agent::Codex)], "directory: ~/repo/api");
        global_agent(&paths, "reviewer", REVIEWER);
        let plugin = projects::global_mods_dir(&paths).join("tools/agents");
        write(&plugin.join("reviewer.md"), "---\ndescription: the plugin's\n---\nOther.\n");
        write(&plugin.join("builder.md"), "---\ndescription: builds\n---\nBuild.\n");
        let warnings = global_links(&paths, "cx", Agent::Codex, &root.join("home"));
        let codex = paths.account_dir("cx").join("agents");
        assert!(fs::read_to_string(codex.join("reviewer.toml")).unwrap().contains("List the bugs."), "the agent of all sessions wins");
        assert!(fs::read_to_string(codex.join("builder.toml")).unwrap().contains("Build."));
        assert!(warnings.iter().any(|warning| warning.contains("agent reviewer of the plugin tools of all sessions left out")), "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }
}
