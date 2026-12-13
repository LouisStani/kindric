//! Workflows of kindric 1.0, one JSON file each in `<data dir>/workflows/defs`, taken into
//! blueprints once, so that nobody loses one. The old files stay as they are; `imported.json` in
//! the flows folder remembers which were taken, so that a blueprint deleted since does not come
//! back. What 1.0 did that a blueprint does otherwise is said in the blueprint's description.
//!
//! How a 1.0 workflow becomes a blueprint:
//! - A Start node leads to the blocks no link led to; `{{input}}` is its input « input ».
//! - A block's field `b.f` becomes the field `b_f`, which a command reads in the same variable as
//!   before, `KINDRIC_B_F`; a tool's fields take the names of the new nodes (`exit_code`,
//!   `output`, `status`, `body`), and a command that read the old variable gets it set first.
//! - A link with a condition goes through a Condition node; two links that test the same value
//!   both ways share one.
//! - A page read becomes a GET request; a schedule every N minutes stays, in the workflow's
//!   folder. The limits on runs and sessions are gone: a blueprint has none.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::blueprint::{
    Agent, Blueprint, Branch, Edge, Field, Kind, Method, Need, Node, Op, Test, placeholders,
};
use crate::event::{Event, Listen};
use crate::exec::env_name;
use crate::schedule::{Missed, Schedule, When};
use crate::{files, store};

/// The field of the Start node that holds what 1.0 called `{{input}}`.
pub const INPUT: &str = "input";

/// The workflows of 1.0 in `data_dir`.
fn old_dir(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("workflows").join("defs")
}

/// The shapes of 1.0, read only.
mod old {
    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    pub struct Workflow {
        pub name: String,
        pub blocks: Vec<Block>,
        #[serde(default)]
        pub links: Vec<Link>,
        #[serde(default)]
        pub schedule: Option<Schedule>,
        #[serde(default)]
        pub folder: Option<String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(untagged)]
    pub enum Schedule {
        Every {
            every_minutes: u32,
            #[serde(default)]
            input: String,
        },
        On {
            on: String,
        },
    }

    #[derive(Debug, Deserialize)]
    pub struct Block {
        pub id: String,
        #[serde(default)]
        pub title: String,
        pub kind: Kind,
        #[serde(default)]
        pub position: Option<[f64; 2]>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Kind {
        Agent {
            #[serde(default)]
            account: Option<String>,
            #[serde(default)]
            agent: Option<String>,
            #[serde(default)]
            directory: String,
            prompt: String,
            #[serde(default)]
            output: Vec<Field>,
        },
        Script {
            command: String,
            #[serde(default)]
            directory: String,
        },
        Http {
            method: String,
            url: String,
            #[serde(default)]
            body: String,
        },
        Page {
            url: String,
        },
    }

    #[derive(Debug, Deserialize)]
    pub struct Field {
        pub name: String,
        #[serde(default)]
        pub description: String,
    }

    #[derive(Debug, Deserialize)]
    pub struct Link {
        pub from: String,
        pub to: String,
        #[serde(default)]
        pub condition: Option<Condition>,
    }

    #[derive(Debug, Deserialize)]
    pub struct Condition {
        pub field: String,
        pub op: Op,
        pub value: String,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Op {
        Is,
        IsNot,
        Contains,
    }
}

/// What became of one 1.0 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    /// The file's name in `workflows/defs`.
    pub file: String,
    /// The blueprint made from it.
    #[serde(default)]
    pub blueprint: Option<String>,
    /// Why it could not be read.
    #[serde(default)]
    pub problem: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    files: BTreeMap<String, Imported>,
}

/// Takes the 1.0 workflows of `data_dir` not taken yet into blueprints; gives what became of
/// each. `agent_of` names the agent of an account (Claude Code when it does not know it).
pub fn import(
    data_dir: &Path,
    agent_of: &dyn Fn(&str) -> Option<Agent>,
) -> io::Result<Vec<Imported>> {
    let old = files::json_files(&old_dir(data_dir))?;
    if old.is_empty() {
        return Ok(Vec::new());
    }
    let root = store::root(data_dir);
    let record_file = root.join("imported.json");
    let mut record: Record = if record_file.exists() {
        files::read_json(
            &record_file,
            "the list of the workflows of kindric 1.0 taken",
        )?
    } else {
        Record::default()
    };
    let mut done = Vec::new();
    for file in old {
        let Some(name) = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        else {
            continue;
        };
        if record.files.contains_key(&name) {
            continue;
        }
        let read = fs::read_to_string(&file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))
            .and_then(|text| {
                serde_json::from_str::<old::Workflow>(&text).map_err(|error| {
                    format!(
                        "{} is not a workflow of kindric 1.0: {error}",
                        file.display()
                    )
                })
            });
        let imported = match read {
            Ok(workflow) => {
                let id = store::new_id(&root, &workflow.name)?;
                store::save(&root, &convert(&workflow, &id, &name, agent_of))?;
                Imported {
                    file: name.clone(),
                    blueprint: Some(id),
                    problem: None,
                }
            }
            Err(problem) => Imported {
                file: name.clone(),
                blueprint: None,
                problem: Some(problem),
            },
        };
        record.files.insert(name, imported.clone());
        files::write_json(&record_file, &record)?;
        done.push(imported);
    }
    Ok(done)
}

