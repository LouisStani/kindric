//! Agent nodes, whatever the agent: what kindric says to it, and how its last reply is read.
//! Nobody answers an agent of a workflow: it is told to decide by itself, to end with its fields
//! in a JSON block, and to say what it lacks in that block instead of asking.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use serde_json::Value;

use crate::blueprint::{Blueprint, Field, Node, placeholders};
use crate::engine::Outcome;
use crate::exec::{fill, hide_console};
use crate::runs::{Missing, Purpose};
use crate::stop::Stop;

/// The key of the JSON block that says what the agent lacks instead of giving its fields.
pub const MISSING: &str = "missing";

/// The variable that gives a workflow agent's hook and shell the run's folder, the only one it
/// writes in.
pub const FOLDER_VARIABLE: &str = "KINDRIC_FLOW_FOLDER";

/// How to start an agent with an account, given by whoever knows the accounts: its program, the
/// arguments before the agent's own, and the variables to take away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env_remove: Vec<OsString>,
}

/// How a turn of the agent ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// Its last reply, in the session that is resumed for the next turn.
    Replied { session: String, reply: String },
    /// The account reached its limit: the turn is to be made again after the reset.
    Limited {
        session: Option<String>,
        message: String,
    },
    /// The agent could not do the turn.
    Broke {
        session: Option<String>,
        message: String,
    },
}

/// Whether this process runs for a workflow's agent node: the hooks kindric gives the sessions
/// (questions to the overview, its guard, its reminders) then do nothing, for a node never waits
/// for the user and works only in its run's worktree.
pub fn in_an_agent_node() -> bool {
    std::env::var_os(FOLDER_VARIABLE).is_some()
}

/// The agent's program with the account, in `folder`, writing only in `writable`, talked to
/// through pipes, with no console window: the agent's own arguments come after.
pub(crate) fn base_command(launcher: &Launcher, folder: &Path, writable: &Path) -> Command {
    let mut command = Command::new(&launcher.program);
    command.args(&launcher.args);
    for variable in &launcher.env_remove {
        command.env_remove(variable);
    }
    command
        .current_dir(folder)
        .env(FOLDER_VARIABLE, writable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    command
}

/// Runs `command` (the agent `name`) with `message` on stdin until it ends, until `enough` says
/// so of a line it wrote, or until the run is stopped, and reads how the turn ended with `read`
/// (session, stdout, stderr).
pub(crate) fn take_turn(
    mut command: Command,
    name: &str,
    session: Option<&str>,
    message: &str,
    read: fn(Option<&str>, &[u8], &[u8]) -> Ended,
    enough: fn(&[u8]) -> bool,
    stop: &Stop,
) -> Ended {
    let broke = |message: String| Ended::Broke {
        session: session.map(str::to_owned),
        message,
    };
    // Dropped at the end, once the agent was waited for.
    let (mut child, _watched) = match stop.spawn(&mut command) {
        Ok(started) => started,
        Err(error) => {
            return broke(format!(
                "{name} could not start ({}): {error}",
                command.get_program().to_string_lossy()
            ));
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        // A write that fails is seen in what the agent answers.
        let _ = stdin.write_all(message.as_bytes());
    }
    let stderr = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut said = Vec::new();
            // What could be read is kept: the rest is lost with the pipe.
            let _ = pipe.read_to_end(&mut said);
            said
        })
    });
    let mut stdout = Vec::new();
    let mut failed = None;
    if let Some(pipe) = child.stdout.take() {
        let mut lines = BufReader::new(pipe);
        loop {
            let start = stdout.len();
            match lines.read_until(b'\n', &mut stdout) {
                Ok(0) => break,
                Ok(_) if enough(&stdout[start..]) => {
                    // Already gone if it ended meanwhile.
                    let _ = child.kill();
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    let _ = child.kill();
                    failed = Some(error);
                    break;
                }
            }
        }
    }
    let waited = child.wait();
    let stderr = stderr
        .and_then(|reading| reading.join().ok())
        .unwrap_or_default();
    match (failed, waited) {
        (Some(error), _) | (None, Err(error)) => {
            broke(format!("{name} stopped answering: {error}"))
        }
        (None, Ok(_)) => read(session, &stdout, &stderr),
    }
}

