//! The agents kindric gives the sessions, as the settings show and write them: those of every
//! session in `global/agents/`, and those of each project in `projects/<zone>/agents/`, one
//! `<name>.md` each in Claude Code's format. `projects.rs` gives them to Claude Code and
//! `project_agents.rs` to Codex and OpenCode.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::codex_project::quoted;
use crate::error::{Error, Result, fail};
use crate::files;
use crate::memory::Memory;
use crate::paths::Paths;
use crate::project_agents::{AgentFile, parse};
use crate::projects::{AGENTS, agent_name, agents_in, global_agents_dir, project_dir};

/// The fields of the header the settings write; any other is kept as it is.
const WRITTEN: [&str; 4] = ["name", "description", "tools", "model"];

/// What Claude Code reads as « the model of the session », as no `model` field does.
const INHERIT: &str = "inherit";

/// An agent as the settings show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentView {
    pub name: String,
    /// Its file's name without `.md`: what tells two agents of one name apart.
    pub file: String,
    /// The project that gives it; none for every session.
    pub zone: Option<String>,
    pub description: String,
    /// None: every tool.
    pub tools: Option<Vec<String>>,
    /// The model it runs on (`sonnet`, an id…); none for the model of the session.
    pub model: Option<String>,
    /// The other fields of its header (`color`…), which only Claude Code reads.
    pub others: Vec<String>,
    pub instructions: String,
}

/// The agent being changed: where it is, and its file's name without `.md`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Previous {
    pub zone: Option<String>,
    pub file: String,
}

/// What the settings write for an agent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AgentInput {
    pub name: String,
    pub description: String,
    pub tools: Option<Vec<String>>,
    /// None: the model of the session.
    #[serde(default)]
    pub model: Option<String>,
    pub instructions: String,
}

/// The zones of the memory, sorted; none without a memory.
fn zones(paths: &Paths) -> Result<Vec<String>> {
    let Some(memory) = Memory::default_root_for(paths).ok().map(Memory::at).filter(Memory::exists) else {
        return Ok(Vec::new());
    };
    let mut names = memory.zone_names().map_err(|error| Error(format!("cannot read the projects of the memory: {error}")))?;
    names.sort();
    Ok(names)
}

/// The folder of the agents of the project `zone`, or of every session; refused for a zone the
/// memory does not have.
fn agents_dir(paths: &Paths, zone: Option<&str>) -> Result<PathBuf> {
    match zone {
        None => Ok(global_agents_dir(paths)),
        Some(zone) if zones(paths)?.iter().any(|known| known == zone) => Ok(project_dir(paths, zone).join(AGENTS)),
        Some(zone) => fail(format!("no project {zone} in the memory")),
    }
}

/// Every agent: those of every session, then those of each project, each in name order.
pub fn list(paths: &Paths) -> Result<Vec<AgentView>> {
    let places = std::iter::once(None).chain(zones(paths)?.into_iter().map(Some));
    let mut found = Vec::new();
    for zone in places {
        let dir = agents_dir(paths, zone.as_deref())?;
        let mut views: Vec<AgentView> = agents_in(&dir).iter().filter_map(|file| view(file, zone.clone())).collect();
        views.sort_by(|a, b| a.name.cmp(&b.name));
        found.extend(views);
    }
    Ok(found)
}

fn view(file: &Path, zone: Option<String>) -> Option<AgentView> {
    let text = fs::read_to_string(file).ok()?;
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    let AgentFile { name, description, tools, model, dropped, instructions } = parse(&stem, &text);
    let model = model.filter(|model| model != INHERIT);
    let others = dropped.into_iter().filter(|field| field != "model").collect();
    Some(AgentView { name, file: stem, zone, description, tools, model, others, instructions })
}

/// The agent file `<file>.md` of `dir`, when it is there; a name that would leave `dir` is not.
fn existing(dir: &Path, file: &str) -> Option<PathBuf> {
    let path = dir.join(format!("{file}.md"));
    (Path::new(file).file_name().is_some_and(|name| name == file) && path.is_file()).then_some(path)
}