/// How 1.0 named a field to a command: `KINDRIC_` and the name, upper case.
fn old_variable(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("KINDRIC_{name}")
}

/// What a 1.0 reference reads now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    Field(String),
    /// `ok` of a script: its exit code was 0.
    CommandOk,
    /// `ok` of a request or a page: its status was 2xx.
    RequestOk,
}

impl Read {
    /// The field it is worked out from.
    fn field(&self) -> &str {
        match self {
            Read::Field(name) => name,
            Read::CommandOk => "exit_code",
            Read::RequestOk => "status",
        }
    }
}

/// The blueprint ids given so far, to give each node a new one.
struct Ids(HashSet<String>);

impl Ids {
    fn take(&mut self, old: &str) -> String {
        let mut base: String = old
            .chars()
            .map(|c| {
                let c = c.to_ascii_lowercase();
                if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        base.truncate(56);
        if base.trim_matches('-').is_empty() {
            base = "node".into();
        }
        let mut id = base.clone();
        let mut n = 2;
        while !self.0.insert(id.clone()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }
}

/// The field of the node `node` that 1.0 called `field`.
fn agent_field(node: &str, field: &str) -> String {
    let mut name: String = format!("{node}_{field}")
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name.insert_str(0, "f_");
    }
    name.truncate(64);
    name
}

struct Convert<'a> {
    workflow: &'a old::Workflow,
    /// New id of each block.
    ids: HashMap<&'a str, String>,
    notes: Vec<String>,
}

impl<'a> Convert<'a> {
    fn block(&self, id: &str) -> Option<&'a old::Block> {
        self.workflow.blocks.iter().find(|block| block.id == id)
    }

    /// What `reference` (`input` or `block.field`) reads now.
    fn read(&self, reference: &str) -> Option<Read> {
        if reference == INPUT {
            return Some(Read::Field(INPUT.into()));
        }
        let (block, field) = reference.split_once('.')?;
        self.field_of(block, field)
    }

    fn field_of(&self, block: &str, field: &str) -> Option<Read> {
        let new = self.ids.get(block)?;
        let read = match (&self.block(block)?.kind, field) {
            (old::Kind::Agent { output, .. }, _) => output
                .iter()
                .any(|out| out.name == field)
                .then(|| Read::Field(agent_field(new, field)))?,
            (old::Kind::Script { .. }, "ok") => Read::CommandOk,
            (old::Kind::Script { .. }, "code") => Read::Field("exit_code".into()),
            (old::Kind::Script { .. }, "output") => Read::Field("output".into()),
            (old::Kind::Http { .. } | old::Kind::Page { .. }, "ok") => Read::RequestOk,
            (old::Kind::Http { .. }, "status") => Read::Field("status".into()),
            (old::Kind::Http { .. }, "body") | (old::Kind::Page { .. }, "text") => {
                Read::Field("body".into())
            }
            _ => return None,
        };
        Some(read)
    }

    /// Every reference 1.0 knew, by the variable it gave a command.
    fn variables(&self) -> BTreeMap<String, (&'a str, Read)> {
        let mut variables = BTreeMap::new();
        variables.insert(old_variable(INPUT), (INPUT, Read::Field(INPUT.into())));
        for block in &self.workflow.blocks {
            let fields: Vec<&str> = match &block.kind {
                old::Kind::Agent { output, .. } => {
                    output.iter().map(|out| out.name.as_str()).collect()
                }
                old::Kind::Script { .. } => vec!["ok", "code", "output"],
                old::Kind::Http { .. } => vec!["ok", "status", "body"],
                old::Kind::Page { .. } => vec!["ok", "text"],
            };
            for field in fields {
                if let Some(read) = self.field_of(&block.id, field) {
                    variables.insert(
                        old_variable(&format!("{}.{field}", block.id)),
                        (block.id.as_str(), read),
                    );
                }
            }
        }
        variables
    }