/// For an agent that ends its turn by itself.
pub(crate) fn never_stop(_line: &[u8]) -> bool {
    false
}

/// The end of a long text, where errors are.
pub(crate) fn tail(text: &str) -> &str {
    const KEEP: usize = 2000;
    if text.len() <= KEEP {
        return text;
    }
    let mut start = text.len() - KEEP;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The message that starts the node's pass, or that goes into its session again: its prompt
/// with the values in place on a pass along the edges, the question of a node further on when
/// it is asked, what it now has when it lacked something.
pub fn message(
    blueprint: &Blueprint,
    node: &Node,
    purpose: &Purpose,
    fields: &BTreeMap<String, String>,
) -> Result<String, String> {
    let (prompt, gives) = prompt_and_gives(node)?;
    let mut text = match purpose {
        Purpose::Flow => {
            let cited = placeholders(prompt);
            let mut text = fill(prompt, fields, &|name| {
                Err(std::io::Error::other(format!(
                    "an agent's prompt cannot hold the secret « {name} »: it would stay in its thread"
                )))
            })?;
            let rest: Vec<_> = node
                .needs
                .iter()
                .filter(|need| !cited.contains(&need.name))
                .collect();
            if !rest.is_empty() {
                text.push_str("\n\nValues from the steps before:");
                for need in rest {
                    let value = fields.get(&need.name).map_or("", String::as_str);
                    text.push_str(&format!("\n- {}: {}", need.name, value));
                }
            }
            text.push_str(&format!(
                "\n\nYou are a step of the workflow « {} », run by kindric with no one to answer: \
                 ask no question, decide by yourself.",
                blueprint.name
            ));
            text
        }
        Purpose::Answer { asker, ask } => {
            let title = blueprint.node(asker).map_or(asker.as_str(), |n| &n.title);
            format!(
                "A later step of the workflow, « {title} », lacks something you can give: {ask}\n\
                 Do what is needed for it."
            )
        }
        Purpose::Again {
            ask,
            answered_by: Some(by),
        } => {
            let title = blueprint.node(by).map_or(by.as_str(), |n| &n.title);
            let mut text = format!(
                "You lacked: {ask}\n« {title} » was asked and has answered. The values now:"
            );
            for need in &node.needs {
                let value = fields.get(&need.name).map_or("", String::as_str);
                text.push_str(&format!("\n- {}: {}", need.name, value));
            }
            text.push_str("\nCarry on with your task.");
            text
        }
        Purpose::Again {
            ask,
            answered_by: None,
        } => format!(
            "You lacked: {ask}\nNo step before you can give it: do without it and carry on with \
             your task as best you can."
        ),
    };
    text.push_str("\n\n");
    text.push_str(&reply_format(gives));
    Ok(text)
}

/// The message that asks again for the JSON block when the last reply had none that could be
/// read, `problem` saying why.
pub fn ask_for_block(node: &Node, problem: &str) -> Result<String, String> {
    let (_, gives) = prompt_and_gives(node)?;
    Ok(format!("{problem}\n\n{}", reply_format(gives)))
}

/// What the node gave, or what it lacks, read in its last reply. An error says what is wrong
/// with the reply, to ask for the block again.
pub fn read_reply(node: &Node, reply: &str) -> Result<Outcome, String> {
    let (_, gives) = prompt_and_gives(node)?;
    let Some(object) = last_object(reply) else {
        if gives.is_empty() {
            return Ok(Outcome::Gave(BTreeMap::new()));
        }
        return Err("Your last reply has no JSON block with your fields.".into());
    };
    if let Some(missing) = object.get(MISSING).filter(|value| !value.is_null()) {
        return Ok(Outcome::Lacked(read_missing(missing)));
    }
    let gave: BTreeMap<String, String> = gives
        .iter()
        .filter_map(|field| Some((field.name.clone(), text_of(object.get(&field.name)?)?)))
        .collect();
    let absent: Vec<&str> = gives
        .iter()
        .filter(|field| !gave.contains_key(&field.name))
        .map(|field| field.name.as_str())
        .collect();
    if !absent.is_empty() {
        return Err(format!(
            "Your JSON block lacks {}.",
            absent
                .iter()
                .map(|name| format!("« {name} »"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(Outcome::Gave(gave))
}

/// What the node gave, read in a reply that still lacks fields after it was asked for them once:
/// a field it did not give is empty, as when no node gave it.
pub fn read_what_is_there(node: &Node, reply: &str) -> Outcome {
    let Ok((_, gives)) = prompt_and_gives(node) else {
        return Outcome::Gave(BTreeMap::new());
    };
    let object = last_object(reply).unwrap_or_default();
    if let Some(missing) = object.get(MISSING).filter(|value| !value.is_null()) {
        return Outcome::Lacked(read_missing(missing));
    }
    Outcome::Gave(
        gives
            .iter()
            .map(|field| {
                let text = object.get(&field.name).and_then(text_of);
                (field.name.clone(), text.unwrap_or_default())
            })
            .collect(),
    )
}

/// A value of the JSON block as text; null is no value.
fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn prompt_and_gives(node: &Node) -> Result<(&str, &[Field]), String> {
    match &node.kind {
        crate::blueprint::Kind::Agent { prompt, gives, .. } => Ok((prompt, gives)),
        _ => Err(format!("« {} » is not an agent node", node.id)),
    }
}

fn reply_format(gives: &[Field]) -> String {
    let mut text = String::from(
        "End your last reply with a ```json block holding one object, its values as text",
    );
    if gives.is_empty() {
        text.push_str(": {} when you are done.");
    } else {
        text.push_str(", with these fields:");
        for field in gives {
            text.push_str(&format!("\n- \"{}\"", field.name));
            if !field.description.trim().is_empty() {
                text.push_str(&format!(": {}", field.description.trim()));
            }
        }
    }
    text.push_str(&format!(
        "\nIf you cannot do your task because something is missing, give this object instead: \
         {{\"{MISSING}\": {{\"fields\": [the names of the fields you lack, if you know them], \
         \"ask\": \"what you lack, in one sentence\"}}}}"
    ));
    text
}

/// The last JSON object of the reply: in a fenced block, else the whole reply.
fn last_object(reply: &str) -> Option<serde_json::Map<String, Value>> {
    let as_object = |text: &str| match serde_json::from_str::<Value>(text.trim()) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    };
    let mut blocks = Vec::new();
    let mut rest = reply;
    while let Some(open) = rest.find("```") {
        let after = &rest[open + 3..];
        let body_start = after.find('\n').map_or(after.len(), |line| line + 1);
        let body = &after[body_start..];
        let Some(close) = body.find("```") else {
            break;
        };
        blocks.push(&body[..close]);
        rest = &body[close + 3..];
    }
    blocks
        .into_iter()
        .rev()
        .find_map(as_object)
        .or_else(|| as_object(reply))
}

fn read_missing(value: &Value) -> Missing {
    match value {
        Value::Object(object) => Missing {
            fields: object
                .get("fields")
                .and_then(Value::as_array)
                .map(|names| {
                    names
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            ask: match object.get("ask") {
                Some(Value::String(ask)) => ask.clone(),
                Some(other) => other.to_string(),
                None => String::new(),
            },
        },
        Value::String(ask) => Missing {
            fields: Vec::new(),
            ask: ask.clone(),
        },
        other => Missing {
            fields: Vec::new(),
            ask: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Agent, Kind, Need};

    fn agent(prompt: &str, gives: &[&str], needs: &[&str]) -> Node {
        Node {
            id: "fix".into(),
            title: "Fix".into(),
            kind: Kind::Agent {
                agent: Agent::ClaudeCode,
                account: None,
                prompt: prompt.into(),
                gives: gives
                    .iter()
                    .map(|name| Field {
                        name: (*name).into(),
                        description: format!("the {name}"),
                    })
                    .collect(),
            },
            needs: needs
                .iter()
                .map(|name| Need {
                    name: (*name).into(),
                    optional: false,
                })
                .collect(),
            x: 0.0,
            y: 0.0,
        }
    }

    fn blueprint(nodes: Vec<Node>) -> Blueprint {
        Blueprint {
            id: "triage".into(),
            name: "Triage".into(),
            description: String::new(),
            nodes,
            edges: Vec::new(),
        }
    }

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn the_first_message_holds_the_values_and_says_how_to_reply() {
        let node = agent("Fix issue {issue}.", &["pr"], &["issue", "log"]);
        let text = message(
            &blueprint(vec![node.clone()]),
            &node,
            &Purpose::Flow,
            &values(&[("issue", "#12"), ("log", "panic at a.rs")]),
        )
        .unwrap();
        assert!(text.starts_with("Fix issue #12."), "{text}");
        assert!(text.contains("- log: panic at a.rs"), "{text}");
        assert!(!text.contains("- issue:"), "already in the prompt: {text}");
        assert!(text.contains("« Triage »") && text.contains("ask no question"));
        assert!(text.contains("- \"pr\": the pr") && text.contains("\"missing\""));
    }

    #[test]
    fn a_secret_never_goes_into_an_agent_prompt() {
        let node = agent("Use {secret.token}.", &[], &[]);
        let error = message(
            &blueprint(vec![node.clone()]),
            &node,
            &Purpose::Flow,
            &BTreeMap::new(),
        )
        .unwrap_err();
        assert!(error.contains("token"), "{error}");
    }

    #[test]
    fn an_asked_node_and_an_answered_one_hear_what_happened() {
        let giver = agent("Find the issue.", &["issue"], &[]);
        let mut asker = agent("Fix it.", &["pr"], &["issue"]);
        asker.id = "fixer".into();
        asker.title = "Fixer".into();
        let flow = blueprint(vec![giver.clone(), asker.clone()]);
        let asked = message(
            &flow,
            &giver,
            &Purpose::Answer {
                asker: "fixer".into(),
                ask: "which repository?".into(),
            },
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(asked.contains("« Fixer »") && asked.contains("which repository?"));
        let answered = message(
            &flow,
            &asker,
            &Purpose::Again {
                ask: "which repository?".into(),
                answered_by: Some("fix".into()),
            },
            &values(&[("issue", "kindric#12")]),
        )
        .unwrap();
        assert!(answered.contains("« Fix » was asked") && answered.contains("- issue: kindric#12"));
        let without = message(
            &flow,
            &asker,
            &Purpose::Again {
                ask: "which repository?".into(),
                answered_by: None,
            },
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(without.contains("do without it"));
    }

    #[test]
    fn the_last_block_gives_the_fields_as_text() {
        let node = agent("p", &["pr", "count"], &[]);
        let reply = "Done.\n```json\n{\"pr\": \"old\"}\n```\nThen:\n```json\n\
                     {\"pr\": \"https://x/pr/3\", \"count\": 4, \"other\": 1}\n```";
        assert_eq!(
            read_reply(&node, reply),
            Ok(Outcome::Gave(values(&[
                ("count", "4"),
                ("pr", "https://x/pr/3")
            ])))
        );
        assert_eq!(
            read_reply(&node, "{\"pr\": \"a\", \"count\": \"1\"}"),
            Ok(Outcome::Gave(values(&[("count", "1"), ("pr", "a")])))
        );
    }

    #[test]
    fn a_missing_block_says_what_is_lacked() {
        let node = agent("p", &["pr"], &[]);
        let reply =
            "```json\n{\"missing\": {\"fields\": [\"repo\"], \"ask\": \"Which repo?\"}}\n```";
        assert_eq!(
            read_reply(&node, reply),
            Ok(Outcome::Lacked(Missing {
                fields: vec!["repo".into()],
                ask: "Which repo?".into()
            }))
        );
        assert_eq!(
            read_reply(&node, "```\n{\"missing\": \"the log\"}\n```"),
            Ok(Outcome::Lacked(Missing {
                fields: Vec::new(),
                ask: "the log".into()
            }))
        );
    }

    #[test]
    fn a_reply_without_its_fields_is_asked_again() {
        let node = agent("p", &["pr", "count"], &[]);
        let error = read_reply(&node, "All done!").unwrap_err();
        assert!(error.contains("no JSON block"), "{error}");
        let error =
            read_reply(&node, "```json\n{\"pr\": \"a\", \"count\": null}\n```").unwrap_err();
        assert!(error.contains("« count »"), "{error}");
        assert!(ask_for_block(&node, &error).unwrap().contains("\"count\""));
        assert_eq!(
            read_reply(&agent("p", &[], &[]), "All done!"),
            Ok(Outcome::Gave(BTreeMap::new()))
        );
    }
}
