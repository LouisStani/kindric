//! How the session of an agent block gives its output (decisions 740, 744, 749). Each turn of a
//! block gets a ticket, written before the session is told its task, which names the ticket: the
//! session calls the `give_output` tool of kindric's MCP server with it, which checks the output
//! against what the block declared and leaves it for the runner. The block is over at that call,
//! not when the session stops. A ticket does not depend on the session's id, which the launcher
//! gives short, the server long, and `/clear` changes.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// The block a ticket was given for, with what it must give back.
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

fn ticket_file(root: &Path, ticket: &str) -> PathBuf {
    root.join("tickets").join(format!("{ticket}.json"))
}

fn output_file(root: &Path, run: &str, block: &str) -> PathBuf {
    root.join("outputs").join(run).join(format!("{block}.json"))
}

/// A new ticket: 128 random bits in hex, from the standard library's random hasher keys.
pub fn new_ticket() -> String {
    let mut ticket = String::new();
    for _ in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
        ticket.push_str(&format!("{:016x}", hasher.finish()));
    }
    ticket
}

/// Gives `ticket` to a turn of the block, and drops an output left by an earlier turn: only what
/// this turn gives counts.
pub fn assign(root: &Path, ticket: &str, assignment: &Assignment) -> io::Result<()> {
    checked(ticket, "ticket")?;
    checked(&assignment.run, "run id")?;
    checked(&assignment.block, "block id")?;
    discard(root, &assignment.run, &assignment.block)?;
    let file = ticket_file(root, ticket);
    if let Some(folder) = file.parent() {
        create_private_dir(folder)?;
    }
    let text = serde_json::to_string(assignment).map_err(io::Error::other)?;
    write_atomic(&file, &text)
}

