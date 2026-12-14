//! What a run does next. The engine keeps no state of its own: it replays the run's steps in the
//! order they happened and says which nodes start now. The service starts them, records their
//! ends, and asks again; after a restart it asks the same question of the same steps.
//!
//! The rules:
//! - A node starts once every forward edge that leads to it has fired or can no longer fire, and
//!   at least one has fired. Start starts first.
//! - A condition fires the edge of its answer; a node that only the other edge leads to is
//!   skipped, and so are the nodes only it leads to.
//! - An edge back to an earlier node starts a new pass of it, and of what follows it.
//! - An agent that says what it lacks does not fire its edges: the node before it that gives
//!   what it lacks is asked again in its own session (or, when no node names it, the closest
//!   agent before it), then the agent starts again with the answer. With no agent before it, it
//!   starts again and is told to do without.
//! - Nothing fails: a run ends when nothing runs and nothing can start, or when it is stopped.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::blueprint::{Blueprint, Branch, Kind, Op, Test};
use crate::graph::{Graph, backward_reach, forward_reach};
use crate::runs::{Missing, Purpose, Run, Step, StepState};

/// A node to start now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub node: String,
    pub pass: u32,
    pub purpose: Purpose,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub launch: Vec<Launch>,
    /// Nothing runs and nothing can start: the run is over.
    pub finished: bool,
}

/// How a step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Gave(BTreeMap<String, String>),
    /// A condition's answer.
    Took(Branch),
    Lacked(Missing),
}

/// Whether `test` holds for these field values. A field with no value is empty.
pub fn holds(test: &Test, fields: &BTreeMap<String, String>) -> bool {
    let value = fields.get(&test.field).map_or("", String::as_str);
    match test.op {
        Op::Equals => value.trim() == test.value.trim(),
        Op::NotEquals => value.trim() != test.value.trim(),
        Op::Contains => value.contains(&test.value),
        Op::Empty => value.trim().is_empty(),
        Op::NotEmpty => !value.trim().is_empty(),
    }
}

/// The value of each field given so far; a later value replaces an earlier one.
pub fn fields(run: &Run) -> BTreeMap<String, String> {
    Replay::new(run).fields
}

/// The nodes that ran in a pass an edge back ended and have not started in the pass going: they are
/// to come again. In the order of the blueprint.
pub fn to_come_again(run: &Run) -> Vec<String> {
    let replay = Replay::new(run);
    run.blueprint
        .nodes
        .iter()
        .filter(|node| !replay.started.contains(node.id.as_str()) && run.steps.iter().any(|step| step.node == node.id))
        .map(|node| node.id.clone())
        .collect()
}

/// The nodes of the current pass that a condition's answer left out: they will not run unless an
/// edge back starts a new pass before them. In the order of the blueprint.
pub fn skipped(run: &Run) -> Vec<String> {
    let replay = Replay::new(run);
    run.blueprint
        .nodes
        .iter()
        .filter(|node| replay.skipped.contains(node.id.as_str()))
        .map(|node| node.id.clone())
        .collect()
}

/// What starts now.
pub fn plan(run: &Run) -> Plan {
    if !run.is_going() {
        return Plan {
            launch: Vec::new(),
            finished: false,
        };
    }
    Replay::new(run).plan()
}

/// Records that `launch` started; gives the index of its step.
pub fn begin(run: &mut Run, launch: &Launch, now: i64, account: Option<String>) -> usize {
    let seq = run.next_seq();
    run.steps.push(Step {
        node: launch.node.clone(),
        pass: launch.pass,
        started: now,
        seq,
        state: StepState::Running,
        gives: BTreeMap::new(),
        session: None,
        account,
        purpose: launch.purpose.clone(),
        branch: None,
        missing: None,
    });
    run.steps.len() - 1
}

/// Records how the step at `index` ended.
pub fn finish(run: &mut Run, index: usize, now: i64, outcome: Outcome) {
    let seq = run.next_seq();
    let Some(step) = run.steps.get_mut(index) else {
        return;
    };
    step.state = StepState::Done { at: now, seq };
    match outcome {
        Outcome::Gave(gives) => step.gives = gives,
        Outcome::Took(branch) => step.branch = Some(branch),
        Outcome::Lacked(missing) => step.missing = Some(missing),
    }
}

