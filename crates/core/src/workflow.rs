//! Workflows of agents and tools (A13, decisions 737 to 744). A workflow is a graph: each block is an
//! agent, which runs in its own session and gives back the output declared for it, or a tool (a
//! script, an HTTP call, a page read) that kindric runs itself, without AI. Links carry a block's
//! output to the next ones; a link may hold a condition on that output, and a link that goes back
//! runs its target again, and what follows it. This module is the engine only: it says what to
//! start and takes the results; running sessions and tools is the caller's.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// How many times a block may run in one pass of a workflow before it waits for the user.
pub const DEFAULT_MAX_RUNS: u32 = 5;

/// How many sessions of agent blocks one pass runs at the same time.
pub const DEFAULT_MAX_PARALLEL: usize = 3;

/// The name `{{input}}` gives to the text the workflow was started with.
const INPUT: &str = "input";

fn default_max_runs() -> u32 {
    DEFAULT_MAX_RUNS
}

fn default_max_parallel() -> usize {
    DEFAULT_MAX_PARALLEL
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub name: String,
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default = "default_max_parallel")]
    pub max_parallel: usize,
    /// When kindric starts it on its own (decisions 754, 766); none: only by « run ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    /// The folder of the project it was made in (decision 763); none: it belongs to the projects
    /// its blocks work in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Workflow {
    /// The folders it works in, which give the projects it belongs to (decision 763): its own
    /// folder, then those its blocks name, each once.
    pub fn folders(&self) -> Vec<String> {
        let blocks = self.blocks.iter().filter_map(|block| match &block.kind {
            Kind::Agent { directory, .. } | Kind::Script { directory, .. } => Some(directory),
            _ => None,
        });
        let mut folders: Vec<String> = Vec::new();
        for folder in self.folder.iter().chain(blocks).map(|folder| folder.trim()).filter(|folder| !folder.is_empty()) {
            if !folders.iter().any(|known| known == folder) {
                folders.push(folder.to_string());
            }
        }
        folders
    }
}

/// The shortest time between two passes kindric starts on its own: each agent block opens a session.
pub const MIN_EVERY_MINUTES: u32 = 5;

/// How a workflow starts on its own: every `every_minutes`, from `input`; or on an event (decision
/// 766), from what the event says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    untagged,
    expecting = "a schedule: { \"every_minutes\": 60, \"input\": \"…\" }, { \"on\": \"session_done\" } or { \"on\": \"pr_opened\" }"
)]
pub enum Schedule {
    Every {
        every_minutes: u32,
        #[serde(default)]
        input: String,
    },
    On {
        on: Event,
    },
}

/// What starts a workflow on its own (decision 766).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A session of the workflow's project finished a turn; one a pass started does not count.
    SessionDone,
    /// A pull request opened in the repository of the workflow's folder.
    PrOpened,
}

impl Schedule {
    /// Whether a pass is due at `now`, the last one having started at `last` (milliseconds since
    /// the epoch): never started yet, or `every_minutes` ago at least. An event is never due by
    /// the clock.
    pub fn due(&self, last: Option<u128>, now: u128) -> bool {
        match self {
            Schedule::Every { every_minutes, .. } => last.is_none_or(|last| now.saturating_sub(last) >= u128::from(*every_minutes) * 60_000),
            Schedule::On { .. } => false,
        }
    }

