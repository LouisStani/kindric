//! How the session of an agent block gives its output (decisions 740, 744). The runner writes which
//! block a session runs; the session calls the `give_output` tool of kindric's MCP server, which
//! checks the output against what the block declared and leaves it for the runner. The block is
//! over at that call, not when the session stops.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::workflow::{Field, FieldKind, check_output};

/// The name of the MCP tool.
pub const TOOL: &str = "give_output";

/// `workflows` in the data directory.
pub fn root_in(data_dir: &Path) -> PathBuf {
    data_dir.join("workflows")
}

/// The block a session runs, with what it must give back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub run: String,
    pub block: String,
    pub fields: Vec<Field>,
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn checked(name: &str, what: &str) -> io::Result<()> {
    if is_safe_name(name) {
        Ok(())
    } else {
        Err(io::Error::other(format!("« {name} » is not a valid {what}")))
    }
}

fn assignment_file(root: &Path, session: &str) -> PathBuf {
    root.join("sessions").join(format!("{session}.json"))
}

fn output_file(root: &Path, run: &str, block: &str) -> PathBuf {
    root.join("outputs").join(run).join(format!("{block}.json"))
}

/// Writes that `session` runs the block; a loop that sends the work back to it writes it again.
pub fn assign(root: &Path, session: &str, assignment: &Assignment) -> io::Result<()> {
    checked(session, "session id")?;
    checked(&assignment.run, "run id")?;
    checked(&assignment.block, "block id")?;
    let file = assignment_file(root, session);
    if let Some(folder) = file.parent() {
        create_private_dir(folder)?;
    }
    let text = serde_json::to_string(assignment).map_err(io::Error::other)?;
    write_atomic(&file, &text)
}

/// The block `session` runs, if any.
pub fn assignment_of(root: &Path, session: &str) -> Option<Assignment> {
    if !is_safe_name(session) {
        return None;
    }
    let text = fs::read_to_string(assignment_file(root, session)).ok()?;
    serde_json::from_str(&text).ok()
}

/// What the agent is told at the end of its task: the fields to give and how.
pub fn instructions(fields: &[Field]) -> String {
    let lines: Vec<String> = fields
        .iter()
        .map(|field| {
            let kind = match field.kind {
                FieldKind::Text => "text",
                FieldKind::YesNo => "true or false",
                FieldKind::Number => "number",
            };
            let description = if field.description.trim().is_empty() { String::new() } else { format!(": {}", field.description.trim()) };
            format!("- `{}` ({kind}){description}", field.name)
        })
        .collect();
    format!(
        "This task is one block of a kindric workflow. When it is done, call the kindric MCP tool `{TOOL}` once, \
with `output` an object holding exactly these fields:\n{}\nThe workflow goes on only after that call.",
        lines.join("\n")
    )
}

/// The `give_output` tool: checks the output of the block `session` runs and leaves it for the
/// runner. The text answers the agent.
pub fn give(root: &Path, session: &str, given: &Value) -> Result<String, String> {
    let Some(assignment) = assignment_of(root, session) else {
        return Err(format!("this session runs no block of a kindric workflow: `{TOOL}` is only for those"));
    };
    let Some(given) = given.as_object() else {
        return Err(format!("`output` must be an object with the fields of the block:\n{}", instructions(&assignment.fields)));
    };
    let output = check_output(&assignment.fields, given).map_err(|problem| format!("{problem} Call `{TOOL}` again with the right fields."))?;
    let file = output_file(root, &assignment.run, &assignment.block);
    let written = file
        .parent()
        .map_or(Ok(()), create_private_dir)
        .and_then(|()| serde_json::to_string(&output).map_err(io::Error::other))
        .and_then(|text| write_atomic(&file, &text));
    written.map_err(|error| format!("kindric could not keep the output ({error}): call `{TOOL}` again"))?;
    // Given once: a second call is refused until a loop sends the work back here.
    let _ = fs::remove_file(assignment_file(root, session));
    Ok(format!("Output of « {} » given: the workflow goes on. Your task is done, stop here.", assignment.block))
}

/// The output a block's session gave, taken once by the runner.
pub fn take(root: &Path, run: &str, block: &str) -> io::Result<Option<Map<String, Value>>> {
    checked(run, "run id")?;
    checked(block, "block id")?;
    let file = output_file(root, run, block);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let output = serde_json::from_str(&text).map_err(io::Error::other)?;
    fs::remove_file(&file)?;
    Ok(Some(output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-workflow-output-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn assignment() -> Assignment {
        let fields = vec![
            Field { name: "ok".into(), kind: FieldKind::YesNo, description: "the text reads well".into() },
            Field { name: "notes".into(), kind: FieldKind::Text, description: String::new() },
        ];
        Assignment { run: "r1".into(), block: "text".into(), fields }
    }

    #[test]
    fn a_session_gives_its_output_once_and_the_runner_takes_it_once() {
        let root = temp_root("once");
        assign(&root, "s-1", &assignment()).unwrap();
        let wrong = give(&root, "s-1", &json!({ "ok": "yes" })).unwrap_err();
        assert!(wrong.starts_with("The output is not the one declared: `ok` must be true or false, `notes` is missing."), "{wrong}");
        assert_eq!(take(&root, "r1", "text").unwrap(), None, "nothing kept from a refused output");
        let given = give(&root, "s-1", &json!({ "ok": true, "notes": "fine", "more": 1 })).unwrap();
        assert!(given.contains("« text »"), "{given}");
        assert!(give(&root, "s-1", &json!({ "ok": true, "notes": "again" })).is_err(), "given once");
        assert_eq!(take(&root, "r1", "text").unwrap(), Some(json!({ "ok": true, "notes": "fine" }).as_object().unwrap().clone()));
        assert_eq!(take(&root, "r1", "text").unwrap(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_that_runs_no_block_is_told_so() {
        let root = temp_root("none");
        assert!(give(&root, "s-2", &json!({})).unwrap_err().contains("runs no block"));
        assert!(give(&root, "../x", &json!({})).is_err());
        assert!(assign(&root, "../x", &assignment()).is_err());
    }

    #[test]
    fn the_agent_is_told_each_field_to_give() {
        assert_eq!(
            instructions(&assignment().fields),
            "This task is one block of a kindric workflow. When it is done, call the kindric MCP tool `give_output` once, \
with `output` an object holding exactly these fields:\n- `ok` (true or false): the text reads well\n- `notes` (text)\n\
The workflow goes on only after that call."
        );
    }
}