struct Replay<'a> {
    blueprint: &'a Blueprint,
    graph: Graph<'a>,
    steps: &'a [Step],
    fields: BTreeMap<String, String>,
    /// Forward edges resolved in the current pass: fired, or can no longer fire.
    fired: HashMap<usize, bool>,
    /// Nodes started in the current pass, or skipped.
    started: HashSet<&'a str>,
    /// Nodes skipped in the current pass.
    skipped: HashSet<&'a str>,
    /// Nodes an edge back has sent the run to again.
    again: Vec<&'a str>,
    /// Nodes asked for what a node further on lacks: (node, asker, ask).
    answers: Vec<(&'a str, &'a str, &'a str)>,
    /// Nodes to start again after they lacked something: (node, ask, answered by).
    retries: Vec<(&'a str, &'a str, Option<&'a str>)>,
    running: HashMap<&'a str, usize>,
    /// The order number of each node's last end.
    last_end: HashMap<&'a str, u64>,
    /// When an edge back last sent the run to each node again: a step started before then ended
    /// in a pass that is over, and its edges do not fire.
    reset: HashMap<&'a str, u64>,
}

impl<'a> Replay<'a> {
    fn new(run: &'a Run) -> Self {
        let mut replay = Self {
            blueprint: &run.blueprint,
            graph: Graph::new(&run.blueprint),
            steps: &run.steps,
            fields: BTreeMap::new(),
            fired: HashMap::new(),
            started: HashSet::new(),
            skipped: HashSet::new(),
            again: Vec::new(),
            answers: Vec::new(),
            retries: Vec::new(),
            running: HashMap::new(),
            last_end: HashMap::new(),
            reset: HashMap::new(),
        };
        // (order number, step, true for its end); a start comes before an end of the same number.
        let mut events: Vec<(u64, usize, bool)> = Vec::new();
        for (index, step) in run.steps.iter().enumerate() {
            events.push((step.seq, index, false));
            if let StepState::Done { seq, .. } = step.state {
                events.push((seq, index, true));
            }
        }
        events.sort_unstable();
        for (seq, index, end) in events {
            if end {
                replay.end(index, seq);
            } else {
                replay.start(index);
            }
        }
        replay
    }

    fn start(&mut self, index: usize) {
        let step = &self.steps[index];
        let node = step.node.as_str();
        *self.running.entry(node).or_default() += 1;
        match &step.purpose {
            Purpose::Flow => {
                self.started.insert(node);
                self.again.retain(|other| *other != node);
            }
            Purpose::Answer { asker, .. } => {
                if let Some(at) = self
                    .answers
                    .iter()
                    .position(|(to, from, _)| *to == node && from == asker)
                {
                    self.answers.remove(at);
                }
            }
            Purpose::Again { .. } => {
                if let Some(at) = self.retries.iter().position(|(to, _, _)| *to == node) {
                    self.retries.remove(at);
                }
            }
        }
    }

    fn end(&mut self, index: usize, seq: u64) {
        let step = &self.steps[index];
        let node = step.node.as_str();
        if let Some(count) = self.running.get_mut(node) {
            *count = count.saturating_sub(1);
        }
        self.last_end.insert(node, seq);
        self.fields.extend(
            step.gives
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        if let Purpose::Answer { asker, ask } = &step.purpose {
            // What it answered goes back to the asker; a lack of its own is not asked further.
            if let Some(asker) = self.blueprint.node(asker) {
                self.retries
                    .push((asker.id.as_str(), ask.as_str(), Some(node)));
            }
            return;
        }
        if self.reset.get(node).is_some_and(|reset| step.seq < *reset) {
            return;
        }
        // Told to do without, it goes on even if it still lacks something.
        let did_without = matches!(
            step.purpose,
            Purpose::Again {
                answered_by: None,
                ..
            }
        );
        if let Some(missing) = step.missing.as_ref().filter(|_| !did_without) {
            match self.giver(node, &missing.fields) {
                Some(giver) => self.answers.push((giver, node, missing.ask.as_str())),
                None => self.retries.push((node, missing.ask.as_str(), None)),
            }
            return;
        }
        self.fire(node, step.branch, seq);
    }

    /// The node before `asker` to ask for `wanted`: the last to end of those that give one of
    /// these fields, else the last agent to end before it.
    fn giver(&self, asker: &str, wanted: &[String]) -> Option<&'a str> {
        let before = backward_reach(&self.graph, self.id(asker)?);
        let latest = |pick: &dyn Fn(&crate::blueprint::Node) -> bool| {
            self.blueprint
                .nodes
                .iter()
                .filter(|node| node.id != asker && before.contains(node.id.as_str()) && pick(node))
                .filter_map(|node| Some((self.last_end.get(node.id.as_str())?, node.id.as_str())))
                .max()
                .map(|(_, id)| id)
        };
        latest(&|node| node.gives().iter().any(|field| wanted.contains(field)))
            .or_else(|| latest(&|node| matches!(node.kind, Kind::Agent { .. })))
    }

    /// The node's id with the blueprint's lifetime.
    fn id(&self, node: &str) -> Option<&'a str> {
        self.blueprint.node(node).map(|node| node.id.as_str())
    }

    fn fire(&mut self, node: &str, branch: Option<Branch>, seq: u64) {
        let edges: Vec<(usize, &'a str, bool)> = self
            .blueprint
            .edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| edge.from == node)
            .map(|(index, edge)| {
                (
                    index,
                    edge.to.as_str(),
                    edge.branch.is_none() || edge.branch == branch,
                )
            })
            .collect();
        // Forward edges first: a new pass sent by an edge back clears what they resolved.
        let (back, forward): (Vec<_>, Vec<_>) = edges
            .into_iter()
            .partition(|(index, _, _)| self.graph.back_edges.contains(index));
        for (index, to, takes) in forward {
            self.fired.insert(index, takes);
            if !takes {
                self.skip_if_dead(to);
            }
        }
        for (_, to, takes) in back {
            if takes {
                self.restart(to, seq);
            }
        }
    }

    /// The forward edges that lead to `node`: (index, resolved as fired or not).
    fn incoming(&self, node: &str) -> Vec<(usize, Option<bool>)> {
        self.blueprint
            .edges
            .iter()
            .enumerate()
            .filter(|(index, edge)| edge.to == node && !self.graph.back_edges.contains(index))
            .map(|(index, _)| (index, self.fired.get(&index).copied()))
            .collect()
    }

    /// A node none of whose edges can fire any more is skipped, and so are the nodes after it
    /// that are left with no edge that can fire.
    fn skip_if_dead(&mut self, node: &'a str) {
        let incoming = self.incoming(node);
        let dead = !incoming.is_empty() && incoming.iter().all(|(_, fired)| *fired == Some(false));
        if !dead || self.started.contains(node) {
            return;
        }
        self.started.insert(node);
        self.skipped.insert(node);
        let outgoing: Vec<(usize, &'a str)> = self
            .blueprint
            .edges
            .iter()
            .enumerate()
            .filter(|(index, edge)| edge.from == node && !self.graph.back_edges.contains(index))
            .map(|(index, edge)| (index, edge.to.as_str()))
            .collect();
        for (index, to) in outgoing {
            self.fired.insert(index, false);
            self.skip_if_dead(to);
        }
    }

    /// A new pass from `node`: it and every node after it run again.
    fn restart(&mut self, node: &'a str, seq: u64) {
        let after = forward_reach(&self.graph, node);
        for again in &after {
            self.reset.insert(again, seq);
        }
        let blueprint = self.blueprint;
        for (index, edge) in blueprint.edges.iter().enumerate() {
            if after.contains(edge.from.as_str()) {
                self.fired.remove(&index);
            }
        }
        self.started.retain(|started| !after.contains(started));
        self.skipped.retain(|skipped| !after.contains(skipped));
        if !self.again.contains(&node) {
            self.again.push(node);
        }
    }

    fn plan(&self) -> Plan {
        let mut launch: Vec<Launch> = Vec::new();
        let busy = |node: &str| self.running.get(node).is_some_and(|count| *count > 0);
        let add = |node: &str, purpose: Purpose, launch: &mut Vec<Launch>| {
            if busy(node) || launch.iter().any(|other| other.node == node) {
                return;
            }
            let pass = self.steps.iter().filter(|step| step.node == node).count() as u32 + 1;
            launch.push(Launch {
                node: node.to_owned(),
                pass,
                purpose,
            });
        };
        if let Some(start) = self.blueprint.start().filter(|_| self.steps.is_empty()) {
            add(&start.id, Purpose::Flow, &mut launch);
        }
        for (node, asker, ask) in &self.answers {
            add(
                node,
                Purpose::Answer {
                    asker: (*asker).to_owned(),
                    ask: (*ask).to_owned(),
                },
                &mut launch,
            );
        }
        for (node, ask, answered_by) in &self.retries {
            add(
                node,
                Purpose::Again {
                    ask: (*ask).to_owned(),
                    answered_by: answered_by.map(str::to_owned),
                },
                &mut launch,
            );
        }
        for node in &self.again {
            add(node, Purpose::Flow, &mut launch);
        }
        for node in self.blueprint.nodes.iter().map(|node| node.id.as_str()) {
            if self.started.contains(node) {
                continue;
            }
            let incoming = self.incoming(node);
            let ready = !incoming.is_empty()
                && incoming.iter().all(|(_, fired)| fired.is_some())
                && incoming.iter().any(|(_, fired)| *fired == Some(true));
            if ready {
                add(node, Purpose::Flow, &mut launch);
            }
        }
        let running = self.running.values().any(|count| *count > 0);
        Plan {
            finished: launch.is_empty() && !running,
            launch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Agent, Edge, Field, Need, Node};
    use crate::runs::{End, Ended, StartedBy};

    fn node(id: &str, kind: Kind) -> Node {
        Node {
            id: id.into(),
            title: id.into(),
            kind,
            needs: Vec::new(),
            x: 0.0,
            y: 0.0,
        }
    }

    fn agent(id: &str, gives: &[&str]) -> Node {
        node(
            id,
            Kind::Agent {
                agent: Agent::ClaudeCode,
                account: None,
                prompt: "do it".into(),
                gives: gives
                    .iter()
                    .map(|name| Field {
                        name: (*name).into(),
                        description: String::new(),
                    })
                    .collect(),
            },
        )
    }

    fn command(id: &str) -> Node {
        node(
            id,
            Kind::Command {
                command: "true".into(),
            },
        )
    }

    fn condition(id: &str, field: &str) -> Node {
        let mut node = node(
            id,
            Kind::Condition {
                test: Test {
                    field: field.into(),
                    op: Op::Equals,
                    value: "0".into(),
                },
            },
        );
        node.needs.push(Need {
            name: field.into(),
            optional: false,
        });
        node
    }

    fn start() -> Node {
        node(
            "start",
            Kind::Start {
                inputs: Vec::new(),
                schedules: Vec::new(),
                events: Vec::new(),
            },
        )
    }

    fn edge(from: &str, to: &str) -> Edge {
        Edge {
            from: from.into(),
            to: to.into(),
            branch: None,
        }
    }

    fn branch(from: &str, to: &str, branch: Branch) -> Edge {
        Edge {
            from: from.into(),
            to: to.into(),
            branch: Some(branch),
        }
    }

    fn run_of(nodes: Vec<Node>, edges: Vec<Edge>) -> Run {
        Run {
            id: "r".into(),
            blueprint: Blueprint {
                id: "b".into(),
                name: "B".into(),
                description: String::new(),
                nodes,
                edges,
            },
            project: "/p".into(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: BTreeMap::new(),
            started: 0,
            ended: None,
            worktree: None,
            steps: Vec::new(),
        }
    }

    fn gave(pairs: &[(&str, &str)]) -> Outcome {
        Outcome::Gave(
            pairs
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        )
    }

    /// Runs to the end, starting each planned node in turn and ending it at once with what
    /// `outcome` says; gives « node#pass » for each step, with « ?asker » for an answer and « ! »
    /// for a start again.
    fn drive(run: &mut Run, mut outcome: impl FnMut(&Run, &Launch) -> Outcome) -> Vec<String> {
        let mut seen = Vec::new();
        for _ in 0..100 {
            let plan = plan(run);
            if plan.finished {
                return seen;
            }
            assert!(!plan.launch.is_empty(), "stuck after {seen:?}");
            for launch in &plan.launch {
                let index = begin(run, launch, 0, None);
                let mark = match &launch.purpose {
                    Purpose::Flow => String::new(),
                    Purpose::Answer { asker, .. } => format!("?{asker}"),
                    Purpose::Again { .. } => "!".into(),
                };
                seen.push(format!("{}#{}{mark}", launch.node, launch.pass));
                let result = outcome(run, launch);
                finish(run, index, 0, result);
            }
        }
        panic!("never ended: {seen:?}");
    }

    fn default_outcome(run: &Run, launch: &Launch) -> Outcome {
        match &run.blueprint.node(&launch.node).map(|node| &node.kind) {
            Some(Kind::Condition { test }) => Outcome::Took(if holds(test, &fields(run)) {
                Branch::Yes
            } else {
                Branch::No
            }),
            _ => gave(&[]),
        }
    }

    #[test]
    fn a_line_runs_in_order_then_ends() {
        let mut run = run_of(
            vec![start(), command("a"), command("b")],
            vec![edge("start", "a"), edge("a", "b")],
        );
        assert_eq!(
            drive(&mut run, default_outcome),
            vec!["start#1", "a#1", "b#1"]
        );
    }

    #[test]
    fn parallel_branches_start_together_and_join_once_both_ended() {
        let mut run = run_of(
            vec![start(), agent("a", &[]), agent("b", &[]), agent("sum", &[])],
            vec![
                edge("start", "a"),
                edge("start", "b"),
                edge("a", "sum"),
                edge("b", "sum"),
            ],
        );
        let first = plan(&run).launch[0].clone();
        let index = begin(&mut run, &first, 0, None);
        finish(&mut run, index, 0, gave(&[]));
        let both = plan(&run).launch;
        assert_eq!(
            both.iter()
                .map(|launch| launch.node.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        let a = begin(&mut run, &both[0], 0, None);
        let b = begin(&mut run, &both[1], 0, None);
        finish(&mut run, b, 0, gave(&[]));
        assert_eq!(
            plan(&run),
            Plan {
                launch: Vec::new(),
                finished: false
            },
            "sum waits for a"
        );
        finish(&mut run, a, 0, gave(&[]));
        assert_eq!(
            plan(&run)
                .launch
                .iter()
                .map(|launch| launch.node.as_str())
                .collect::<Vec<_>>(),
            vec!["sum"]
        );
    }

    #[test]
    fn the_branch_not_taken_is_skipped_and_the_join_still_runs() {
        let mut run = run_of(
            vec![
                start(),
                agent("x", &["x"]),
                condition("if", "x"),
                command("yes"),
                command("no"),
                command("after"),
            ],
            vec![
                edge("start", "x"),
                edge("x", "if"),
                branch("if", "yes", Branch::Yes),
                branch("if", "no", Branch::No),
                edge("yes", "after"),
                edge("no", "after"),
            ],
        );
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "x" {
                gave(&[("x", "0")])
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(seen, vec!["start#1", "x#1", "if#1", "yes#1", "after#1"]);
        assert_eq!(skipped(&run), vec!["no"]);
    }

    #[test]
    fn an_answer_with_no_edge_ends_its_branch() {
        let mut run = run_of(
            vec![
                start(),
                agent("x", &["x"]),
                condition("if", "x"),
                command("yes"),
            ],
            vec![
                edge("start", "x"),
                edge("x", "if"),
                branch("if", "yes", Branch::Yes),
            ],
        );
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "x" {
                gave(&[("x", "1")])
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(seen, vec!["start#1", "x#1", "if#1"]);
        assert!(plan(&run).finished);
    }

    #[test]
    fn an_edge_back_listed_first_does_not_close_the_way_forward() {
        let mut run = run_of(
            vec![
                start(),
                agent("fix", &[]),
                agent("tests", &["exit_code"]),
                condition("pass", "exit_code"),
                command("pr"),
            ],
            vec![
                edge("start", "fix"),
                edge("fix", "tests"),
                edge("tests", "pass"),
                branch("pass", "fix", Branch::No),
                branch("pass", "pr", Branch::Yes),
            ],
        );
        let mut tries = 0;
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "tests" {
                tries += 1;
                gave(&[("exit_code", if tries < 2 { "1" } else { "0" })])
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(
            seen,
            vec![
                "start#1", "fix#1", "tests#1", "pass#1", "fix#2", "tests#2", "pass#2", "pr#1"
            ]
        );
    }

    /// Fix, test, and back to the fix with the log until the tests pass.
    fn fix_until_green() -> Run {
        run_of(
            vec![
                start(),
                agent("issues", &["body"]),
                agent("fix", &["branch"]),
                agent("tests", &["exit_code"]),
                condition("pass", "exit_code"),
                command("pr"),
            ],
            vec![
                edge("start", "issues"),
                edge("issues", "fix"),
                edge("fix", "tests"),
                edge("tests", "pass"),
                branch("pass", "pr", Branch::Yes),
                branch("pass", "fix", Branch::No),
            ],
        )
    }

    #[test]
    fn an_edge_back_runs_the_loop_again_until_the_condition_lets_it_out() {
        let mut run = fix_until_green();
        let mut tries = 0;
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "tests" {
                tries += 1;
                gave(&[("exit_code", if tries < 3 { "1" } else { "0" })])
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(
            seen,
            vec![
                "start#1", "issues#1", "fix#1", "tests#1", "pass#1", "fix#2", "tests#2", "pass#2",
                "fix#3", "tests#3", "pass#3", "pr#1"
            ]
        );
        // « pr », left out by each « no », is not skipped once the last pass reaches it.
        assert!(skipped(&run).is_empty());
        assert!(to_come_again(&run).is_empty(), "the last pass reached every node again");
        // Cut while the second pass of « fix » runs: « tests » and « pass » ran in the first pass
        // only, and come again.
        let second = run.steps.iter().find(|step| step.node == "fix" && step.pass == 2).map(|step| step.seq).expect("fix#2");
        run.steps.retain(|step| step.seq <= second);
        for step in &mut run.steps {
            if step.seq == second {
                step.state = StepState::Running;
            }
        }
        assert_eq!(to_come_again(&run), vec!["tests", "pass"]);
    }

    #[test]
    fn a_lack_goes_back_to_the_node_that_gives_it_then_the_agent_starts_again() {
        let mut run = fix_until_green();
        let mut lacked = false;
        let seen = drive(&mut run, |run, launch| match launch.node.as_str() {
            "fix" if !lacked => {
                lacked = true;
                Outcome::Lacked(Missing {
                    fields: vec!["body".into()],
                    ask: "the stack trace".into(),
                })
            }
            "tests" => gave(&[("exit_code", "0")]),
            _ => default_outcome(run, launch),
        });
        assert_eq!(
            seen,
            vec![
                "start#1",
                "issues#1",
                "fix#1",
                "issues#2?fix",
                "fix#2!",
                "tests#1",
                "pass#1",
                "pr#1"
            ]
        );
        let again = run
            .steps
            .iter()
            .find(|step| step.node == "fix" && step.pass == 2)
            .expect("fix again");
        assert_eq!(
            again.purpose,
            Purpose::Again {
                ask: "the stack trace".into(),
                answered_by: Some("issues".into())
            }
        );
    }

    #[test]
    fn a_lack_no_field_names_goes_to_the_closest_agent_before() {
        let mut run = run_of(
            vec![start(), agent("a", &["x"]), command("c"), agent("b", &[])],
            vec![edge("start", "a"), edge("a", "c"), edge("c", "b")],
        );
        let mut lacked = false;
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "b" && !lacked {
                lacked = true;
                Outcome::Lacked(Missing {
                    fields: Vec::new(),
                    ask: "which file?".into(),
                })
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(seen, vec!["start#1", "a#1", "c#1", "b#1", "a#2?b", "b#2!"]);
    }

    #[test]
    fn with_no_agent_before_it_the_agent_starts_again_and_does_without() {
        let mut run = run_of(vec![start(), agent("a", &[])], vec![edge("start", "a")]);
        let mut lacked = false;
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "a" && !lacked {
                lacked = true;
                Outcome::Lacked(Missing {
                    fields: vec!["nobody".into()],
                    ask: "x".into(),
                })
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(seen, vec!["start#1", "a#1", "a#2!"]);
        assert_eq!(
            run.steps[2].purpose,
            Purpose::Again {
                ask: "x".into(),
                answered_by: None
            }
        );
    }

    #[test]
    fn the_replay_gives_the_same_plan_after_a_restart() {
        let mut run = fix_until_green();
        for _ in 0..4 {
            let plan = plan(&run);
            let index = begin(&mut run, &plan.launch[0], 0, None);
            finish(&mut run, index, 0, gave(&[("exit_code", "1")]));
        }
        let saved = serde_json::to_string(&run).expect("json");
        let restored: Run = serde_json::from_str(&saved).expect("reads");
        assert_eq!(plan(&restored), plan(&run));
        assert_eq!(plan(&run).launch[0].node, "pass");
    }

    #[test]
    fn a_step_of_a_pass_that_is_over_fires_nothing_and_runs_again() {
        // fix leads to tests and to lint; tests loops back to fix while lint still runs.
        let mut run = run_of(
            vec![
                start(),
                agent("fix", &[]),
                agent("tests", &["exit_code"]),
                condition("pass", "exit_code"),
                command("lint"),
                command("pr"),
            ],
            vec![
                edge("start", "fix"),
                edge("fix", "tests"),
                edge("fix", "lint"),
                edge("tests", "pass"),
                branch("pass", "fix", Branch::No),
                branch("pass", "pr", Branch::Yes),
                edge("lint", "pr"),
            ],
        );
        let step = |run: &mut Run, node: &str, outcome: Outcome| {
            let launch = plan(run)
                .launch
                .into_iter()
                .find(|launch| launch.node == node)
                .expect(node);
            let index = begin(run, &launch, 0, None);
            finish(run, index, 0, outcome);
        };
        step(&mut run, "start", gave(&[]));
        step(&mut run, "fix", gave(&[]));
        let lint = plan(&run)
            .launch
            .into_iter()
            .find(|launch| launch.node == "lint")
            .expect("lint");
        let lint = begin(&mut run, &lint, 0, None);
        step(&mut run, "tests", gave(&[("exit_code", "1")]));
        step(&mut run, "pass", Outcome::Took(Branch::No));
        finish(&mut run, lint, 0, gave(&[]));
        let names = |run: &Run| {
            plan(run)
                .launch
                .into_iter()
                .map(|launch| launch.node)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&run),
            vec!["fix"],
            "lint of the old pass does not let pr start"
        );
        step(&mut run, "fix", gave(&[]));
        assert_eq!(names(&run), vec!["tests", "lint"]);
    }

    #[test]
    fn told_to_do_without_it_goes_on_even_if_it_still_lacks() {
        let mut run = run_of(
            vec![start(), agent("a", &[]), command("b")],
            vec![edge("start", "a"), edge("a", "b")],
        );
        let seen = drive(&mut run, |run, launch| {
            if launch.node == "a" {
                Outcome::Lacked(Missing {
                    fields: Vec::new(),
                    ask: "x".into(),
                })
            } else {
                default_outcome(run, launch)
            }
        });
        assert_eq!(seen, vec!["start#1", "a#1", "a#2!", "b#1"]);
    }

    #[test]
    fn a_stopped_run_starts_nothing() {
        let mut run = fix_until_green();
        run.ended = Some(Ended {
            at: 1,
            end: End::Stopped,
        });
        assert_eq!(
            plan(&run),
            Plan {
                launch: Vec::new(),
                finished: false
            }
        );
    }

    #[test]
    fn tests_of_conditions() {
        let fields: BTreeMap<String, String> = [("code".to_owned(), " 0\n".to_owned())].into();
        let test = |op, value: &str| {
            holds(
                &Test {
                    field: "code".into(),
                    op,
                    value: value.into(),
                },
                &fields,
            )
        };
        assert!(test(Op::Equals, "0"));
        assert!(!test(Op::NotEquals, "0"));
        assert!(test(Op::Contains, "0"));
        assert!(test(Op::NotEmpty, ""));
        assert!(!test(Op::Empty, ""));
        assert!(holds(
            &Test {
                field: "none".into(),
                op: Op::Empty,
                value: String::new()
            },
            &fields
        ));
    }
}