    /// `text` with each `{{reference}}` of 1.0 as a `{field}`, the fields read added to `needs`.
    fn template(
        &mut self,
        node: &str,
        own: &str,
        text: &str,
        shell: bool,
        needs: &mut BTreeSet<String>,
    ) -> String {
        let text = &protect(text, shell, node, &mut self.notes);
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(open) = rest.find("{{") {
            out.push_str(&rest[..open]);
            let after = &rest[open + 2..];
            let Some(close) = after.find("}}") else {
                out.push_str(&rest[open..]);
                rest = "";
                break;
            };
            let reference = after[..close].trim();
            let read = if reference
                .split_once('.')
                .is_some_and(|(block, _)| block == own)
            {
                self.notes.push(format!(
                    "« {node} »: {{{{{reference}}}}} read its own last value, which a node is not given: it is left as ({reference})."
                ));
                out.push_str(&format!("({reference})"));
                rest = &after[close + 2..];
                continue;
            } else {
                self.read(reference)
            };
            match read {
                Some(read) => {
                    let field = read.field().to_owned();
                    match read {
                        Read::CommandOk => self.notes.push(format!(
                            "« {node} »: {{{{{reference}}}}} is now {{exit_code}}, 0 when the command went well."
                        )),
                        Read::RequestOk => self.notes.push(format!(
                            "« {node} »: {{{{{reference}}}}} is now {{status}}, the HTTP status."
                        )),
                        Read::Field(_) => {}
                    }
                    out.push_str(&format!("{{{field}}}"));
                    needs.insert(field);
                }
                None => {
                    self.notes.push(format!(
                        "« {node} »: {{{{{reference}}}}} named nothing and is left as ({reference})."
                    ));
                    out.push_str(&format!("({reference})"));
                }
            }
            rest = &after[close + 2..];
        }
        out.push_str(rest);
        out
    }

    /// A 1.0 script: the old variables it reads are needed, and set first when their name
    /// changed.
    fn script(
        &mut self,
        node: &str,
        own: &str,
        command: &str,
        needs: &mut BTreeSet<String>,
    ) -> String {
        let variables = self.variables();
        let mut used = BTreeSet::new();
        let mut rest = command;
        while let Some(at) = rest.find("KINDRIC_") {
            let end = rest[at..]
                .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
                .map_or(rest.len(), |end| at + end);
            used.insert(&rest[at..end]);
            rest = &rest[end..];
        }
        let mut first = Vec::new();
        for variable in used {
            let Some((block, read)) = variables.get(variable) else {
                continue;
            };
            if block == &own {
                self.notes.push(format!(
                    "« {node} »: ${variable} was its own last value, which a node is not given: it is now empty."
                ));
                continue;
            }
            let field = read.field().to_owned();
            if matches!(read, Read::Field(_)) && env_name(&field) == variable {
                needs.insert(field);
                continue;
            }
            first.push(set_first(variable, read));
            needs.insert(field);
        }
        if first.is_empty() {
            return command.to_owned();
        }
        format!("{}\n{command}", first.join("\n"))
    }

    /// The test of a 1.0 condition on `block`'s field.
    fn test(&mut self, block: &str, condition: &old::Condition) -> Test {
        let read = self
            .field_of(block, &condition.field)
            .unwrap_or_else(|| Read::Field(agent_field(&self.ids[block], &condition.field)));
        let yes = |op: old::Op| {
            if op == old::Op::Is {
                Op::Equals
            } else {
                Op::NotEquals
            }
        };
        match read {
            Read::Field(field) => Test {
                field,
                op: match condition.op {
                    old::Op::Is => Op::Equals,
                    old::Op::IsNot => Op::NotEquals,
                    old::Op::Contains => Op::Contains,
                },
                value: condition.value.clone(),
            },
            Read::CommandOk | Read::RequestOk => {
                let truth = condition.value.trim() == "true";
                let op = match (condition.op, truth) {
                    (old::Op::IsNot, true) | (old::Op::Is, false) => Op::NotEquals,
                    _ => yes(old::Op::Is),
                };
                if read == Read::RequestOk {
                    self.notes.push(format!(
                        "« {block} »: « ok » of a request is now its status: only 200 counts as ok."
                    ));
                    Test {
                        field: "status".into(),
                        op,
                        value: "200".into(),
                    }
                } else {
                    Test {
                        field: "exit_code".into(),
                        op,
                        value: "0".into(),
                    }
                }
            }
        }
    }
}

