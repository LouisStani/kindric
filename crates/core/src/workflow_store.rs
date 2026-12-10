//! The workflows the user keeps (decisions 751, 752): one JSON file each in `workflows/defs`, named
//! after the workflow. Writing checks the workflow first, so that an agent that writes one gets its
//! problems back and mends them; the page and the agents share these files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde_json::Value;

use crate::workflow::{self, Kind, Workflow};

fn defs(root: &Path) -> PathBuf {
    root.join("defs")
}

/// The file name of a workflow: its name in lower case, every run of other characters as one `-`.
/// None when nothing is left.
pub fn slug(name: &str) -> Option<String> {
    let mut slug = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-').to_string();
    (!slug.is_empty()).then_some(slug)
}

fn file_of(root: &Path, name: &str) -> Result<PathBuf, String> {
    let slug = slug(name).ok_or_else(|| format!("« {name} » is no name for a workflow: give it letters or digits"))?;
    Ok(defs(root).join(format!("{slug}.json")))
}

/// A workflow as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub name: String,
    pub agents: usize,
    pub tools: usize,
    /// Why it cannot run; a file that cannot be read says so here.
    pub problems: Vec<String>,
    /// The folders it works in, which give its projects (Workflow::folders).
    pub folders: Vec<String>,
}

/// The workflows kept, by name.
pub fn list(root: &Path) -> io::Result<Vec<Summary>> {
    let entries = match fs::read_dir(defs(root)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut list = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        list.push(match read_file(&path) {
            Ok(workflow) => {
                let agents = workflow.blocks.iter().filter(|block| matches!(block.kind, Kind::Agent { .. })).count();
                let (tools, problems, folders) = (workflow.blocks.len() - agents, workflow::problems(&workflow), workflow.folders());
                Summary { name: workflow.name, agents, tools, problems, folders }
            }
            Err(problem) => Summary { name: stem, agents: 0, tools: 0, problems: vec![problem], folders: Vec::new() },
        });
    }
    list.sort_by_key(|summary| summary.name.to_lowercase());
    Ok(list)
}

fn read_file(path: &Path) -> Result<Workflow, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{} is not a workflow: {error}", path.display()))
}

/// The workflow named `name`.
pub fn read(root: &Path, name: &str) -> Result<Workflow, String> {
    let path = file_of(root, name)?;
    if !path.exists() {
        return Err(format!("no workflow is named « {name} »: list_workflows gives their names"));
    }
    read_file(&path)
}

/// Checks `given` and keeps it, in place of the workflow of the same name. A block given without a
/// position keeps the one it had, so that a workflow written again stays where the user put it;
/// a workflow given without a folder keeps its own, so that it stays in its project.
/// Err: every problem, one sentence each; nothing is written then.
pub fn write(root: &Path, given: &Value) -> Result<Workflow, Vec<String>> {
    let mut workflow: Workflow = serde_json::from_value(given.clone()).map_err(|error| vec![format!("this is not a workflow: {error}")])?;
    let path = file_of(root, &workflow.name).map_err(|problem| vec![problem])?;
    let problems = workflow::problems(&workflow);
    if !problems.is_empty() {
        return Err(problems);
    }
    if let Ok(before) = read_file(&path) {
        if workflow.folder.is_none() {
            workflow.folder = before.folder;
        }
        for block in workflow.blocks.iter_mut().filter(|block| block.position.is_none()) {
            block.position = before.blocks.iter().find(|old| old.id == block.id).and_then(|old| old.position);
        }
    }
    let text = serde_json::to_string_pretty(&workflow).map_err(|error| vec![error.to_string()])?;
    let saved = create_private_dir(&defs(root)).and_then(|()| write_atomic(&path, &text));
    saved.map_err(|error| vec![format!("kindric could not keep the workflow in {}: {error}", path.display())])?;
    Ok(workflow)
}

/// Keeps a workflow the user is drawing in the page, even one that cannot run yet: its problems
/// come back to be shown. `previous`: the name it had, whose file goes when the name changed.
pub fn save_draft(root: &Path, workflow: &Workflow, previous: Option<&str>) -> Result<Vec<String>, String> {
    let path = file_of(root, &workflow.name)?;
    let text = serde_json::to_string_pretty(workflow).map_err(|error| error.to_string())?;
    create_private_dir(&defs(root)).and_then(|()| write_atomic(&path, &text)).map_err(|error| format!("kindric could not keep the workflow in {}: {error}", path.display()))?;
    if let Some(old) = previous.map(|name| file_of(root, name)).transpose()?.filter(|old| *old != path) {
        // The file a rename leaves behind; already gone is fine.
        let _ = fs::remove_file(old);
    }
    Ok(workflow::problems(workflow))
}