/// Takes the ticket back: a late call with it is refused.
pub fn revoke(root: &Path, ticket: &str) -> io::Result<()> {
    checked(ticket, "ticket")?;
    match fs::remove_file(ticket_file(root, ticket)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Drops the output a block gave and nobody took.
pub fn discard(root: &Path, run: &str, block: &str) -> io::Result<()> {
    checked(run, "run id")?;
    checked(block, "block id")?;
    match fs::remove_file(output_file(root, run, block)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The ticket given to the block `block` of the pass `run` and not taken back, if any: a pass
/// saved before its file kept its tickets is taken up with it (decision 786).
pub fn ticket_of(root: &Path, run: &str, block: &str) -> Option<String> {
    fs::read_dir(root.join("tickets")).ok()?.find_map(|entry| {
        let name = entry.ok()?.file_name().into_string().ok()?;
        let ticket = name.strip_suffix(".json")?;
        let assignment = assignment_of(root, ticket)?;
        (assignment.run == run && assignment.block == block).then(|| ticket.to_string())
    })
}

fn assignment_of(root: &Path, ticket: &str) -> Option<Assignment> {
    if !is_safe_name(ticket) {
        return None;
    }
    let text = fs::read_to_string(ticket_file(root, ticket)).ok()?;
    let assignment: Assignment = serde_json::from_str(&text).ok()?;
    (is_safe_name(&assignment.run) && is_safe_name(&assignment.block)).then_some(assignment)
}

/// What the agent is told at the end of its task: the ticket, and the fields to give.
pub fn instructions(ticket: &str, fields: &[Field]) -> String {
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
with `ticket` \"{ticket}\" and `output` an object holding exactly these fields:\n{}\nThe workflow goes on only after that call.",
        lines.join("\n")
    )
}

/// The `give_output` tool: checks the output given with `ticket` and leaves it for the runner.
/// The text answers the agent.
pub fn give(root: &Path, ticket: &str, given: &Value) -> Result<String, String> {
    let Some(assignment) = assignment_of(root, ticket) else {
        return Err(format!(
            "no block of a kindric workflow waits for this ticket: `{TOOL}` is only for a workflow's task, with the ticket it gives, once"
        ));
    };
    let Some(given) = given.as_object() else {
        return Err(format!("`output` must be an object with the fields of the block:\n{}", instructions(ticket, &assignment.fields)));
    };
    let output = check_output(&assignment.fields, given).map_err(|problem| format!("{problem} Call `{TOOL}` again with the right fields."))?;
    let file = output_file(root, &assignment.run, &assignment.block);
    let written = file
        .parent()
        .map_or(Ok(()), create_private_dir)
        .and_then(|()| serde_json::to_string(&output).map_err(io::Error::other))
        .and_then(|text| write_atomic(&file, &text));
    written.map_err(|error| format!("kindric could not keep the output ({error}): call `{TOOL}` again"))?;
    // Given once: a second call is refused.
    let _ = fs::remove_file(ticket_file(root, ticket));
    Ok(format!("Output of « {} » given: the workflow goes on. Your task is done, stop here.", assignment.block))
}

/// The output a block's session gave, taken once by the runner. Err also for an output that cannot
/// be read, which is then dropped.
pub fn take(root: &Path, run: &str, block: &str) -> io::Result<Option<Map<String, Value>>> {
    checked(run, "run id")?;
    checked(block, "block id")?;
    let file = output_file(root, run, block);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            let _ = fs::remove_file(&file);
            return Err(error);
        }
    };
    fs::remove_file(&file)?;
    serde_json::from_str(&text).map(Some).map_err(io::Error::other)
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
    fn a_ticket_gives_its_output_once_and_the_runner_takes_it_once() {
        let root = temp_root("once");
        let ticket = new_ticket();
        assert_eq!(ticket.len(), 32);
        assert_ne!(ticket, new_ticket());
        assign(&root, &ticket, &assignment()).unwrap();
        let wrong = give(&root, &ticket, &json!({ "ok": "yes" })).unwrap_err();
        assert!(wrong.starts_with("The output is not the one declared: `ok` must be true or false, `notes` is missing."), "{wrong}");
        assert_eq!(take(&root, "r1", "text").unwrap(), None, "nothing kept from a refused output");
        let given = give(&root, &ticket, &json!({ "ok": true, "notes": "fine", "more": 1 })).unwrap();
        assert!(given.contains("« text »"), "{given}");
        assert!(give(&root, &ticket, &json!({ "ok": true, "notes": "again" })).is_err(), "given once");
        assert_eq!(take(&root, "r1", "text").unwrap(), Some(json!({ "ok": true, "notes": "fine" }).as_object().unwrap().clone()));
        assert_eq!(take(&root, "r1", "text").unwrap(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_revoked_ticket_and_an_earlier_output_never_count() {
        let root = temp_root("revoked");
        let old = new_ticket();
        assign(&root, &old, &assignment()).unwrap();
        revoke(&root, &old).unwrap();
        assert!(give(&root, &old, &json!({ "ok": true, "notes": "late" })).is_err());
        let first = new_ticket();
        assign(&root, &first, &assignment()).unwrap();
        give(&root, &first, &json!({ "ok": true, "notes": "first turn" })).unwrap();
        assign(&root, &new_ticket(), &assignment()).unwrap();
        assert_eq!(take(&root, "r1", "text").unwrap(), None, "a new turn drops what the last one left");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_output_that_cannot_be_read_is_dropped() {
        let root = temp_root("broken");
        let file = output_file(&root, "r1", "text");
        create_private_dir(file.parent().unwrap()).unwrap();
        fs::write(&file, "{").unwrap();
        assert!(take(&root, "r1", "text").is_err());
        assert_eq!(take(&root, "r1", "text").unwrap(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_call_without_a_ticket_writes_nothing() {
        let root = temp_root("none");
        assert!(give(&root, "nope", &json!({})).unwrap_err().contains("no block"));
        assert!(give(&root, "../x", &json!({})).is_err());
        assert!(assign(&root, "../x", &assignment()).is_err());
        assert!(!root.exists());
    }

    #[test]
    fn the_agent_is_told_its_ticket_and_each_field() {
        assert_eq!(
            instructions("t1", &assignment().fields),
            "This task is one block of a kindric workflow. When it is done, call the kindric MCP tool `give_output` once, \
with `ticket` \"t1\" and `output` an object holding exactly these fields:\n- `ok` (true or false): the text reads well\n- `notes` (text)\n\
The workflow goes on only after that call."
        );
    }
}