/// `text` with each `{name}` that 1.0 left as it is kept from being read as a field: `${name}` of
/// a shell as `${name:-}`, which gives the same, others as `{name }`. 1.0's own `{{…}}` stay.
fn protect(text: &str, shell: bool, node: &str, notes: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(inner) = after.strip_prefix('{') {
            let end = inner.find("}}").map_or(inner.len(), |close| close + 2);
            out.push_str("{{");
            out.push_str(&inner[..end]);
            rest = &inner[end..];
            continue;
        }
        let name = after
            .find('}')
            .map(|close| &after[..close])
            .filter(|name| !name.is_empty() && placeholders(&format!("{{{name}}}")).len() == 1);
        match name {
            Some(name) => {
                changed = true;
                if shell && out.ends_with('$') {
                    out.push_str(&format!("{{{name}:-}}"));
                } else {
                    out.push_str(&format!("{{{name} }}"));
                }
                rest = &after[name.len() + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    if changed {
        notes.push(format!(
            "« {node} »: a {{name}} of its own text is written {{name }} (or ${{name:-}} in a shell), so that it is not read as a field."
        ));
    }
    out
}

/// A line that sets `variable`, as 1.0 gave it, before the script runs.
fn set_first(variable: &str, read: &Read) -> String {
    let field = read.field();
    match (cfg!(windows), read) {
        (false, Read::Field(_)) => format!("export {variable}={{{field}}}"),
        (false, Read::CommandOk) => {
            format!("export {variable}=$([ {{{field}}} = 0 ] && echo true || echo false)")
        }
        (false, Read::RequestOk) => {
            format!(
                "export {variable}=$(case {{{field}}} in 2??) echo true;; *) echo false;; esac)"
            )
        }
        (true, Read::Field(_)) => format!("$env:{variable} = {{{field}}}"),
        (true, Read::CommandOk) => {
            format!("$env:{variable} = if ({{{field}}} -eq '0') {{'true'}} else {{'false'}}")
        }
        (true, Read::RequestOk) => {
            format!("$env:{variable} = if ({{{field}}} -like '2??') {{'true'}} else {{'false'}}")
        }
    }
}

/// The folders a 1.0 workflow worked in: its own, then those of its blocks.
fn folders(workflow: &old::Workflow) -> Vec<String> {
    let blocks = workflow
        .blocks
        .iter()
        .filter_map(|block| match &block.kind {
            old::Kind::Agent { directory, .. } | old::Kind::Script { directory, .. } => {
                Some(directory)
            }
            _ => None,
        });
    let mut folders: Vec<String> = Vec::new();
    for folder in workflow.folder.iter().chain(blocks) {
        let folder = folder.trim();
        if !folder.is_empty() && !folders.iter().any(|known| known == folder) {
            folders.push(folder.to_owned());
        }
    }
    folders
}

fn needs_of(needs: BTreeSet<String>) -> Vec<Need> {
    // 1.0 gave an empty value for a field not given yet.
    needs
        .into_iter()
        .map(|name| Need {
            name,
            optional: true,
        })
        .collect()
}

/// The blueprint `id` made from `workflow`, read from the 1.0 file `file`.
fn convert(
    workflow: &old::Workflow,
    id: &str,
    file: &str,
    agent_of: &dyn Fn(&str) -> Option<Agent>,
) -> Blueprint {
    let mut taken = Ids(HashSet::from(["start".to_owned()]));
    let ids: HashMap<&str, String> = workflow
        .blocks
        .iter()
        .map(|block| (block.id.as_str(), taken.take(&block.id)))
        .collect();
    let mut convert = Convert {
        workflow,
        ids,
        notes: Vec::new(),
    };
    let folders = folders(workflow);
    let home = folders.first().cloned();
    let mut nodes = Vec::new();
    let mut uses_input = false;
    for (index, block) in workflow.blocks.iter().enumerate() {
        let new = convert.ids[block.id.as_str()].clone();
        let mut needs = BTreeSet::new();
        let kind = match &block.kind {
            old::Kind::Agent {
                account,
                agent,
                directory,
                prompt,
                output,
            } => {
                note_folder(&mut convert.notes, &new, directory, home.as_deref());
                let mut prompt = convert.template(&new, &block.id, prompt, false, &mut needs);
                if let Some(agent) = agent.as_deref().filter(|agent| !agent.trim().is_empty()) {
                    prompt = format!("Hand this task to your agent « {agent} ».\n\n{prompt}");
                }
                Kind::Agent {
                    agent: account
                        .as_deref()
                        .and_then(agent_of)
                        .unwrap_or(Agent::ClaudeCode),
                    account: account.clone(),
                    prompt,
                    gives: output
                        .iter()
                        .map(|field| Field {
                            name: agent_field(&new, &field.name),
                            description: field.description.clone(),
                        })
                        .collect(),
                }
            }
            old::Kind::Script { command, directory } => {
                note_folder(&mut convert.notes, &new, directory, home.as_deref());
                let command = convert.template(&new, &block.id, command, true, &mut needs);
                Kind::Command {
                    command: convert.script(&new, &block.id, &command, &mut needs),
                }
            }
            old::Kind::Http { method, url, body } => {
                let method = match method.trim().to_ascii_uppercase().as_str() {
                    "GET" => Method::Get,
                    "POST" => Method::Post,
                    "PUT" => Method::Put,
                    "PATCH" => Method::Patch,
                    "DELETE" => Method::Delete,
                    other => {
                        convert.notes.push(format!(
                            "« {new} »: the method {other} is not offered; it is now GET."
                        ));
                        Method::Get
                    }
                };
                Kind::Api {
                    method,
                    url: convert.template(&new, &block.id, url, false, &mut needs),
                    headers: Vec::new(),
                    body: convert.template(&new, &block.id, body, false, &mut needs),
                }
            }
            old::Kind::Page { url } => {
                convert.notes.push(format!(
                    "« {new} » read the text of a page; it now gets the page, HTML included, in « body »."
                ));
                Kind::Api {
                    method: Method::Get,
                    url: convert.template(&new, &block.id, url, false, &mut needs),
                    headers: Vec::new(),
                    body: String::new(),
                }
            }
        };
        uses_input |= needs.contains(INPUT);
        let (x, y) = block
            .position
            .map_or((300.0 * (index as f64 + 1.0), 0.0), |[x, y]| (x, y));
        nodes.push(Node {
            id: new,
            title: if block.title.trim().is_empty() {
                block.id.clone()
            } else {
                block.title.clone()
            },
            kind,
            needs: needs_of(needs),
            x,
            y,
        });
    }

    let mut edges = Vec::new();
    // Links from one block, those with a condition grouped by block.
    let mut tested: BTreeMap<&str, Vec<(&old::Link, &old::Condition)>> = BTreeMap::new();
    for link in &workflow.links {
        let (Some(from), Some(to)) = (
            convert.ids.get(link.from.as_str()),
            convert.ids.get(link.to.as_str()),
        ) else {
            convert.notes.push(format!(
                "A link from « {} » to « {} » named a block that is not there: it is left out.",
                link.from, link.to
            ));
            continue;
        };
        match &link.condition {
            None => edges.push(Edge {
                from: from.clone(),
                to: to.clone(),
                branch: None,
            }),
            Some(condition) => tested
                .entry(link.from.as_str())
                .or_default()
                .push((link, condition)),
        }
    }
    for (block, links) in tested {
        let mut tests: Vec<(Test, &str)> = links
            .iter()
            .map(|(link, condition)| (convert.test(block, condition), link.to.as_str()))
            .collect();
        while !tests.is_empty() {
            let (test, to) = tests.remove(0);
            // The same value tested the other way: one condition, both branches.
            let other = tests.iter().position(|(other, _)| {
                other.field == test.field
                    && other.value.trim() == test.value.trim()
                    && matches!(
                        (test.op, other.op),
                        (Op::Equals, Op::NotEquals) | (Op::NotEquals, Op::Equals)
                    )
            });
            let no = other.map(|at| tests.remove(at).1);
            let from = convert.ids[block].clone();
            let condition = taken.take(&format!("if-{from}"));
            let at = nodes
                .iter()
                .find(|node| node.id == from)
                .map_or((0.0, 0.0), |n| (n.x, n.y));
            nodes.push(Node {
                id: condition.clone(),
                title: format!("{} {} {}", test.field, op_word(test.op), test.value),
                needs: needs_of(BTreeSet::from([test.field.clone()])),
                kind: Kind::Condition { test },
                x: at.0 + 150.0,
                y: at.1 + 120.0,
            });
            edges.push(Edge {
                from,
                to: condition.clone(),
                branch: None,
            });
            edges.push(Edge {
                from: condition.clone(),
                to: convert.ids[to].clone(),
                branch: Some(Branch::Yes),
            });
            if let Some(no) = no {
                edges.push(Edge {
                    from: condition,
                    to: convert.ids[no].clone(),
                    branch: Some(Branch::No),
                });
            }
        }
    }

    // Start leads to the blocks no link leads to; a loop that none of them reaches starts at
    // its first block.
    let mut entries: Vec<&str> = workflow
        .blocks
        .iter()
        .filter(|block| !workflow.links.iter().any(|link| link.to == block.id))
        .map(|block| block.id.as_str())
        .collect();
    let mut reached: HashSet<&str> = HashSet::new();
    for entry in &entries {
        reached.insert(entry);
        reached.extend(reach(workflow, entry));
    }
    while let Some(block) = workflow
        .blocks
        .iter()
        .find(|block| !reached.contains(block.id.as_str()))
    {
        entries.push(&block.id);
        reached.insert(&block.id);
        reached.extend(reach(workflow, &block.id));
    }
    let entries: Vec<String> = entries
        .into_iter()
        .map(|block| convert.ids[block].clone())
        .collect();
    let mut schedules = Vec::new();
    let mut events = Vec::new();
    let mut values = BTreeMap::new();
    match &workflow.schedule {
        Some(old::Schedule::Every {
            every_minutes,
            input,
        }) => {
            if !input.is_empty() {
                uses_input = true;
                values.insert(INPUT.to_owned(), input.clone());
            }
            match &home {
                Some(project) => schedules.push(Schedule {
                    when: When::Minutes {
                        minutes: (*every_minutes).clamp(1, 1440),
                    },
                    missed: Missed::Once,
                    project: project.clone(),
                    account: None,
                    values,
                }),
                None => convert.notes.push(format!(
                    "It started every {every_minutes} minutes, with no folder to work in: give its schedule a project."
                )),
            }
        }
        Some(old::Schedule::On { on }) => {
            // 1.0 listened to the sessions of all its folders, and to the pull requests of the
            // first.
            let (event, listened) = match on.as_str() {
                "session_done" => (Some(Event::SessionDone), folders.as_slice()),
                "pr_opened" => (Some(Event::PrOpened), &folders[..folders.len().min(1)]),
                _ => (None, &[][..]),
            };
            match event {
                Some(_) if listened.is_empty() => convert.notes.push(format!(
                    "It started on the event « {on} », with no folder to listen to: give the event a project."
                )),
                Some(event) => {
                    events.extend(listened.iter().map(|project| Listen {
                        on: event,
                        project: project.clone(),
                        account: None,
                        values: BTreeMap::new(),
                    }));
                }
                None => convert.notes.push(format!(
                    "It started on the event « {on} », which kindric does not know: launch it by hand or on a schedule."
                )),
            }
        }
        None => {}
    }
    let first = nodes.iter().find(|node| entries.first() == Some(&node.id));
    let start_at = (
        nodes
            .iter()
            .map(|node| node.x)
            .fold(f64::INFINITY, f64::min)
            .min(300.0)
            - 300.0,
        first.map_or(0.0, |node| node.y),
    );
    for entry in &entries {
        edges.insert(
            0,
            Edge {
                from: "start".into(),
                to: entry.clone(),
                branch: None,
            },
        );
    }
    nodes.insert(
        0,
        Node {
            id: "start".into(),
            title: "Start".into(),
            kind: Kind::Start {
                inputs: if uses_input {
                    vec![Field {
                        name: INPUT.into(),
                        description: "The text the workflow is launched with.".into(),
                    }]
                } else {
                    Vec::new()
                },
                schedules,
                events,
            },
            needs: Vec::new(),
            x: start_at.0,
            y: start_at.1,
        },
    );

    let mut description = format!("Taken from kindric 1.0 (workflows/defs/{file}).");
    if let Some(home) = &home {
        description.push_str(&format!(" It worked in {home}: launch it there."));
    }
    for note in &convert.notes {
        description.push_str("\n- ");
        description.push_str(note);
    }
    Blueprint {
        id: id.to_owned(),
        name: workflow.name.clone(),
        description,
        nodes,
        edges,
    }
}

fn note_folder(notes: &mut Vec<String>, node: &str, directory: &str, home: Option<&str>) {
    let directory = directory.trim();
    if !directory.is_empty() && Some(directory) != home {
        notes.push(format!(
            "« {node} » worked in {directory}; it now works in the project the workflow is launched in."
        ));
    }
}

fn op_word(op: Op) -> &'static str {
    match op {
        Op::Equals => "is",
        Op::NotEquals => "is not",
        Op::Contains => "contains",
        Op::Empty => "is empty",
        Op::NotEmpty => "is not empty",
    }
}

/// The blocks the links lead to from `from`.
fn reach<'a>(workflow: &'a old::Workflow, from: &str) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut todo: Vec<&str> = workflow
        .links
        .iter()
        .filter(|link| link.from == from)
        .map(|link| link.to.as_str())
        .collect();
    while let Some(id) = todo.pop() {
        if seen.insert(id) {
            todo.extend(
                workflow
                    .links
                    .iter()
                    .filter(|link| link.from == id)
                    .map(|link| link.to.as_str()),
            );
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::check;
    use crate::engine::{Launch, Outcome, begin, finish, plan};
    use crate::runs::{Run, StartedBy};

    /// A 1.0 workflow as its page wrote it: review, then fix and test until the tests pass,
    /// then tell on a web hook; every hour.
    const REVIEW: &str = r#"{
      "name": "Review & fix",
      "blocks": [
        {"id": "Review", "title": "Review the diff", "kind": {"type": "agent", "account": "cx",
          "agent": "reviewer", "directory": "~/p", "prompt": "Review {{input}}.",
          "output": [{"name": "verdict", "kind": "text", "description": "ok or fix"}]},
          "max_runs": 5, "position": [100, 50]},
        {"id": "fix", "kind": {"type": "agent", "directory": "~/p",
          "prompt": "Fix what {{ Review.verdict }} says; last test: {{test.output}}",
          "output": []}},
        {"id": "test", "kind": {"type": "script", "directory": "~/p",
          "command": "make test | awk '{print}' && echo \"$KINDRIC_REVIEW_VERDICT\" ${home} $KINDRIC_TEST_CODE"}},
        {"id": "hook", "kind": {"type": "http", "method": "post",
          "url": "https://h.example/x?v={{Review.verdict}}", "body": "{\"ok\": \"{{test.ok}}\"}"}},
        {"id": "report", "kind": {"type": "script", "command": "echo $KINDRIC_HOOK_OK $KINDRIC_TEST_CODE"}}
      ],
      "links": [
        {"from": "Review", "to": "fix", "condition": {"field": "verdict", "op": "is", "value": "fix"}},
        {"from": "Review", "to": "hook", "condition": {"field": "verdict", "op": "is_not", "value": "fix"}},
        {"from": "fix", "to": "test"},
        {"from": "test", "to": "fix", "condition": {"field": "ok", "op": "is", "value": "false"}},
        {"from": "test", "to": "hook", "condition": {"field": "ok", "op": "is", "value": "true"}},
        {"from": "hook", "to": "report"}
      ],
      "max_parallel": 3,
      "schedule": {"every_minutes": 60, "input": "the last commit"},
      "folder": "~/p"
    }"#;

    fn review() -> Blueprint {
        let workflow: old::Workflow = serde_json::from_str(REVIEW).expect("1.0 workflow");
        convert(&workflow, "review-fix", "review-fix.json", &|account| {
            (account == "cx").then_some(Agent::Codex)
        })
    }

    #[test]
    fn a_workflow_of_1_0_becomes_a_blueprint_that_can_be_launched() {
        let blueprint = review();
        let problems: Vec<String> = check(&blueprint).into_iter().map(|p| p.message).collect();
        assert_eq!(problems, Vec::<String>::new());
        let ids: Vec<&str> = blueprint
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "start",
                "review",
                "fix",
                "test",
                "hook",
                "report",
                "if-review",
                "if-test"
            ]
        );
        let review = &blueprint.nodes[1];
        assert_eq!(review.title, "Review the diff");
        assert_eq!((review.x, review.y), (100.0, 50.0));
        let Kind::Agent {
            agent,
            account,
            prompt,
            gives,
        } = &review.kind
        else {
            panic!("agent");
        };
        assert_eq!(*agent, Agent::Codex);
        assert_eq!(account.as_deref(), Some("cx"));
        assert_eq!(
            prompt,
            "Hand this task to your agent « reviewer ».\n\nReview {input}."
        );
        assert_eq!(gives[0].name, "review_verdict");
        let Kind::Start {
            inputs, schedules, ..
        } = &blueprint.nodes[0].kind
        else {
            panic!("start");
        };
        assert_eq!(inputs[0].name, INPUT);
        assert_eq!(schedules[0].when, When::Minutes { minutes: 60 });
        assert_eq!(schedules[0].project, "~/p");
        assert_eq!(schedules[0].values[INPUT], "the last commit");
        assert!(blueprint.description.starts_with(
            "Taken from kindric 1.0 (workflows/defs/review-fix.json). It worked in ~/p"
        ));
    }

    #[test]
    fn templates_and_scripts_read_the_new_fields() {
        let blueprint = review();
        let node = |id: &str| blueprint.node(id).expect(id);
        let Kind::Agent { prompt, .. } = &node("fix").kind else {
            panic!("agent");
        };
        assert_eq!(
            prompt,
            "Fix what {review_verdict} says; last test: {output}"
        );
        let Kind::Command { command } = &node("test").kind else {
            panic!("command");
        };
        // The verdict keeps its variable; its own last code is gone; braces are kept from fields.
        assert_eq!(
            command,
            "make test | awk '{print }' && echo \"$KINDRIC_REVIEW_VERDICT\" ${home:-} $KINDRIC_TEST_CODE"
        );
        let needs = |id: &str| -> Vec<String> {
            node(id)
                .needs
                .iter()
                .map(|need| need.name.clone())
                .collect()
        };
        assert_eq!(needs("test"), ["review_verdict"]);
        assert!(
            blueprint
                .description
                .contains("$KINDRIC_TEST_CODE was its own last value")
        );
        // What changed name is set from the new field first.
        let Kind::Command { command } = &node("report").kind else {
            panic!("command");
        };
        let first = if cfg!(windows) {
            "$env:KINDRIC_HOOK_OK = if ({status} -like '2??') {'true'} else {'false'}\n$env:KINDRIC_TEST_CODE = {exit_code}\n"
        } else {
            "export KINDRIC_HOOK_OK=$(case {status} in 2??) echo true;; *) echo false;; esac)\nexport KINDRIC_TEST_CODE={exit_code}\n"
        };
        assert_eq!(
            *command,
            format!("{first}echo $KINDRIC_HOOK_OK $KINDRIC_TEST_CODE")
        );
        assert_eq!(needs("report"), ["exit_code", "status"]);
        let Kind::Api {
            method, url, body, ..
        } = &node("hook").kind
        else {
            panic!("api");
        };
        assert_eq!(*method, Method::Post);
        assert_eq!(url, "https://h.example/x?v={review_verdict}");
        assert_eq!(body, "{\"ok\": \"{exit_code}\"}");
    }

    #[test]
    fn conditions_go_through_condition_nodes() {
        let blueprint = review();
        let edges: Vec<(&str, &str, Option<Branch>)> = blueprint
            .edges
            .iter()
            .map(|edge| (edge.from.as_str(), edge.to.as_str(), edge.branch))
            .collect();
        for edge in [
            ("start", "review", None),
            ("review", "if-review", None),
            ("if-review", "fix", Some(Branch::Yes)),
            ("if-review", "hook", Some(Branch::No)),
            ("test", "if-test", None),
            ("if-test", "fix", Some(Branch::Yes)),
            ("if-test", "hook", Some(Branch::No)),
        ] {
            assert!(edges.contains(&edge), "{edge:?} in {edges:?}");
        }
        let Kind::Condition { test } = &blueprint.node("if-test").expect("if").kind else {
            panic!("condition");
        };
        assert_eq!(
            (test.field.as_str(), test.op, test.value.as_str()),
            ("exit_code", Op::NotEquals, "0")
        );
    }

    #[test]
    fn a_converted_workflow_runs_its_loop_until_the_tests_pass() {
        let mut run = Run {
            id: "r".into(),
            blueprint: review(),
            project: "/p".into(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: BTreeMap::from([(INPUT.into(), "x".into())]),
            started: 0,
            ended: None,
            worktree: None,
            steps: Vec::new(),
        };
        let mut seen = Vec::new();
        let mut tests = 0;
        for now in 0..50 {
            let next = plan(&run);
            if next.finished {
                break;
            }
            let Some(launch): Option<Launch> = next.launch.into_iter().next() else {
                break;
            };
            seen.push(launch.node.clone());
            let index = begin(&mut run, &launch, now, None);
            let gave = |pairs: &[(&str, &str)]| {
                Outcome::Gave(
                    pairs
                        .iter()
                        .map(|(k, v)| ((*k).into(), (*v).into()))
                        .collect(),
                )
            };
            let outcome = match launch.node.as_str() {
                "start" => gave(&[(INPUT, "x")]),
                "review" => gave(&[("review_verdict", "fix")]),
                "test" => {
                    tests += 1;
                    gave(&[
                        ("exit_code", if tests < 2 { "1" } else { "0" }),
                        ("output", ""),
                    ])
                }
                "if-review" | "if-test" => {
                    let node = run.blueprint.node(&launch.node).expect("node").clone();
                    let Kind::Condition { test } = node.kind else {
                        panic!("condition");
                    };
                    let fields = crate::engine::fields(&run);
                    Outcome::Took(if crate::engine::holds(&test, &fields) {
                        Branch::Yes
                    } else {
                        Branch::No
                    })
                }
                "hook" => gave(&[("status", "200"), ("body", "")]),
                _ => gave(&[]),
            };
            finish(&mut run, index, now, outcome);
        }
        assert_eq!(
            seen,
            [
                "start",
                "review",
                "if-review",
                "fix",
                "test",
                "if-test",
                "fix",
                "test",
                "if-test",
                "hook",
                "report"
            ]
        );
    }

    #[test]
    fn import_takes_each_file_once_and_leaves_the_old_ones() {
        let data = std::env::temp_dir().join(format!("kindric-legacy-{}", std::process::id()));
        let defs = old_dir(&data);
        fs::create_dir_all(&defs).expect("defs");
        fs::write(defs.join("review-fix.json"), REVIEW).expect("write");
        fs::write(defs.join("broken.json"), "{").expect("write");
        let none = |_: &str| None;
        let first = import(&data, &none).expect("import");
        assert_eq!(first.len(), 2);
        assert!(
            first[0]
                .problem
                .as_deref()
                .is_some_and(|p| p.contains("broken.json"))
        );
        assert_eq!(first[1].blueprint.as_deref(), Some("review-fix"));
        let root = store::root(&data);
        assert_eq!(
            store::load(&root, "review-fix").expect("saved").name,
            "Review & fix"
        );
        assert_eq!(
            fs::read_to_string(defs.join("review-fix.json")).expect("kept"),
            REVIEW
        );
        // Deleted since: it does not come back.
        store::delete(&root, "review-fix").expect("delete");
        assert_eq!(import(&data, &none).expect("again"), Vec::new());
        assert!(store::load(&root, "review-fix").is_err());
        fs::remove_dir_all(&data).expect("clean");
    }

    #[test]
    fn nothing_to_take_writes_nothing() {
        let data = std::env::temp_dir().join(format!("kindric-legacy-none-{}", std::process::id()));
        assert_eq!(import(&data, &|_| None).expect("import"), Vec::new());
        assert!(!data.exists());
    }

    fn on_event(on: &str) -> Blueprint {
        let text = REVIEW.replace(
            r#""schedule": {"every_minutes": 60, "input": "the last commit"}"#,
            &format!(r#""schedule": {{"on": "{on}"}}"#),
        );
        let workflow: old::Workflow = serde_json::from_str(&text).expect("1.0 workflow");
        convert(&workflow, "review-fix", "review-fix.json", &|_| None)
    }

    fn events_of(blueprint: &Blueprint) -> Vec<(Event, String)> {
        let Kind::Start {
            events, schedules, ..
        } = &blueprint.nodes[0].kind
        else {
            panic!("start");
        };
        assert!(schedules.is_empty());
        events
            .iter()
            .map(|listen| (listen.on, listen.project.clone()))
            .collect()
    }

    #[test]
    fn a_workflow_started_by_an_event_keeps_it() {
        let session = on_event("session_done");
        assert_eq!(
            events_of(&session),
            [(Event::SessionDone, "~/p".to_owned())]
        );
        assert!(check(&session).is_empty(), "{:?}", check(&session));
        assert!(!session.description.contains("event"));
        let pull_request = on_event("pr_opened");
        assert_eq!(
            events_of(&pull_request),
            [(Event::PrOpened, "~/p".to_owned())]
        );
        assert!(check(&pull_request).is_empty());
        let unknown = on_event("tag_pushed");
        assert!(events_of(&unknown).is_empty());
        assert!(
            unknown
                .description
                .contains("It started on the event « tag_pushed », which kindric does not know")
        );
    }
}