/// What an agent can build a workflow from: the accounts its agent blocks can run on, kindric's
/// agents (name, project, description), and the fields each tool gives back.
pub fn parts(accounts: &[String], agents: &[(String, Option<String>, String)]) -> String {
    let accounts = if accounts.is_empty() { "(none)".to_string() } else { accounts.join(", ") };
    let agents: Vec<String> = agents
        .iter()
        .map(|(name, zone, description)| {
            let place = zone.as_ref().map_or("every project".to_string(), |zone| format!("project {zone}"));
            let description = description.lines().next().unwrap_or_default();
            format!("- `{name}` ({place}): {description}")
        })
        .collect();
    let agents = if agents.is_empty() { "(none: an agent block then works as the session itself)".to_string() } else { agents.join("\n") };
    let tools: Vec<String> = [
        Kind::Script { command: String::new(), directory: String::new() },
        Kind::Http { method: String::new(), url: String::new(), body: String::new() },
        Kind::Page { url: String::new() },
    ]
    .iter()
    .map(|kind| {
        let name = match kind {
            Kind::Script { .. } => "script",
            Kind::Http { .. } => "http",
            _ => "page",
        };
        let fields: Vec<String> = kind.fields().iter().map(|field| format!("`{}` ({})", field.name, field.description)).collect();
        format!("- {name} gives {}", fields.join(", "))
    })
    .collect();
    format!("Accounts an agent block can run on: {accounts}\n\nAgents a block can hand its task to:\n{agents}\n\nTools:\n{}", tools.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-workflow-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn review(position: Option<[f64; 2]>) -> Value {
        let mut tests = json!({ "id": "tests", "kind": { "type": "script", "command": "cargo test", "directory": "~/p" } });
        if let Some(position) = position {
            tests["position"] = json!(position);
        }
        json!({ "name": "Review a PR", "blocks": [
            tests,
            { "id": "judge", "kind": { "type": "agent", "directory": "~/p", "prompt": "Judge {{tests.output}}",
              "output": [ { "name": "verdict", "kind": "text" } ] } } ],
          "links": [ { "from": "tests", "to": "judge" } ] })
    }

    #[test]
    fn names_become_file_names() {
        assert_eq!(slug("Review a PR!").as_deref(), Some("review-a-pr"));
        assert_eq!(slug("  été 2026 "), Some("t-2026".into()));
        assert_eq!(slug("!!!"), None);
    }

    #[test]
    fn a_workflow_is_kept_read_and_listed() {
        let root = temp_root("kept");
        assert_eq!(list(&root).unwrap(), Vec::new());
        let kept = write(&root, &review(Some([10.0, 20.0]))).unwrap();
        assert_eq!(read(&root, "review a pr").unwrap(), kept);
        let folders = vec!["~/p".to_string()];
        assert_eq!(list(&root).unwrap(), vec![Summary { name: "Review a PR".into(), agents: 1, tools: 1, problems: Vec::new(), folders }]);
        let again = write(&root, &review(None)).unwrap();
        assert_eq!(again.blocks[0].position, Some([10.0, 20.0]), "written again, it stays where the user put it");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_workflow_written_again_without_its_folder_stays_in_its_project() {
        let root = temp_root("folder");
        let mut made = review(None);
        made["folder"] = json!("~/web");
        write(&root, &made).unwrap();
        assert_eq!(write(&root, &review(None)).unwrap().folder.as_deref(), Some("~/web"));
        assert_eq!(list(&root).unwrap()[0].folders, vec!["~/web".to_string(), "~/p".to_string()], "its own folder, then its blocks', each once");
        made["folder"] = json!("~/api");
        assert_eq!(write(&root, &made).unwrap().folder.as_deref(), Some("~/api"), "a folder given replaces it");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_workflow_with_problems_is_not_kept() {
        let root = temp_root("refused");
        let mut wrong = review(None);
        wrong["links"] = json!([ { "from": "tests", "to": "nowhere" } ]);
        assert_eq!(
            write(&root, &wrong).unwrap_err(),
            vec!["Block « judge »: `{{tests.output}}` reads « tests », which no link leads from to « judge ».", "A link goes to « nowhere », which is no block."]
        );
        let not_one = write(&root, &json!({ "name": "x" })).unwrap_err();
        assert!(not_one[0].starts_with("this is not a workflow: missing field `blocks`"), "{not_one:?}");
        assert!(!root.exists(), "nothing written");
        assert!(read(&root, "Review a PR").unwrap_err().contains("list_workflows"));
    }

    #[test]
    fn the_parts_name_accounts_agents_and_what_tools_give() {
        let agents = vec![("fixer".to_string(), None, "Fixes failing tests.\nMore.".to_string()), ("reviewer".to_string(), Some("kindric".to_string()), "Reviews code.".to_string())];
        assert_eq!(
            parts(&["louis".to_string(), "pro".to_string()], &agents),
            "Accounts an agent block can run on: louis, pro\n\nAgents a block can hand its task to:\n\
- `fixer` (every project): Fixes failing tests.\n- `reviewer` (project kindric): Reviews code.\n\nTools:\n\
- script gives `ok` (the command exited with 0), `code` (its exit code), `output` (what it wrote, out then errors)\n\
- http gives `ok` (the status is 2xx), `status` (the HTTP status), `body` (the body of the answer)\n\
- page gives `ok` (the page was read), `text` (the text of the page)"
        );
    }

    #[test]
    fn a_draft_is_kept_with_its_problems_and_a_rename_moves_its_file() {
        let root = temp_root("draft");
        let mut draft: Workflow = serde_json::from_value(review(None)).unwrap();
        draft.links.clear();
        let problems = save_draft(&root, &draft, None).unwrap();
        assert_eq!(problems, vec!["Block « judge »: `{{tests.output}}` reads « tests », which no link leads from to « judge »."]);
        draft.name = "Review".into();
        save_draft(&root, &draft, Some("Review a PR")).unwrap();
        let names: Vec<String> = list(&root).unwrap().into_iter().map(|summary| summary.name).collect();
        assert_eq!(names, vec!["Review"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_listed_with_why() {
        let root = temp_root("broken");
        create_private_dir(&defs(&root)).unwrap();
        fs::write(defs(&root).join("old.json"), "{").unwrap();
        let listed = list(&root).unwrap();
        assert_eq!(listed[0].name, "old");
        assert!(listed[0].problems[0].contains("is not a workflow"));
        fs::remove_dir_all(&root).unwrap();
    }
}