/// Whether `a` and `b` are one file, as a disk that ignores case sees them too.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || fs::canonicalize(a).is_ok_and(|a| fs::canonicalize(b).is_ok_and(|b| a == b))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.starts_with(['.', '-']) && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter))
}

/// An alias (`sonnet`) or an id (`claude-sonnet-5-5`, `sonnet[1m]`): one word, written as it is.
fn valid_model(model: &str) -> bool {
    !model.is_empty() && model.len() <= 100 && model.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_.[]".contains(letter))
}

/// Writes `input` as an agent of the project `zone`, or of every session: in place of the agent
/// `previous` when it is one being changed, here or in another place (renamed or moved, its file
/// goes once the new one is written), keeping the fields of its header the settings do not write.
/// Refused when another agent there has the name.
pub fn save(paths: &Paths, zone: Option<&str>, previous: Option<&Previous>, input: &AgentInput) -> Result<PathBuf> {
    if !valid_name(&input.name) {
        return fail(format!("{:?} cannot name an agent: letters, digits, - _ and . only, up to 64", input.name));
    }
    if input.description.trim().is_empty() {
        return fail("an agent needs a description: it is how a session knows when to call it");
    }
    if let Some(model) = input.model.as_deref().filter(|model| !valid_model(model)) {
        return fail(format!("{model:?} cannot name a model: an alias as sonnet, or an id as claude-sonnet-5-5"));
    }
    let dir = agents_dir(paths, zone)?;
    let before = match previous {
        Some(previous) => Some(
            existing(&agents_dir(paths, previous.zone.as_deref())?, &previous.file)
                .ok_or_else(|| Error(format!("the agent {} is no longer there: read the list again", previous.file)))?,
        ),
        None => None,
    };
    let is_before = |file: &Path| before.as_deref().is_some_and(|before| same_file(file, before));
    if agents_in(&dir).iter().any(|file| agent_name(file) == input.name && !is_before(file)) {
        return fail(format!("{} already has an agent named {}", zone.unwrap_or("all sessions"), input.name));
    }
    let kept = match &before {
        Some(file) => fs::read_to_string(file).map(|text| other_fields(&text)).map_err(|error| Error(format!("cannot read {}: {error}", file.display())))?,
        None => String::new(),
    };
    let target = dir.join(format!("{}.md", input.name));
    let replaces = is_before(&target);
    if !replaces && target.exists() {
        return fail(format!("{} exists and is not the agent {}: left as it is", target.display(), input.name));
    }
    files::create_private_dir(&dir).map_err(|error| Error(format!("cannot create {}: {error}", dir.display())))?;
    files::write_atomic(&target, &text_of(input, &kept)).map_err(|error| Error(format!("cannot write {}: {error}", target.display())))?;
    if let Some(old) = before.filter(|_| !replaces) {
        fs::remove_file(&old).map_err(|error| Error(format!("{} written, but {} could not be removed: {error}", target.display(), old.display())))?;
    }
    Ok(target)
}

/// Takes the agent of the file `<file>.md` out of the project `zone`, or out of every session.
pub fn remove(paths: &Paths, zone: Option<&str>, file: &str) -> Result<()> {
    let dir = agents_dir(paths, zone)?;
    let Some(path) = existing(&dir, file) else {
        return fail(format!("{} has no agent file {file}.md", zone.unwrap_or("all sessions")));
    };
    fs::remove_file(&path).map_err(|error| Error(format!("cannot remove {}: {error}", path.display())))
}

/// The agent in Claude Code's format: `name`, `description`, `tools` when it has a list, `model`
/// when it has one, the fields `kept` as they were, then the instructions.
fn text_of(input: &AgentInput, kept: &str) -> String {
    let mut text = format!("---\nname: {}\ndescription: {}\n", input.name, quoted(input.description.trim()));
    if let Some(tools) = &input.tools {
        text.push_str(&format!("tools: {}\n", tools.join(", ")));
    }
    if let Some(model) = input.model.as_deref().filter(|model| *model != INHERIT) {
        text.push_str(&format!("model: {model}\n"));
    }
    text.push_str(kept);
    text.push_str("---\n");
    text.push_str(input.instructions.trim_end());
    text.push('\n');
    text
}