    /// The event that starts it, if it starts on one.
    pub fn event(&self) -> Option<Event> {
        match self {
            Schedule::On { on } => Some(*on),
            Schedule::Every { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    /// What templates and links name the block by: letters, digits, `_` and `-`.
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub kind: Kind,
    #[serde(default = "default_max_runs")]
    pub max_runs: u32,
    /// Where the page draws it, `[x, y]` on the canvas; none: the page places it (decision 751).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// A session on `account` (the project's account when none) in `directory`, told `prompt`.
    Agent {
        #[serde(default)]
        account: Option<String>,
        /// The agent of kindric's agents (A1) the session hands the task to; none: the session itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        directory: String,
        prompt: String,
        output: Vec<Field>,
    },
    /// A command run by the system's shell in `directory`.
    Script { command: String, directory: String },
    /// An HTTP request.
    Http {
        method: String,
        url: String,
        #[serde(default)]
        body: String,
    },
    /// The text of a web page, read only.
    Page { url: String },
}

/// A named value a block gives back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    YesNo,
    Number,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    /// None: the link always carries the output on.
    #[serde(default)]
    pub condition: Option<Condition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub field: String,
    pub op: Op,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Is,
    IsNot,
    Contains,
}

fn field(name: &str, kind: FieldKind, description: &str) -> Field {
    Field { name: name.to_string(), kind, description: description.to_string() }
}

impl Kind {
    /// What the block gives back: declared for an agent, fixed for a tool.
    pub fn fields(&self) -> Vec<Field> {
        match self {
            Kind::Agent { output, .. } => output.clone(),
            Kind::Script { .. } => vec![
                field("ok", FieldKind::YesNo, "the command exited with 0"),
                field("code", FieldKind::Number, "its exit code"),
                field("output", FieldKind::Text, "what it wrote, out then errors"),
            ],
            Kind::Http { .. } => vec![
                field("ok", FieldKind::YesNo, "the status is 2xx"),
                field("status", FieldKind::Number, "the HTTP status"),
                field("body", FieldKind::Text, "the body of the answer"),
            ],
            Kind::Page { .. } => vec![
                field("ok", FieldKind::YesNo, "the page was read"),
                field("text", FieldKind::Text, "the text of the page"),
            ],
        }
    }

    /// The texts where `{{…}}` is replaced before the block runs.
    fn templates(&self) -> Vec<&str> {
        match self {
            Kind::Agent { prompt, .. } => vec![prompt],
            Kind::Script { command, .. } => vec![command],
            Kind::Http { url, body, .. } => vec![url, body],
            Kind::Page { url } => vec![url],
        }
    }
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The `{{…}}` names of a text, trimmed; Err when a `{{` is not closed.
fn references(text: &str) -> Result<Vec<&str>, String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let close = after.find("}}").ok_or_else(|| format!("`{{{{` without `}}}}` in « {text} »"))?;
        names.push(after[..close].trim());
        rest = &after[close + 2..];
    }
    Ok(names)
}

/// The problems of a workflow, each one a sentence the user (or the agent that wrote it) can act
/// on; none: it can run.
pub fn problems(workflow: &Workflow) -> Vec<String> {
    check(workflow).err().unwrap_or_default()
}

/// The problems of a workflow, each one a sentence the user can act on, and which links go back.
fn check(workflow: &Workflow) -> Result<Vec<bool>, Vec<String>> {
    let mut problems = Vec::new();
    if workflow.name.trim().is_empty() {
        problems.push("The workflow has no name.".to_string());
    }
    if workflow.blocks.is_empty() {
        problems.push("The workflow has no block.".to_string());
    }
    if workflow.max_parallel == 0 {
        problems.push("At least one session must be allowed at a time.".to_string());
    }
    match &workflow.schedule {
        Some(Schedule::Every { every_minutes, .. }) if *every_minutes < MIN_EVERY_MINUTES => {
            problems.push(format!("A workflow started on its own waits at least {MIN_EVERY_MINUTES} minutes between two passes."));
        }
        Some(Schedule::On { .. }) if workflow.folders().is_empty() => {
            problems.push("A workflow started by an event needs a project: give it a folder, or a block that works in one.".to_string());
        }
        _ => {}
    }
    let mut fields: BTreeMap<&str, Vec<Field>> = BTreeMap::new();
    for block in &workflow.blocks {
        if !is_valid_id(&block.id) || block.id == INPUT {
            problems.push(format!("Block « {} »: its id may only hold letters, digits, _ and -, and not be `input`.", block.id));
        }
        if fields.insert(&block.id, block.kind.fields()).is_some() {
            problems.push(format!("Two blocks are named « {} ».", block.id));
        }
        if block.max_runs == 0 {
            problems.push(format!("Block « {} » must be allowed to run at least once.", block.id));
        }
        problems.extend(check_kind(&block.id, &block.kind));
    }
    for block in &workflow.blocks {
        for text in block.kind.templates() {
            match references(text) {
                Err(problem) => problems.push(format!("Block « {} »: {problem}.", block.id)),
                Ok(names) if matches!(block.kind, Kind::Script { .. }) && !names.is_empty() => {
                    // A value put into a command could run as shell code (decision 747).
                    let variables: Vec<String> = names.iter().map(|name| format!("${}", variable_of(name))).collect();
                    problems.push(format!(
                        "Block « {} »: a script reads the other blocks from its environment, not through `{{{{…}}}}`: write {} instead.",
                        block.id,
                        variables.join(", ")
                    ));
                }
                Ok(names) => {
                    for name in names {
                        if !is_known_reference(name, &fields) {
                            problems.push(format!("Block « {} »: `{{{{{name}}}}}` names no block's field (write `{{{{block.field}}}}` or `{{{{input}}}}`).", block.id));
                        } else if let Some((from, _)) = name.split_once('.')
                            && !leads_to(workflow, from, &block.id)
                        {
                            problems.push(format!("Block « {} »: `{{{{{name}}}}}` reads « {from} », which no link leads from to « {} ».", block.id, block.id));
                        }
                    }
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    for link in &workflow.links {
        if !seen.insert((&link.from, &link.to)) {
            problems.push(format!("Two links go from « {} » to « {} ».", link.from, link.to));
        }
        let Some(from) = fields.get(link.from.as_str()) else {
            problems.push(format!("A link starts from « {} », which is no block.", link.from));
            continue;
        };
        if !fields.contains_key(link.to.as_str()) {
            problems.push(format!("A link goes to « {} », which is no block.", link.to));
        }
        if let Some(condition) = &link.condition
            && let Some(problem) = check_condition(link, condition, from)
        {
            problems.push(problem);
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let back = back_links(workflow);
    match back {
        Ok(back) => Ok(back),
        Err(problem) => Err(vec![problem]),
    }
}

fn check_kind(id: &str, kind: &Kind) -> Vec<String> {
    let mut problems = Vec::new();
    let mut empty = |what: &str, text: &str| {
        if text.trim().is_empty() {
            problems.push(format!("Block « {id} » has no {what}."));
        }
    };
    match kind {
        Kind::Agent { directory, prompt, output, .. } => {
            empty("folder", directory);
            empty("task", prompt);
            if output.is_empty() {
                problems.push(format!("Block « {id} » declares no output: say what the agent gives back."));
            }
            let mut names = BTreeSet::new();
            for field in output {
                if !is_valid_id(&field.name) {
                    problems.push(format!("Block « {id} »: the output « {} » may only hold letters, digits, _ and -.", field.name));
                }
                if !names.insert(&field.name) {
                    problems.push(format!("Block « {id} » declares « {} » twice.", field.name));
                }
            }
        }
        Kind::Script { command, directory } => {
            empty("command", command);
            empty("folder", directory);
        }
        Kind::Http { method, url, .. } => {
            empty("URL", url);
            if !["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
                problems.push(format!("Block « {id} »: the method « {method} » is not one of GET, POST, PUT, PATCH, DELETE."));
            }
        }
        Kind::Page { url } => empty("URL", url),
    }
    problems
}

/// The environment variable a script reads `input` or `block.field` from: `KINDRIC_INPUT`,
/// `KINDRIC_TESTS_OUTPUT`.
pub fn variable_of(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    format!("KINDRIC_{name}")
}

/// Whether some links, loops included, go from `from` to `to`; a block reads its own last output.
fn leads_to(workflow: &Workflow, from: &str, to: &str) -> bool {
    let mut seen = BTreeSet::from([from]);
    let mut todo = vec![from];
    while let Some(id) = todo.pop() {
        if id == to {
            return true;
        }
        for link in workflow.links.iter().filter(|link| link.from == id) {
            if seen.insert(link.to.as_str()) {
                todo.push(&link.to);
            }
        }
    }
    false
}

fn is_known_reference(name: &str, fields: &BTreeMap<&str, Vec<Field>>) -> bool {
    if name == INPUT {
        return true;
    }
    let Some((block, field)) = name.split_once('.') else {
        return false;
    };
    fields.get(block).is_some_and(|fields| fields.iter().any(|known| known.name == field))
}

fn check_condition(link: &Link, condition: &Condition, from: &[Field]) -> Option<String> {
    let at = format!("The link from « {} » to « {} »", link.from, link.to);
    let Some(field) = from.iter().find(|field| field.name == condition.field) else {
        return Some(format!("{at} tests « {} », which « {} » does not give back.", condition.field, link.from));
    };
    match (field.kind, condition.op) {
        (FieldKind::Text, _) => None,
        (_, Op::Contains) => Some(format!("{at}: « contains » only tests a text.")),
        (FieldKind::YesNo, _) if !["true", "false"].contains(&condition.value.trim()) => {
            Some(format!("{at}: « {} » is yes or no, test it against true or false.", condition.field))
        }
        (FieldKind::Number, _) if condition.value.trim().parse::<f64>().is_err() => {
            Some(format!("{at}: « {} » is a number, « {} » is not.", condition.field, condition.value))
        }
        _ => None,
    }
}

/// Which links go back: a depth-first walk from the blocks that start finds a link to a block still
/// being walked. The first block always starts, as the trigger of n8n does, so that a loop can come
/// back to it; so does any block nothing leads to. Err when a block cannot be reached.
fn back_links(workflow: &Workflow) -> Result<Vec<bool>, String> {
    let index: BTreeMap<&str, usize> = workflow.blocks.iter().enumerate().map(|(at, block)| (block.id.as_str(), at)).collect();
    let mut outgoing: Vec<Vec<(usize, usize)>> = vec![Vec::new(); workflow.blocks.len()];
    let mut led_to = vec![false; workflow.blocks.len()];
    for (at, link) in workflow.links.iter().enumerate() {
        let (Some(&from), Some(&to)) = (index.get(link.from.as_str()), index.get(link.to.as_str())) else {
            continue;
        };
        outgoing[from].push((at, to));
        if from != to {
            led_to[to] = true;
        }
    }
    let starts: Vec<usize> = (0..workflow.blocks.len()).filter(|&at| at == 0 || !led_to[at]).collect();
    let mut back = vec![false; workflow.links.len()];
    // 0 not seen, 1 being walked, 2 done.
    let mut seen = vec![0u8; workflow.blocks.len()];
    for start in starts {
        walk(start, &outgoing, &mut seen, &mut back);
    }
    if let Some(at) = seen.iter().position(|&state| state == 0) {
        return Err(format!("Block « {} » cannot be reached from a block that starts.", workflow.blocks[at].id));
    }
    Ok(back)
}

fn walk(block: usize, outgoing: &[Vec<(usize, usize)>], seen: &mut [u8], back: &mut [bool]) {
    if seen[block] != 0 {
        return;
    }
    seen[block] = 1;
    for &(link, to) in &outgoing[block] {
        if seen[to] == 1 {
            back[link] = true;
        } else {
            walk(to, outgoing, seen, back);
        }
    }
    seen[block] = 2;
}

/// Checks what a block gave back against what it declared, and keeps only that.
pub fn check_output(fields: &[Field], given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut problems = Vec::new();
    let mut kept = Map::new();
    for field in fields {
        let fits = match (field.kind, given.get(&field.name)) {
            (_, None) => {
                problems.push(format!("`{}` is missing", field.name));
                continue;
            }
            (FieldKind::Text, Some(value)) => value.is_string(),
            (FieldKind::YesNo, Some(value)) => value.is_boolean(),
            (FieldKind::Number, Some(value)) => value.is_number(),
        };
        let Some(value) = given.get(&field.name) else {
            continue;
        };
        if fits {
            kept.insert(field.name.clone(), value.clone());
        } else {
            let expected = match field.kind {
                FieldKind::Text => "a text",
                FieldKind::YesNo => "true or false",
                FieldKind::Number => "a number",
            };
            problems.push(format!("`{}` must be {expected}", field.name));
        }
    }
    if problems.is_empty() {
        Ok(kept)
    } else {
        Err(format!("The output is not the one declared: {}.", problems.join(", ")))
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn holds(condition: &Condition, output: &Map<String, Value>) -> bool {
    let value = output.get(&condition.field).unwrap_or(&Value::Null);
    let wanted = condition.value.trim();
    let is = match value {
        Value::Bool(yes) => wanted == if *yes { "true" } else { "false" },
        Value::Number(number) => wanted.parse::<f64>().ok() == number.as_f64(),
        // An agent writes « Yes » or « yes »: a text is the same whatever its case (decision 747).
        other => text_of(other).trim().to_lowercase() == wanted.to_lowercase(),
    };
    match condition.op {
        Op::Is => is,
        Op::IsNot => !is,
        Op::Contains => text_of(value).to_lowercase().contains(&wanted.to_lowercase()),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Pending,
    Running,
    Done,
    /// No link that leads to it carried anything this pass.
    Skipped,
    /// It could not run: the reason.
    Failed { reason: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlockRun {
    pub status: Status,
    pub runs: u32,
    /// The last output it gave, kept when a loop runs it again, so the blocks before can read it.
    pub output: Option<Map<String, Value>>,
    /// Running when a loop sent the work back before it: its result will be dropped.
    #[serde(default)]
    pub stale: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LinkState {
    Waiting,
    Fired,
    Skipped,
}

/// What a pass of a workflow is doing. A pass never waits for the user (decision 754): a block
/// that could not run is run again while it may, then fails, and the rest goes on without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Blocks run or can start.
    Working,
    Over,
}

/// A block to start, its texts filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub block: String,
    pub kind: Kind,
    /// For a script: `KINDRIC_INPUT` and `KINDRIC_<BLOCK>_<FIELD>` of every output given so far.
    pub environment: Vec<(String, String)>,
}

/// One pass of a workflow, from the text it was started with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    workflow: Workflow,
    back: Vec<bool>,
    input: String,
    blocks: BTreeMap<String, BlockRun>,
    links: Vec<LinkState>,
    /// The user stopped the pass: nothing starts any more.
    #[serde(default)]
    stopped: bool,
}

impl Run {
    pub fn new(workflow: Workflow, input: &str) -> Result<Self, Vec<String>> {
        let back = check(&workflow)?;
        let blocks = workflow
            .blocks
            .iter()
            .map(|block| {
                let run = BlockRun { status: Status::Pending, runs: 0, output: None, stale: false };
                (block.id.clone(), run)
            })
            .collect();
        let links = vec![LinkState::Waiting; workflow.links.len()];
        let mut run = Self { workflow, back, input: input.to_string(), blocks, links, stopped: false };
        run.settle();
        Ok(run)
    }

    pub fn workflow(&self) -> &Workflow {
        &self.workflow
    }

    pub fn block(&self, id: &str) -> Option<&BlockRun> {
        self.blocks.get(id)
    }

    /// The links a depth-first walk found going back, in the order of the workflow's links: the
    /// page draws them as loops, so the user sees which one runs a block again.
    pub fn loop_links(&self) -> &[bool] {
        &self.back
    }

    pub fn state(&self) -> State {
        if self.stopped {
            return State::Over;
        }
        let working = self.workflow.blocks.iter().any(|block| self.is_running(&block.id) || self.is_ready(&block.id));
        if working { State::Working } else { State::Over }
    }

    /// The blocks that can start now, marked as running; none once stopped. A block that ran as
    /// many times as its max_runs fails instead: the loop that brought it back ends there.
    pub fn next_starts(&mut self) -> Vec<Start> {
        let mut starts = Vec::new();
        if self.stopped {
            return starts;
        }
        let mut agents = self.workflow.blocks.iter().filter(|block| is_agent(&block.kind) && self.is_running(&block.id)).count();
        for block in self.workflow.blocks.clone() {
            if !self.is_ready(&block.id) {
                continue;
            }
            if is_agent(&block.kind) && agents >= self.workflow.max_parallel {
                continue;
            }
            let Some(run) = self.blocks.get_mut(&block.id) else {
                continue;
            };
            if run.runs >= block.max_runs {
                let reason = format!("it ran {} times, the most its max runs allows", run.runs);
                self.fail(&block.id, reason);
                continue;
            }
            run.status = Status::Running;
            run.runs += 1;
            if is_agent(&block.kind) {
                agents += 1;
            }
            let kind = self.filled(&block.kind);
            let environment = if matches!(block.kind, Kind::Script { .. }) { self.environment() } else { Vec::new() };
            starts.push(Start { block: block.id, kind, environment });
        }
        starts
    }

    /// Marks a block failed: what only it leads to is skipped, the rest goes on.
    fn fail(&mut self, id: &str, reason: String) {
        if let Some(run) = self.blocks.get_mut(id) {
            run.status = Status::Failed { reason };
            run.stale = false;
        }
        self.skip_after(id);
        self.settle();
    }

    /// Stops the pass: the blocks still running are marked stopped, nothing starts any more. The
    /// caller stops their sessions and tools.
    pub fn stop(&mut self) -> Vec<String> {
        self.halt("stopped by the user")
    }

    /// Ends the pass for `reason`: the blocks still running fail with it, nothing starts any more.
    /// The blocks that were running.
    pub fn halt(&mut self, reason: &str) -> Vec<String> {
        self.stopped = true;
        let mut running = Vec::new();
        for (id, run) in &mut self.blocks {
            if run.status == Status::Running {
                run.status = Status::Failed { reason: reason.to_string() };
                run.stale = false;
                running.push(id.clone());
            }
        }
        running
    }

    /// The running block `id` waits to run again, its result due before dropped: kindric closed
    /// while it ran and nothing is left to wait for (decision 786). Its runs still count.
    pub fn requeue(&mut self, id: &str) {
        if let Some(run) = self.blocks.get_mut(id)
            && run.status == Status::Running
        {
            run.status = Status::Pending;
            run.stale = false;
        }
    }

    /// The blocks running now, in the workflow's order.
    pub fn running(&self) -> Vec<String> {
        self.workflow.blocks.iter().filter(|block| self.is_running(&block.id)).map(|block| block.id.clone()).collect()
    }

    /// Takes what a running block gave back. Err: it could not run (a tool that cannot start, a
    /// session gone without its output; the caller says so): it runs again while its max_runs
    /// allows, then fails and what only it leads to is skipped (decision 754). An output
    /// that is not the one declared is refused and changes nothing, so the agent can give it again.
    pub fn finished(&mut self, id: &str, result: Result<Map<String, Value>, String>) -> Result<(), String> {
        let fields = match self.workflow.blocks.iter().find(|block| block.id == id) {
            Some(block) => block.kind.fields(),
            None => return Err(format!("« {id} » is no block of « {} ».", self.workflow.name)),
        };
        let Some(run) = self.blocks.get_mut(id) else {
            return Err(format!("« {id} » is no block of « {} ».", self.workflow.name));
        };
        if run.status != Status::Running {
            return Err(format!("« {id} » is not running."));
        }
        if run.stale {
            run.stale = false;
            run.status = Status::Pending;
            self.settle();
            return Ok(());
        }
        let output = match result {
            Err(reason) => {
                let max = self.workflow.blocks.iter().find(|block| block.id == id).map_or(DEFAULT_MAX_RUNS, |block| block.max_runs);
                if run.runs < max {
                    run.status = Status::Pending;
                } else {
                    self.fail(id, format!("{reason} (tried {max} times)"));
                }
                return Ok(());
            }
            Ok(given) => check_output(&fields, &given)?,
        };
        run.status = Status::Done;
        run.output = Some(output.clone());
        let mut again = Vec::new();
        for (at, link) in self.workflow.links.iter().enumerate() {
            if link.from != id {
                continue;
            }
            let fires = link.condition.as_ref().is_none_or(|condition| holds(condition, &output));
            if self.back[at] {
                if fires {
                    again.push(link.to.clone());
                }
            } else {
                self.links[at] = if fires { LinkState::Fired } else { LinkState::Skipped };
            }
        }
        for target in again {
            self.reset(&target);
        }
        self.settle();
        Ok(())
    }

    fn is_running(&self, id: &str) -> bool {
        self.blocks.get(id).is_some_and(|run| run.status == Status::Running)
    }

    /// Pending, and every forward link that leads to it has carried something or been skipped,
    /// one at least carried something (or nothing leads to it).
    fn is_ready(&self, id: &str) -> bool {
        if !self.blocks.get(id).is_some_and(|run| run.status == Status::Pending) {
            return false;
        }
        let incoming: Vec<LinkState> = self.forward_into(id).map(|at| self.links[at]).collect();
        incoming.is_empty() || (!incoming.contains(&LinkState::Waiting) && incoming.contains(&LinkState::Fired))
    }

    fn forward_into<'a>(&'a self, id: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.workflow.links.iter().enumerate().filter(move |(at, link)| link.to == id && !self.back[*at]).map(|(at, _)| at)
    }

    fn skip_after(&mut self, id: &str) {
        for (at, link) in self.workflow.links.iter().enumerate() {
            if link.from == id && !self.back[at] {
                self.links[at] = LinkState::Skipped;
            }
        }
    }

    /// Skips the blocks every forward link into which was skipped, until nothing changes.
    fn settle(&mut self) {
        loop {
            let skipped: Vec<String> = self
                .workflow
                .blocks
                .iter()
                .map(|block| block.id.clone())
                .filter(|id| {
                    let pending = self.blocks.get(id).is_some_and(|run| run.status == Status::Pending);
                    let incoming: Vec<LinkState> = self.forward_into(id).map(|at| self.links[at]).collect();
                    pending && !incoming.is_empty() && incoming.iter().all(|state| *state == LinkState::Skipped)
                })
                .collect();
            if skipped.is_empty() {
                return;
            }
            for id in skipped {
                if let Some(run) = self.blocks.get_mut(&id) {
                    run.status = Status::Skipped;
                }
                self.skip_after(&id);
            }
        }
    }

    /// A loop sends the work back to `target`: it and every block after it wait to run again,
    /// keeping their last output; one still running has its result dropped.
    fn reset(&mut self, target: &str) {
        let mut region = BTreeSet::from([target.to_string()]);
        let mut todo = vec![target.to_string()];
        while let Some(id) = todo.pop() {
            for (at, link) in self.workflow.links.iter().enumerate() {
                if link.from == id && !self.back[at] && region.insert(link.to.clone()) {
                    todo.push(link.to.clone());
                }
            }
        }
        for id in &region {
            if let Some(run) = self.blocks.get_mut(id) {
                if run.status == Status::Running {
                    run.stale = true;
                } else {
                    run.status = Status::Pending;
                }
            }
        }
        for (at, link) in self.workflow.links.iter().enumerate() {
            if region.contains(&link.from) && !self.back[at] {
                self.links[at] = LinkState::Waiting;
            }
        }
    }

    /// The block's kind with `{{input}}` and `{{block.field}}` replaced; a block that has not given
    /// its output yet gives an empty text.
    fn filled(&self, kind: &Kind) -> Kind {
        let fill = |text: &str| self.fill(text, false);
        match kind {
            Kind::Agent { account, agent, directory, prompt, output } => Kind::Agent {
                account: account.clone(),
                agent: agent.clone(),
                directory: directory.clone(),
                prompt: fill(prompt),
                output: output.clone(),
            },
            // check refuses `{{…}}` in a command: the script reads its environment.
            Kind::Script { command, directory } => Kind::Script { command: command.clone(), directory: directory.clone() },
            Kind::Http { method, url, body } => Kind::Http { method: method.clone(), url: self.fill(url, true), body: fill(body) },
            Kind::Page { url } => Kind::Page { url: self.fill(url, true) },
        }
    }

    /// `text` with `{{input}}` and `{{block.field}}` replaced; in a URL each value is encoded, so that
    /// it stays one value. A block that has not given its output yet gives an empty text.
    fn fill(&self, text: &str, in_url: bool) -> String {
        let mut filled = String::new();
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            let after = &rest[open + 2..];
            let Some(close) = after.find("}}") else {
                break;
            };
            filled.push_str(&rest[..open]);
            let value = self.value_of(after[..close].trim());
            filled.push_str(&if in_url { percent_encoded(&value) } else { value });
            rest = &after[close + 2..];
        }
        filled.push_str(rest);
        filled
    }

    fn value_of(&self, name: &str) -> String {
        if name == INPUT {
            return self.input.clone();
        }
        let Some((block, field)) = name.split_once('.') else {
            return String::new();
        };
        self.blocks.get(block).and_then(|run| run.output.as_ref()).and_then(|output| output.get(field)).map(text_of).unwrap_or_default()
    }

    /// What a script reads: the input, and every field of every output given so far.
    fn environment(&self) -> Vec<(String, String)> {
        let mut environment = vec![(variable_of(INPUT), self.input.clone())];
        for (id, run) in &self.blocks {
            for (field, value) in run.output.iter().flatten() {
                environment.push((variable_of(&format!("{id}.{field}")), text_of(value)));
            }
        }
        environment
    }
}

/// Every byte but letters, digits and `-._~` written as `%XX`.
fn percent_encoded(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn is_agent(kind: &Kind) -> bool {
    matches!(kind, Kind::Agent { .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(id: &str, prompt: &str, output: &[(&str, FieldKind)]) -> Block {
        let output = output.iter().map(|(name, kind)| field(name, *kind, "")).collect();
        Block { id: id.into(), title: String::new(), kind: Kind::Agent { account: None, agent: None, directory: "~/p".into(), prompt: prompt.into(), output }, max_runs: DEFAULT_MAX_RUNS, position: None }
    }

    fn script(id: &str, command: &str) -> Block {
        Block { id: id.into(), title: String::new(), kind: Kind::Script { command: command.into(), directory: "~/p".into() }, max_runs: DEFAULT_MAX_RUNS, position: None }
    }

    fn link(from: &str, to: &str) -> Link {
        Link { from: from.into(), to: to.into(), condition: None }
    }

    fn when(from: &str, to: &str, field: &str, op: Op, value: &str) -> Link {
        Link { from: from.into(), to: to.into(), condition: Some(Condition { field: field.into(), op, value: value.into() }) }
    }

    fn flow(blocks: Vec<Block>, links: Vec<Link>) -> Workflow {
        Workflow { name: "review".into(), blocks, links, max_parallel: DEFAULT_MAX_PARALLEL, schedule: None, folder: None }
    }

    fn out(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn ids(starts: &[Start]) -> Vec<&str> {
        starts.iter().map(|start| start.block.as_str()).collect()
    }

    fn tests_ran(ok: bool) -> Map<String, Value> {
        out(json!({ "ok": ok, "code": if ok { 0 } else { 1 }, "output": if ok { "all pass" } else { "1 failed" } }))
    }

    #[test]
    fn a_workflow_works_in_its_folder_then_its_blocks_folders() {
        let blocks = vec![script("tests", "cargo test"), agent("judge", "j", &[("ok", FieldKind::YesNo)])];
        let mut workflow = flow(blocks, Vec::new());
        assert_eq!(workflow.folders(), vec!["~/p".to_string()], "two blocks in one folder: it once");
        workflow.folder = Some("~/web".into());
        assert_eq!(workflow.folders(), vec!["~/web".to_string(), "~/p".to_string()]);
        assert_eq!(flow(Vec::new(), Vec::new()).folders(), Vec::<String>::new(), "no block, no folder: no project");
    }

    #[test]
    fn a_chain_runs_in_order_and_fills_the_texts() {
        let blocks = vec![
            script("tests", "cargo test $KINDRIC_INPUT"),
            agent("judge", "Tests said: {{tests.output}} (ok {{tests.ok}}) for {{input}}", &[("verdict", FieldKind::Text)]),
            script("after", "echo"),
        ];
        let mut run = Run::new(flow(blocks, vec![link("tests", "judge"), link("judge", "after")]), "-p core").unwrap();
        let first = run.next_starts();
        let environment = vec![("KINDRIC_INPUT".to_string(), "-p core".to_string())];
        let kind = Kind::Script { command: "cargo test $KINDRIC_INPUT".into(), directory: "~/p".into() };
        assert_eq!(first, vec![Start { block: "tests".into(), kind, environment }]);
        assert!(run.next_starts().is_empty(), "judge waits for tests");
        run.finished("tests", Ok(tests_ran(true))).unwrap();
        let second = run.next_starts();
        let Kind::Agent { prompt, .. } = &second[0].kind else { panic!("an agent") };
        assert_eq!(prompt, "Tests said: all pass (ok true) for -p core");
        assert_eq!(run.state(), State::Working);
        run.finished("judge", Ok(out(json!({ "verdict": "good" })))).unwrap();
        let after = run.next_starts();
        assert!(after[0].environment.contains(&("KINDRIC_JUDGE_VERDICT".to_string(), "good".to_string())));
        assert!(after[0].environment.contains(&("KINDRIC_TESTS_OK".to_string(), "true".to_string())));
        run.finished("after", Ok(tests_ran(true))).unwrap();
        assert_eq!(run.state(), State::Over);
    }

    #[test]
    fn branches_run_together_but_sessions_are_capped() {
        let blocks = vec![
            script("start", "true"),
            agent("text", "t", &[("ok", FieldKind::YesNo)]),
            agent("quality", "q", &[("ok", FieldKind::YesNo)]),
            script("tests", "cargo test"),
        ];
        let mut workflow = flow(blocks, vec![link("start", "text"), link("start", "quality"), link("start", "tests")]);
        workflow.max_parallel = 1;
        let mut run = Run::new(workflow, "").unwrap();
        run.next_starts();
        run.finished("start", Ok(tests_ran(true))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["text", "tests"], "one session at a time, tools are not capped");
        run.finished("text", Ok(out(json!({ "ok": true })))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["quality"]);
    }

    #[test]
    fn a_false_condition_skips_what_follows_it() {
        let blocks = vec![script("tests", "t"), agent("fix", "f", &[("done", FieldKind::YesNo)]), agent("ship", "s", &[("done", FieldKind::YesNo)]), script("after_ship", "a")];
        let links = vec![when("tests", "fix", "ok", Op::Is, "false"), when("tests", "ship", "ok", Op::Is, "true"), link("ship", "after_ship")];
        let mut run = Run::new(flow(blocks, links), "").unwrap();
        run.next_starts();
        run.finished("tests", Ok(tests_ran(false))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["fix"]);
        assert_eq!(run.block("ship").unwrap().status, Status::Skipped);
        assert_eq!(run.block("after_ship").unwrap().status, Status::Skipped);
        run.finished("fix", Ok(out(json!({ "done": true })))).unwrap();
        assert_eq!(run.state(), State::Over);
    }

    #[test]
    fn a_join_waits_for_every_link_that_can_still_come() {
        let blocks = vec![script("a", "a"), script("b", "b"), script("c", "c"), agent("sum", "{{a.output}} {{b.output}}", &[("s", FieldKind::Text)])];
        let links = vec![link("a", "b"), link("a", "c"), link("b", "sum"), when("c", "sum", "ok", Op::Is, "true")];
        let mut run = Run::new(flow(blocks, links), "").unwrap();
        run.next_starts();
        run.finished("a", Ok(tests_ran(true))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["b", "c"]);
        run.finished("b", Ok(tests_ran(true))).unwrap();
        assert!(run.next_starts().is_empty(), "c may still carry something");
        run.finished("c", Ok(tests_ran(false))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["sum"], "c's link is skipped, b's carried");
    }

    #[test]
    fn a_loop_runs_its_target_again_in_the_same_pass() {
        let blocks = vec![
            agent("fix", "Fix it. Last tests: {{tests.output}}", &[("done", FieldKind::YesNo)]),
            script("tests", "cargo test"),
            agent("judge", "j", &[("verdict", FieldKind::Text)]),
        ];
        let links = vec![link("fix", "tests"), when("tests", "fix", "ok", Op::Is, "false"), when("tests", "judge", "ok", Op::Is, "true")];
        let mut run = Run::new(flow(blocks, links), "").unwrap();
        for pass in 0..3 {
            let fix = run.next_starts();
            assert_eq!(ids(&fix), vec!["fix"]);
            let Kind::Agent { prompt, .. } = &fix[0].kind else { panic!("an agent") };
            assert_eq!(prompt.ends_with("1 failed"), pass > 0, "a loop reads the last output of the block after it");
            run.finished("fix", Ok(out(json!({ "done": true })))).unwrap();
            assert_eq!(ids(&run.next_starts()), vec!["tests"]);
            run.finished("tests", Ok(tests_ran(pass == 2))).unwrap();
        }
        assert_eq!(ids(&run.next_starts()), vec!["judge"]);
        assert_eq!(run.block("fix").unwrap().runs, 3);
        run.finished("judge", Ok(out(json!({ "verdict": "ok" })))).unwrap();
        assert_eq!(run.state(), State::Over);
    }

    #[test]
    fn a_loop_ends_when_its_block_ran_its_max_and_the_pass_goes_on_without_it() {
        let mut fix = agent("fix", "f", &[("done", FieldKind::YesNo)]);
        fix.max_runs = 2;
        let blocks = vec![script("tests", "t"), fix, script("docs", "d")];
        let links = vec![when("tests", "fix", "ok", Op::Is, "false"), link("fix", "tests"), when("tests", "docs", "ok", Op::Is, "true")];
        let mut run = Run::new(flow(blocks, links), "").unwrap();
        for _ in 0..2 {
            assert_eq!(ids(&run.next_starts()), vec!["tests"]);
            run.finished("tests", Ok(tests_ran(false))).unwrap();
            assert_eq!(ids(&run.next_starts()), vec!["fix"]);
            run.finished("fix", Ok(out(json!({ "done": true })))).unwrap();
        }
        assert_eq!(ids(&run.next_starts()), vec!["tests"]);
        run.finished("tests", Ok(tests_ran(false))).unwrap();
        assert!(run.next_starts().is_empty(), "fix may not run a third time");
        assert!(matches!(&run.block("fix").unwrap().status, Status::Failed { reason } if reason.contains("ran 2 times")));
        assert_eq!(run.block("docs").unwrap().status, Status::Skipped, "the tests never passed");
        assert_eq!(run.state(), State::Over, "nothing waits for the user");
    }

    #[test]
    fn a_block_still_running_when_a_loop_comes_back_has_its_result_dropped() {
        let blocks = vec![script("start", "s"), script("tests", "t"), agent("docs", "d", &[("done", FieldKind::YesNo)])];
        let links = vec![link("start", "tests"), link("start", "docs"), when("tests", "start", "ok", Op::Is, "false")];
        let mut run = Run::new(flow(blocks, links), "").unwrap();
        run.next_starts();
        run.finished("start", Ok(tests_ran(true))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["tests", "docs"]);
        run.finished("tests", Ok(tests_ran(false))).unwrap();
        assert!(run.block("docs").unwrap().stale);
        assert_eq!(ids(&run.next_starts()), vec!["start"]);
        run.finished("docs", Ok(out(json!({ "done": true })))).unwrap();
        assert_eq!(run.block("docs").unwrap().status, Status::Pending);
        assert_eq!(run.block("docs").unwrap().output, None, "the dropped result is not kept");
    }

    #[test]
    fn a_block_that_could_not_run_runs_again_then_fails_and_the_rest_goes_on() {
        let mut a = script("a", "a");
        a.max_runs = 2;
        let blocks = vec![a, script("b", "b"), agent("join", "{{b.output}}", &[("s", FieldKind::Text)]), script("after_b", "c")];
        let links = vec![link("a", "join"), link("b", "join"), link("b", "after_b")];
        let mut run = Run::new(flow(blocks.clone(), links.clone()), "").unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["a", "b"]);
        run.finished("a", Err("no such folder".into())).unwrap();
        run.finished("b", Ok(tests_ran(true))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["a", "after_b"], "a runs again on its own; the join waits for it");
        assert_eq!(run.block("a").unwrap().runs, 2);
        run.finished("a", Ok(tests_ran(true))).unwrap();
        assert_eq!(ids(&run.next_starts()), vec!["join"]);

        let mut failed = Run::new(flow(blocks, links), "").unwrap();
        failed.next_starts();
        failed.finished("a", Err("no such folder".into())).unwrap();
        failed.finished("b", Ok(tests_ran(true))).unwrap();
        failed.next_starts();
        failed.finished("a", Err("no such folder".into())).unwrap();
        assert_eq!(failed.block("a").unwrap().status, Status::Failed { reason: "no such folder (tried 2 times)".into() });
        assert_eq!(ids(&failed.next_starts()), vec!["join"], "b's link still carries");
        assert_eq!(failed.state(), State::Working);
    }

    #[test]
    fn a_schedule_is_due_at_first_then_every_so_many_minutes_and_not_too_often() {
        let every = Schedule::Every { every_minutes: 15, input: "nightly".into() };
        assert!(every.due(None, 1_000), "never started: now");
        assert!(!every.due(Some(1_000), 1_000 + 14 * 60_000));
        assert!(every.due(Some(1_000), 1_000 + 15 * 60_000));
        let mut workflow = flow(vec![script("a", "a")], vec![]);
        workflow.schedule = Some(Schedule::Every { every_minutes: 1, input: String::new() });
        assert_eq!(problems(&workflow), vec!["A workflow started on its own waits at least 5 minutes between two passes."]);
        let text = r#"{ "name": "n", "blocks": [ { "id": "a", "kind": { "type": "page", "url": "https://x" } } ], "schedule": { "every_minutes": 60 } }"#;
        let read: Workflow = serde_json::from_str(text).unwrap();
        assert_eq!(read.schedule, Some(Schedule::Every { every_minutes: 60, input: String::new() }));
        assert!(!serde_json::to_string(&flow(vec![script("a", "a")], vec![])).unwrap().contains("schedule"), "none: not written");
    }

    #[test]
    fn an_event_starts_a_workflow_of_a_project_and_never_by_the_clock() {
        let text = r#"{ "name": "n", "blocks": [ { "id": "a", "kind": { "type": "page", "url": "https://x" } } ], "schedule": { "on": "pr_opened" } }"#;
        let mut read: Workflow = serde_json::from_str(text).unwrap();
        let schedule = read.schedule.clone().unwrap();
        assert_eq!(schedule, Schedule::On { on: Event::PrOpened });
        assert_eq!(schedule.event(), Some(Event::PrOpened));
        assert!(!schedule.due(None, 1_000), "an event is never due by the clock");
        assert_eq!(serde_json::to_value(&schedule).unwrap(), json!({ "on": "pr_opened" }));
        assert_eq!(problems(&read), vec!["A workflow started by an event needs a project: give it a folder, or a block that works in one."]);
        read.folder = Some("~/web".into());
        assert_eq!(problems(&read), Vec::<String>::new());
        let wrong = r#"{ "name": "n", "blocks": [], "schedule": { "on": "tuesday" } }"#;
        let error = serde_json::from_str::<Workflow>(wrong).unwrap_err().to_string();
        assert!(error.contains("{ \"on\": \"session_done\" }"), "the error says what a schedule looks like: {error}");
    }

    #[test]
    fn a_stopped_pass_starts_nothing_more() {
        let mut run = Run::new(flow(vec![script("a", "a"), script("b", "b")], vec![link("a", "b")]), "").unwrap();
        run.next_starts();
        assert_eq!(run.stop(), vec!["a"]);
        assert_eq!(run.state(), State::Over);
        assert!(run.finished("a", Ok(tests_ran(true))).is_err(), "a stopped block takes no result");
        assert!(run.next_starts().is_empty());
    }

    #[test]
    fn a_script_reads_other_blocks_only_from_its_environment() {
        let problems = Run::new(flow(vec![script("a", "a"), script("b", "echo {{a.output}} {{input}}")], vec![link("a", "b")]), "").unwrap_err();
        assert_eq!(
            problems,
            vec!["Block « b »: a script reads the other blocks from its environment, not through `{{…}}`: write $KINDRIC_A_OUTPUT, $KINDRIC_INPUT instead."]
        );
    }

    #[test]
    fn a_block_reads_only_blocks_that_lead_to_it() {
        let blocks = vec![script("a", "a"), agent("b", "{{c.output}} {{b.s}} {{zz.x}}", &[("s", FieldKind::Text)]), script("c", "c")];
        let problems = Run::new(flow(blocks, vec![link("a", "b"), link("a", "c")]), "").unwrap_err();
        assert_eq!(
            problems,
            vec![
                "Block « b »: `{{c.output}}` reads « c », which no link leads from to « b ».",
                "Block « b »: `{{zz.x}}` names no block's field (write `{{block.field}}` or `{{input}}`).",
            ]
        );
    }

    #[test]
    fn values_put_in_a_url_stay_one_value() {
        let page = Block { id: "page".into(), title: String::new(), kind: Kind::Page { url: "https://x.org/?q={{input}}".into() }, max_runs: 1, position: None };
        let mut run = Run::new(flow(vec![page], vec![]), "a&b=c d/é").unwrap();
        assert_eq!(run.next_starts()[0].kind, Kind::Page { url: "https://x.org/?q=a%26b%3Dc%20d%2F%C3%A9".into() });
    }

    #[test]
    fn an_output_other_than_declared_is_refused_and_changes_nothing() {
        let mut run = Run::new(flow(vec![agent("a", "a", &[("ok", FieldKind::YesNo), ("why", FieldKind::Text)])], vec![]), "").unwrap();
        run.next_starts();
        let refused = run.finished("a", Ok(out(json!({ "ok": "yes" })))).unwrap_err();
        assert_eq!(refused, "The output is not the one declared: `ok` must be true or false, `why` is missing.");
        assert_eq!(run.block("a").unwrap().status, Status::Running);
        run.finished("a", Ok(out(json!({ "ok": true, "why": "fine", "extra": 1 })))).unwrap();
        assert_eq!(run.block("a").unwrap().output, Some(out(json!({ "ok": true, "why": "fine" }))));
        assert!(run.finished("a", Ok(out(json!({})))).is_err(), "not running any more");
    }

    #[test]
    fn conditions_read_yes_no_numbers_and_texts() {
        let output = out(json!({ "ok": false, "code": 2, "output": "Error: Timeout" }));
        let test = |field: &str, op: Op, value: &str| holds(&Condition { field: field.into(), op, value: value.into() }, &output);
        assert!(test("ok", Op::Is, "false"));
        assert!(test("code", Op::Is, "2.0"));
        assert!(test("code", Op::IsNot, "0"));
        assert!(test("output", Op::Contains, "timeout"));
        assert!(!test("output", Op::Is, "error"));
        assert!(test("output", Op::Is, " error: TIMEOUT "), "a text is the same whatever its case");
    }

    #[test]
    fn mistakes_are_told_one_sentence_each() {
        let blocks = vec![script("a", "echo {{b.nothing}} {{input}}"), script("a", "x"), agent("c", "", &[])];
        let links = vec![link("a", "zz"), when("a", "c", "ok", Op::Contains, "x"), when("a", "c", "code", Op::Is, "two")];
        let problems = Run::new(flow(blocks, links), "").unwrap_err();
        assert_eq!(
            problems,
            vec![
                "Two blocks are named « a ».",
                "Block « c » has no task.",
                "Block « c » declares no output: say what the agent gives back.",
                "Block « a »: a script reads the other blocks from its environment, not through `{{…}}`: write $KINDRIC_B_NOTHING, $KINDRIC_INPUT instead.",
                "A link goes to « zz », which is no block.",
                "The link from « a » to « c »: « contains » only tests a text.",
                "Two links go from « a » to « c ».",
                "The link from « a » to « c »: « code » is a number, « two » is not.",
            ]
        );
    }

    #[test]
    fn a_block_only_a_loop_leads_to_cannot_be_reached() {
        let looped = flow(vec![script("a", "a"), script("b", "b"), script("c", "c")], vec![link("b", "c"), link("c", "b")]);
        assert_eq!(Run::new(looped, "").unwrap_err(), vec!["Block « b » cannot be reached from a block that starts."]);
        let unclosed = Run::new(flow(vec![script("a", "echo {{input")], vec![]), "").unwrap_err();
        assert_eq!(unclosed, vec!["Block « a »: `{{` without `}}` in « echo {{input »."]);
    }

    #[test]
    fn a_workflow_reads_from_json_with_its_defaults() {
        let text = r#"{ "name": "review", "blocks": [
            { "id": "tests", "kind": { "type": "script", "command": "cargo test", "directory": "~/p" } },
            { "id": "judge", "kind": { "type": "agent", "directory": "~/p", "prompt": "judge {{tests.output}}",
              "output": [ { "name": "verdict", "kind": "text" } ] } } ],
          "links": [ { "from": "tests", "to": "judge", "condition": { "field": "ok", "op": "is", "value": "true" } } ] }"#;
        let workflow: Workflow = serde_json::from_str(text).unwrap();
        assert_eq!(workflow.max_parallel, DEFAULT_MAX_PARALLEL);
        assert_eq!(workflow.blocks[0].max_runs, DEFAULT_MAX_RUNS);
        let run = Run::new(workflow, "").unwrap();
        let saved: Run = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        assert_eq!(saved, run);
    }
}
