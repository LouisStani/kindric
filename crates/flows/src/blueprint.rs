//! What a blueprint holds: nodes, the edges between them, and the named fields each node needs
//! and gives. Saved as JSON; the shape of this file is the shape of that JSON.

use serde::{Deserialize, Serialize};

use crate::event::Listen;
use crate::schedule::Schedule;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blueprint {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub title: String,
    #[serde(flatten)]
    pub kind: Kind,
    /// Fields this node reads, given by nodes before it.
    #[serde(default)]
    pub needs: Vec<Need>,
    /// Where the node sits on the canvas.
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// Where every run begins. Its inputs are filled when the run is launched: by hand, by an
    /// agent, by one of its schedules, or by one of the events it listens to.
    Start {
        #[serde(default)]
        inputs: Vec<Field>,
        #[serde(default)]
        schedules: Vec<Schedule>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        events: Vec<Listen>,
    },
    Agent {
        agent: Agent,
        /// None: the account chosen for the whole run.
        #[serde(default)]
        account: Option<String>,
        prompt: String,
        /// Fields the agent writes in its last reply.
        #[serde(default)]
        gives: Vec<Field>,
    },
    Api {
        method: Method,
        url: String,
        #[serde(default)]
        headers: Vec<Header>,
        #[serde(default)]
        body: String,
    },
    Command {
        command: String,
    },
    Condition {
        test: Test,
    },
    /// A desktop notification. Its title is `heading`: `title` is the node's own.
    Notify {
        heading: String,
        #[serde(default)]
        body: String,
    },
    /// What the run changed, committed on the run's branch, pushed, offered as a pull request:
    /// kindric does it, out of the agents' sandbox. A pull request pushes the branch first.
    Git {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<Commit>,
        #[serde(default)]
        push: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pull_request: Option<PullRequest>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PullRequest {
    pub title: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    ClaudeCode,
    Codex,
    OpenCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub name: String,
    /// An optional need may be missing on some passes, such as the log of a failed test that
    /// only exists once the tests have run.
    #[serde(default)]
    pub optional: bool,
}

/// What a condition node checks on one of the fields it needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Test {
    pub field: String,
    pub op: Op,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Equals,
    NotEquals,
    Contains,
    Empty,
    NotEmpty,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    /// Only on the edges that leave a condition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<Branch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Branch {
    Yes,
    No,
}

/// Fields every command node gives.
pub const COMMAND_GIVES: [&str; 2] = ["exit_code", "output"];
/// Fields every API request node gives.
pub const API_GIVES: [&str; 2] = ["status", "body"];
/// Fields every Git node gives.
pub const GIT_GIVES: [&str; 4] = ["commit", "branch", "pr_url", "error"];
/// Fields every notification node gives: `error` is empty when the notification was shown.
pub const NOTIFY_GIVES: [&str; 1] = ["error"];
/// Prefix of a placeholder that names a secret of the system's keychain, not a field.
pub const SECRET_PREFIX: &str = "secret.";

impl Node {
    /// Names of the fields this node gives to the nodes after it.
    pub fn gives(&self) -> Vec<String> {
        match &self.kind {
            Kind::Start { inputs, .. } => inputs.iter().map(|field| field.name.clone()).collect(),
            Kind::Agent { gives, .. } => gives.iter().map(|field| field.name.clone()).collect(),
            Kind::Api { .. } => API_GIVES.iter().map(|name| (*name).to_owned()).collect(),
            Kind::Command { .. } => COMMAND_GIVES
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            Kind::Git { .. } => GIT_GIVES.iter().map(|name| (*name).to_owned()).collect(),
            Kind::Notify { .. } => NOTIFY_GIVES.iter().map(|name| (*name).to_owned()).collect(),
            Kind::Condition { .. } => Vec::new(),
        }
    }

    /// The texts of this node where `{field}` is replaced by the field's value.
    pub fn templates(&self) -> Vec<&str> {
        match &self.kind {
            Kind::Start { .. } | Kind::Condition { .. } => Vec::new(),
            Kind::Agent { prompt, .. } => vec![prompt],
            Kind::Api {
                url, headers, body, ..
            } => {
                let mut texts = vec![url.as_str(), body.as_str()];
                texts.extend(headers.iter().map(|header| header.value.as_str()));
                texts
            }
            Kind::Command { command } => vec![command],
            Kind::Notify { heading, body } => vec![heading, body],
            Kind::Git {
                commit,
                pull_request,
                ..
            } => {
                let mut texts: Vec<&str> = commit
                    .iter()
                    .map(|commit| commit.message.as_str())
                    .collect();
                if let Some(pull_request) = pull_request {
                    texts.extend([pull_request.title.as_str(), pull_request.body.as_str()]);
                }
                texts
            }
        }
    }

    pub fn is_start(&self) -> bool {
        matches!(self.kind, Kind::Start { .. })
    }

    pub fn is_condition(&self) -> bool {
        matches!(self.kind, Kind::Condition { .. })
    }
}

impl Blueprint {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn start(&self) -> Option<&Node> {
        self.nodes.iter().find(|node| node.is_start())
    }

    /// Edges that leave `id`, in the order they were drawn.
    pub fn edges_from<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Edge> + 'a {
        self.edges.iter().filter(move |edge| edge.from == id)
    }

    /// Edges that arrive at `id`.
    pub fn edges_to<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Edge> + 'a {
        self.edges.iter().filter(move |edge| edge.to == id)
    }
}