/// The lines of the header of `text` that belong to fields the settings do not write, each with
/// the indented lines that go on below it.
fn other_fields(text: &str) -> String {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return String::new();
    }
    let mut kept = String::new();
    let mut keeping = false;
    for line in lines {
        if line.trim_end() == "---" {
            return kept;
        }
        // A line of its own key; `- item` at the start of a line goes on the key above.
        if !line.starts_with([' ', '\t', '-'])
            && let Some((key, _)) = line.split_once(':')
        {
            keeping = !WRITTEN.contains(&key.trim());
        }
        if keeping {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    // Never closed: the file had no header.
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_dir;

    fn setup(label: &str) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("agents-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        fs::create_dir_all(root.join("home/.kindric/memory/projets/api")).unwrap();
        (root, paths)
    }

    fn previous(zone: Option<&str>, file: &str) -> Previous {
        Previous { zone: zone.map(String::from), file: file.into() }
    }

    fn input(name: &str, description: &str) -> AgentInput {
        AgentInput { name: name.into(), description: description.into(), tools: Some(vec!["Read".into(), "Grep".into()]), model: None, instructions: "Review.\n".into() }
    }

    #[test]
    fn an_agent_is_written_in_claude_codes_format_and_listed_with_its_place() {
        let (root, paths) = setup("save");
        let file = save(&paths, Some("api"), None, &input("reviewer", "Reviews a diff: use it \"after\" a change")).unwrap();
        assert_eq!(file, project_dir(&paths, "api").join("agents/reviewer.md"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "---\nname: reviewer\ndescription: \"Reviews a diff: use it \\\"after\\\" a change\"\ntools: Read, Grep\n---\nReview.\n"
        );
        save(&paths, None, None, &AgentInput { tools: None, ..input("helper", "Helps") }).unwrap();
        let listed = list(&paths).unwrap();
        assert_eq!(listed.iter().map(|agent| (agent.name.as_str(), agent.zone.as_deref())).collect::<Vec<_>>(), [("helper", None), ("reviewer", Some("api"))]);
        assert_eq!(listed[1].description, "Reviews a diff: use it \"after\" a change", "read back as written");
        assert_eq!(listed[0].tools, None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_change_keeps_the_other_fields_and_a_rename_takes_the_old_file_away() {
        let (root, paths) = setup("change");
        let dir = project_dir(&paths, "api").join("agents");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("old.md"), "---\nname: old\ndescription: d\nmodel: haiku\ncolor: |\n  red\n---\nDo.\n").unwrap();
        assert_eq!(list(&paths).unwrap()[0].model.as_deref(), Some("haiku"));
        assert_eq!(list(&paths).unwrap()[0].others, ["color"], "the model is a field of its own");
        save(&paths, Some("api"), Some(&previous(Some("api"), "old")), &AgentInput { model: Some("opus".into()), ..input("new", "New one") }).unwrap();
        assert!(!dir.join("old.md").exists());
        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "---\nname: new\ndescription: \"New one\"\ntools: Read, Grep\nmodel: opus\ncolor: |\n  red\n---\nReview.\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_model_of_the_session_writes_no_model_and_a_bad_model_is_refused() {
        let (root, paths) = setup("model");
        let global = global_agents_dir(&paths);
        fs::create_dir_all(&global).unwrap();
        fs::write(global.join("rev.md"), "---\nname: rev\ndescription: d\nmodel: inherit\n---\nDo.\n").unwrap();
        assert_eq!(list(&paths).unwrap()[0].model, None, "inherit is the model of the session");
        save(&paths, None, Some(&previous(None, "rev")), &input("rev", "Reviews")).unwrap();
        assert_eq!(fs::read_to_string(global.join("rev.md")).unwrap(), "---\nname: rev\ndescription: \"Reviews\"\ntools: Read, Grep\n---\nReview.\n");
        save(&paths, None, Some(&previous(None, "rev")), &AgentInput { model: Some("sonnet[1m]".into()), ..input("rev", "Reviews") }).unwrap();
        assert_eq!(list(&paths).unwrap()[0].model.as_deref(), Some("sonnet[1m]"));
        for bad in ["", "opus\ncolor: red", "a b", "x:y"] {
            let error = save(&paths, None, Some(&previous(None, "rev")), &AgentInput { model: Some(bad.into()), ..input("rev", "Reviews") }).unwrap_err();
            assert!(error.to_string().contains("cannot name a model"), "{bad:?}");
        }
        assert!(fs::read_to_string(global.join("rev.md")).unwrap().contains("model: sonnet[1m]\n"), "left as it was");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_taken_a_bad_name_an_empty_description_or_an_unknown_project_is_refused() {
        let (root, paths) = setup("refused");
        save(&paths, Some("api"), None, &input("reviewer", "Reviews")).unwrap();
        assert!(save(&paths, Some("api"), None, &input("reviewer", "again")).unwrap_err().to_string().contains("already has an agent named reviewer"));
        save(&paths, Some("api"), Some(&previous(Some("api"), "reviewer")), &input("reviewer", "changed")).unwrap();
        save(&paths, Some("api"), None, &input("other", "Other")).unwrap();
        assert!(save(&paths, Some("api"), Some(&previous(Some("api"), "other")), &input("reviewer", "x")).is_err(), "renamed onto another agent");
        for bad in ["", "../up", ".hidden", "a b", "-x"] {
            assert!(save(&paths, None, None, &input(bad, "d")).is_err(), "{bad:?}");
        }
        assert!(save(&paths, None, None, &input("ok", "  ")).unwrap_err().to_string().contains("needs a description"));
        assert!(save(&paths, Some("nowhere"), None, &input("ok", "d")).unwrap_err().to_string().contains("no project nowhere"));
        remove(&paths, Some("api"), "other").unwrap();
        assert!(remove(&paths, Some("api"), "other").is_err());
        assert_eq!(list(&paths).unwrap().len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_move_keeps_the_other_fields_and_two_files_of_one_name_are_told_apart() {
        let (root, paths) = setup("move");
        let global = global_agents_dir(&paths);
        fs::create_dir_all(&global).unwrap();
        fs::write(global.join("rev.md"), "---\nname: rev\ndescription: d\nmodel: haiku\ntools:\n- Read\n- Grep\n---\nDo.\n").unwrap();
        assert_eq!(list(&paths).unwrap()[0].tools, Some(vec!["Read".to_string(), "Grep".to_string()]), "a list at the start of the lines");
        let shown = list(&paths).unwrap().remove(0);
        save(&paths, Some("api"), Some(&previous(None, "rev")), &AgentInput { model: shown.model, ..input("rev", "Moved") }).unwrap();
        assert!(!global.join("rev.md").exists(), "moved, not copied");
        let moved = fs::read_to_string(project_dir(&paths, "api").join("agents/rev.md")).unwrap();
        assert_eq!(moved, "---\nname: rev\ndescription: \"Moved\"\ntools: Read, Grep\nmodel: haiku\n---\nReview.\n", "the model shown sent back, no stray tool line");

        fs::write(global.join("a.md"), "---\nname: twin\ndescription: first\n---\nA.\n").unwrap();
        fs::write(global.join("twin.md"), "---\nname: twin\ndescription: second\n---\nB.\n").unwrap();
        let twins: Vec<String> = list(&paths).unwrap().into_iter().filter(|agent| agent.name == "twin").map(|agent| agent.file).collect();
        assert_eq!(twins, ["a", "twin"]);
        remove(&paths, None, "twin").unwrap();
        assert!(global.join("a.md").exists() && !global.join("twin.md").exists(), "the file picked goes, not the first of the name");
        assert!(remove(&paths, None, "../api/agents/rev").is_err(), "a file name only");
        assert!(save(&paths, None, Some(&previous(None, "gone")), &input("x", "d")).unwrap_err().to_string().contains("no longer there"));
        fs::remove_dir_all(root).unwrap();
    }
}