/// Names written `{name}` in `text`, in order, once each. A name is made of lowercase ASCII
/// letters, digits, `_` and `.`; anything else between braces is plain text.
pub fn placeholders(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if is_placeholder_name(&after[..close]) => {
                let name = &after[..close];
                if !names.iter().any(|known| known == name) {
                    names.push(name.to_owned());
                }
                rest = &after[close + 1..];
            }
            _ => rest = after,
        }
    }
    names
}

fn is_placeholder_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

/// Ids of blueprints and nodes, and field names: they end up in file names and placeholders.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn is_valid_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field of a kind named like a field of the node would be written twice, and the file
    /// could not be read again.
    #[test]
    fn a_node_of_each_kind_is_read_back_as_it_was_written() {
        let kinds = [
            Kind::Start {
                inputs: Vec::new(),
                schedules: Vec::new(),
                events: Vec::new(),
            },
            Kind::Agent {
                agent: Agent::Codex,
                account: Some("work".into()),
                prompt: "Do it.".into(),
                gives: Vec::new(),
            },
            Kind::Api {
                method: Method::Post,
                url: "https://example.com".into(),
                headers: Vec::new(),
                body: "{}".into(),
            },
            Kind::Command {
                command: "make".into(),
            },
            Kind::Condition {
                test: Test {
                    field: "x".into(),
                    op: Op::Empty,
                    value: String::new(),
                },
            },
            Kind::Notify {
                heading: "Done".into(),
                body: "All done.".into(),
            },
            Kind::Git {
                commit: Some(Commit {
                    message: "Fix {issue}".into(),
                }),
                push: true,
                pull_request: Some(PullRequest {
                    title: "Fix".into(),
                    body: String::new(),
                }),
            },
        ];
        for kind in kinds {
            let node = Node {
                id: "n".into(),
                title: "The node".into(),
                kind,
                needs: Vec::new(),
                x: 1.0,
                y: 2.0,
            };
            let json = serde_json::to_string(&node).expect("json");
            let back: Node = serde_json::from_str(&json).expect(&json);
            assert_eq!(back, node);
        }
    }

    #[test]
    fn placeholders_are_read_once_each_in_order() {
        assert_eq!(
            placeholders("fix {issue} then {log}, see {issue}"),
            vec!["issue", "log"]
        );
        assert_eq!(placeholders("token {secret.sentry}"), vec!["secret.sentry"]);
    }

    #[test]
    fn braces_that_hold_no_name_are_plain_text() {
        assert!(placeholders("fn main() {}").is_empty());
        assert!(placeholders(r#"{"a": 1}"#).is_empty());
        assert!(placeholders("{Upper} {with space}").is_empty());
        assert_eq!(placeholders("{ {name}"), vec!["name"]);
    }

    #[test]
    fn json_of_a_node_names_its_kind() {
        let node = Node {
            id: "tests".into(),
            title: "Run the tests".into(),
            kind: Kind::Command {
                command: "cargo test".into(),
            },
            needs: vec![Need {
                name: "branch".into(),
                optional: false,
            }],
            x: 10.0,
            y: 20.0,
        };
        let json = serde_json::to_value(&node).expect("serializes");
        assert_eq!(json["kind"], "command");
        assert_eq!(json["command"], "cargo test");
        let back: Node = serde_json::from_value(json).expect("reads back");
        assert_eq!(back, node);
    }

    #[test]
    fn fixed_fields_of_commands_and_requests() {
        let command = Node {
            id: "c".into(),
            title: "c".into(),
            kind: Kind::Command {
                command: "true".into(),
            },
            needs: Vec::new(),
            x: 0.0,
            y: 0.0,
        };
        assert_eq!(command.gives(), vec!["exit_code", "output"]);
    }

    #[test]
    fn ids_and_field_names() {
        assert!(is_valid_id("sentry-triage_2"));
        assert!(!is_valid_id("../x"));
        assert!(!is_valid_id("A"));
        assert!(is_valid_field_name("pr_url"));
        assert!(!is_valid_field_name("2x"));
        assert!(!is_valid_field_name("pr-url"));
    }
}
