//! What is wrong with a blueprint before it runs: the shape of its graph, and above all whether
//! each node gets the fields it needs. A blueprint with problems can be saved, not launched.
//!
//! How a run moves (the engine follows the same rules): a node runs once every edge that leads
//! to it from before has either fired or can no longer fire, and at least one has fired. A
//! condition fires only one of its two edges; the nodes that only the other edge leads to are
//! skipped. An edge that goes back to an earlier node starts a new pass of that node.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::blueprint::{
    Blueprint, Branch, Kind, SECRET_PREFIX, is_valid_field_name, is_valid_id, placeholders,
};
use crate::graph::{Graph, backward_reach, forward_reach};

/// Past this many conditions, every combination of their answers is too many to go through.
pub const MAX_CONDITIONS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The node it is about, when it is about one.
    pub node: Option<String>,
    pub message: String,
}

impl Problem {
    fn at(node: &str, message: String) -> Self {
        Self {
            node: Some(node.to_owned()),
            message,
        }
    }

    fn whole(message: String) -> Self {
        Self {
            node: None,
            message,
        }
    }
}

/// Everything wrong with `blueprint`; empty when it can be launched.
pub fn check(blueprint: &Blueprint) -> Vec<Problem> {
    let mut problems = Vec::new();
    if !is_valid_id(&blueprint.id) {
        problems.push(Problem::whole(format!(
            "The id « {} » can only hold lowercase letters, digits, - and _.",
            blueprint.id
        )));
    }
    if blueprint.name.trim().is_empty() {
        problems.push(Problem::whole("The blueprint has no name.".into()));
    }
    let shape_is_sound = check_shape(blueprint, &mut problems);
    for node in &blueprint.nodes {
        check_node(node, &mut problems);
    }
    if shape_is_sound {
        let graph = Graph::new(blueprint);
        check_reach(blueprint, &graph, &mut problems);
        check_loops(blueprint, &graph, &mut problems);
        check_needs(blueprint, &graph, &mut problems);
    }
    problems
}

/// Ids, the start, the edges. False when the graph cannot be walked.
fn check_shape(blueprint: &Blueprint, problems: &mut Vec<Problem>) -> bool {
    let before = problems.len();
    let mut seen = HashSet::new();
    for node in &blueprint.nodes {
        if !is_valid_id(&node.id) {
            problems.push(Problem::at(
                &node.id,
                format!(
                    "The node id « {} » can only hold lowercase letters, digits, - and _.",
                    node.id
                ),
            ));
        }
        if !seen.insert(node.id.as_str()) {
            problems.push(Problem::at(
                &node.id,
                format!("Two nodes have the id « {} ».", node.id),
            ));
        }
    }
    match blueprint
        .nodes
        .iter()
        .filter(|node| node.is_start())
        .count()
    {
        0 => problems.push(Problem::whole("The blueprint has no Start node.".into())),
        1 => {}
        _ => problems.push(Problem::whole(
            "The blueprint has more than one Start node.".into(),
        )),
    }
    let mut edges = HashSet::new();
    for edge in &blueprint.edges {
        for end in [&edge.from, &edge.to] {
            if blueprint.node(end).is_none() {
                problems.push(Problem::whole(format!(
                    "An edge goes to « {end} », which is not a node."
                )));
            }
        }
        if edge.from == edge.to {
            problems.push(Problem::at(
                &edge.from,
                "An edge goes from this node back to itself.".into(),
            ));
        }
        if !edges.insert((edge.from.as_str(), edge.to.as_str(), edge.branch)) {
            problems.push(Problem::at(
                &edge.from,
                format!("The edge to « {} » is drawn twice.", edge.to),
            ));
        }
        if blueprint.node(&edge.to).is_some_and(|node| node.is_start()) {
            problems.push(Problem::at(
                &edge.to,
                "An edge goes to Start; a run only begins there.".into(),
            ));
        }
    }
    for node in &blueprint.nodes {
        let branches: Vec<Option<Branch>> = blueprint
            .edges_from(&node.id)
            .map(|edge| edge.branch)
            .collect();
        if node.is_condition() {
            // A branch with no edge ends there: nothing follows that answer.
            if branches.is_empty() {
                problems.push(Problem::at(
                    &node.id,
                    "A condition needs a « yes » or a « no » edge.".into(),
                ));
            }
            for branch in [Branch::Yes, Branch::No] {
                let count = branches
                    .iter()
                    .filter(|other| **other == Some(branch))
                    .count();
                if count > 1 {
                    let name = if branch == Branch::Yes { "yes" } else { "no" };
                    problems.push(Problem::at(
                        &node.id,
                        format!("A condition has one « {name} » edge at most."),
                    ));
                }
            }
            if branches.iter().any(Option::is_none) {
                problems.push(Problem::at(
                    &node.id,
                    "Every edge of a condition is « yes » or « no ».".into(),
                ));
            }
        } else if branches.iter().any(Option::is_some) {
            problems.push(Problem::at(
                &node.id,
                "Only a condition has « yes » and « no » edges.".into(),
            ));
        }
    }
    problems.len() == before
}

fn check_node(node: &crate::blueprint::Node, problems: &mut Vec<Problem>) {
    let mut given = HashSet::new();
    for name in node.gives() {
        if !is_valid_field_name(&name) {
            problems.push(Problem::at(&node.id, bad_field_name(&name)));
        }
        if !given.insert(name.clone()) {
            problems.push(Problem::at(
                &node.id,
                format!("The field « {name} » is given twice."),
            ));
        }
    }
    let mut needed = HashSet::new();
    for need in &node.needs {
        if !is_valid_field_name(&need.name) {
            problems.push(Problem::at(&node.id, bad_field_name(&need.name)));
        }
        if !needed.insert(need.name.as_str()) {
            problems.push(Problem::at(
                &node.id,
                format!("The field « {} » is needed twice.", need.name),
            ));
        }
    }
    let empty = match &node.kind {
        Kind::Start {
            inputs,
            schedules,
            events,
        } => {
            check_schedules(&node.id, inputs, schedules, problems);
            let names: Vec<&str> = inputs.iter().map(|input| input.name.as_str()).collect();
            for (index, listen) in events.iter().enumerate() {
                for message in crate::event::problems(index + 1, listen, &names) {
                    problems.push(Problem::at(&node.id, message));
                }
            }
            None
        }
        Kind::Agent { prompt, .. } => prompt
            .trim()
            .is_empty()
            .then_some("The agent has no prompt."),
        Kind::Api { url, .. } => url.trim().is_empty().then_some("The request has no URL."),
        Kind::Command { command } => command.trim().is_empty().then_some("The command is empty."),
        Kind::Condition { test } => {
            if !needed.contains(test.field.as_str()) {
                problems.push(Problem::at(
                    &node.id,
                    format!(
                        "The condition tests « {} », which it does not need.",
                        test.field
                    ),
                ));
            }
            None
        }
        Kind::Notify { heading, .. } => heading
            .trim()
            .is_empty()
            .then_some("The notification has no title."),
        Kind::Git {
            commit,
            push,
            pull_request,
        } => {
            if commit.is_none() && !push && pull_request.is_none() {
                Some("The Git node does nothing: choose commit, push or pull request.")
            } else if commit
                .as_ref()
                .is_some_and(|commit| commit.message.trim().is_empty())
            {
                Some("The commit has no message.")
            } else if pull_request
                .as_ref()
                .is_some_and(|pull_request| pull_request.title.trim().is_empty())
            {
                Some("The pull request has no title.")
            } else {
                None
            }
        }
    };
    if let Some(message) = empty {
        problems.push(Problem::at(&node.id, message.into()));
    }
    for text in node.templates() {
        for name in placeholders(text) {
            if let Some(secret) = name.strip_prefix(SECRET_PREFIX) {
                if matches!(node.kind, Kind::Agent { .. }) {
                    problems.push(Problem::at(
                        &node.id,
                        format!(
                            "An agent's prompt cannot hold the secret « {secret} »: it would stay in its thread. Give it to a request or a command instead."
                        ),
                    ));
                } else if matches!(node.kind, Kind::Git { .. }) {
                    problems.push(Problem::at(
                        &node.id,
                        format!(
                            "A commit or a pull request cannot hold the secret « {secret} »: it would be published."
                        ),
                    ));
                } else if !is_valid_id(secret) {
                    problems.push(Problem::at(
                        &node.id,
                        format!("« {secret} » is not a secret name."),
                    ));
                }
            } else if !needed.contains(name.as_str()) {
                problems.push(Problem::at(
                    &node.id,
                    format!("It uses {{{name}}} but does not need « {name} »."),
                ));
            }
        }
    }
}

fn check_schedules(
    node: &str,
    inputs: &[crate::blueprint::Field],
    schedules: &[crate::schedule::Schedule],
    problems: &mut Vec<Problem>,
) {
    for (index, schedule) in schedules.iter().enumerate() {
        let which = index + 1;
        for message in crate::schedule::problems(&schedule.when) {
            problems.push(Problem::at(node, format!("Schedule {which}: {message}")));
        }
        if schedule.project.trim().is_empty() {
            problems.push(Problem::at(
                node,
                format!("Schedule {which} has no project to run in."),
            ));
        }
        for input in inputs {
            if !schedule.values.contains_key(&input.name) {
                problems.push(Problem::at(
                    node,
                    format!("Schedule {which} gives no value for « {} ».", input.name),
                ));
            }
        }
        for name in schedule.values.keys() {
            if !inputs.iter().any(|input| &input.name == name) {
                problems.push(Problem::at(
                    node,
                    format!("Schedule {which} gives « {name} », which is not an input of Start."),
                ));
            }
        }
    }
}

fn bad_field_name(name: &str) -> String {
    format!(
        "« {name} » is not a field name: a lowercase letter, then lowercase letters, digits and _."
    )
}

fn check_reach(blueprint: &Blueprint, graph: &Graph, problems: &mut Vec<Problem>) {
    let reached = graph.reached();
    for node in &blueprint.nodes {
        if !reached.contains(node.id.as_str()) {
            problems.push(Problem::at(
                &node.id,
                "No edge from Start leads to this node.".into(),
            ));
        }
    }
}

/// A loop with no condition in it would run forever.
fn check_loops(blueprint: &Blueprint, graph: &Graph, problems: &mut Vec<Problem>) {
    for &(from, to) in &graph.back {
        // Nodes on a forward path from `to` to `from`, both included.
        let after_to = forward_reach(graph, to);
        let before_from = backward_reach(graph, from);
        let has_condition = after_to
            .intersection(&before_from)
            .any(|id| blueprint.node(id).is_some_and(|node| node.is_condition()));
        if !has_condition {
            problems.push(Problem::at(
                from,
                format!("The edge back to « {to} » makes a loop with no condition in it: it would never end."),
            ));
        }
    }
}

/// A need must be met on every way a run can reach the node, going forward from Start: for each
/// combination of the conditions' answers, the nodes that run before it must give the field. An
/// optional need only has to be given somewhere before the node, edges back included.
fn check_needs(blueprint: &Blueprint, graph: &Graph, problems: &mut Vec<Problem>) {
    let conditions: Vec<&str> = graph
        .order
        .iter()
        .copied()
        .filter(|id| blueprint.node(id).is_some_and(|node| node.is_condition()))
        .collect();
    if conditions.len() > MAX_CONDITIONS {
        problems.push(Problem::whole(format!(
            "More than {MAX_CONDITIONS} conditions: their needs cannot be checked."
        )));
        return;
    }
    let gives: HashMap<&str, Vec<String>> = blueprint
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.gives()))
        .collect();
    // For each node, the fields met on every way seen so far (None: never reached yet).
    let mut met: HashMap<&str, Option<BTreeSet<String>>> = HashMap::new();
    for answers in 0u32..(1u32 << conditions.len()) {
        let yes = |id: &str| {
            conditions
                .iter()
                .position(|c| *c == id)
                .is_some_and(|i| answers & (1 << i) != 0)
        };
        // Fields given before each node that runs with these answers.
        let mut before: HashMap<&str, BTreeSet<String>> = HashMap::new();
        let mut runs: HashSet<&str> = HashSet::new();
        for &node in &graph.order {
            let incoming: Vec<&str> = graph
                .forward
                .iter()
                .filter(|(from, to, branch)| {
                    *to == node
                        && runs.contains(from)
                        && match branch {
                            None => true,
                            Some(Branch::Yes) => yes(from),
                            Some(Branch::No) => !yes(from),
                        }
                })
                .map(|(from, _, _)| *from)
                .collect();
            if node != graph.start && incoming.is_empty() {
                continue;
            }
            runs.insert(node);
            let mut fields = BTreeSet::new();
            for from in incoming {
                if let Some(earlier) = before.get(from) {
                    fields.extend(earlier.iter().cloned());
                }
                fields.extend(gives.get(from).into_iter().flatten().cloned());
            }
            let entry = met.entry(node).or_insert(None);
            *entry = Some(match entry.take() {
                None => fields.clone(),
                Some(known) => known.intersection(&fields).cloned().collect(),
            });
            before.insert(node, fields);
        }
    }
    for node in &blueprint.nodes {
        let Some(Some(always)) = met.get(node.id.as_str()) else {
            continue;
        };
        let anywhere = given_anywhere_before(blueprint, graph, &node.id);
        for need in &node.needs {
            if need.optional {
                if !anywhere.contains(&need.name) {
                    problems.push(Problem::at(
                        &node.id,
                        format!("It needs « {} », which no node before it gives.", need.name),
                    ));
                }
            } else if !always.contains(&need.name) {
                let message = if anywhere.contains(&need.name) {
                    format!(
                        "It needs « {} », which is not given on every way to it: make it optional, or give it on each way.",
                        need.name
                    )
                } else {
                    format!("It needs « {} », which no node before it gives.", need.name)
                };
                problems.push(Problem::at(&node.id, message));
            }
        }
    }
}

/// Fields given by any node from which an edge path, back edges included, leads to `id`.
fn given_anywhere_before(blueprint: &Blueprint, graph: &Graph, id: &str) -> BTreeSet<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut queue = vec![id];
    let edges: Vec<(&str, &str)> = graph
        .forward
        .iter()
        .map(|(a, b, _)| (*a, *b))
        .chain(graph.back.iter().copied())
        .collect();
    while let Some(node) = queue.pop() {
        for &(from, to) in &edges {
            if to == node && seen.insert(from) {
                queue.push(from);
            }
        }
    }
    seen.iter()
        .filter(|from| **from != id)
        .filter_map(|from| blueprint.node(from))
        .flat_map(|node| node.gives())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Agent, Edge, Field, Need, Node, Op, Test};

    fn node(id: &str, kind: Kind, needs: &[(&str, bool)]) -> Node {
        Node {
            id: id.into(),
            title: id.into(),
            kind,
            needs: needs
                .iter()
                .map(|(name, optional)| Need {
                    name: (*name).into(),
                    optional: *optional,
                })
                .collect(),
            x: 0.0,
            y: 0.0,
        }
    }

    fn fields(names: &[&str]) -> Vec<Field> {
        names
            .iter()
            .map(|name| Field {
                name: (*name).into(),
                description: String::new(),
            })
            .collect()
    }

    fn start(inputs: &[&str]) -> Node {
        node(
            "start",
            Kind::Start {
                schedules: Vec::new(),
                events: Vec::new(),
                inputs: fields(inputs),
            },
            &[],
        )
    }

    fn agent(id: &str, prompt: &str, needs: &[(&str, bool)], gives: &[&str]) -> Node {
        node(
            id,
            Kind::Agent {
                agent: Agent::ClaudeCode,
                account: None,
                prompt: prompt.into(),
                gives: fields(gives),
            },
            needs,
        )
    }

    fn command(id: &str, text: &str, needs: &[(&str, bool)]) -> Node {
        node(
            id,
            Kind::Command {
                command: text.into(),
            },
            needs,
        )
    }

    fn condition(id: &str, field: &str) -> Node {
        node(
            id,
            Kind::Condition {
                test: Test {
                    field: field.into(),
                    op: Op::Equals,
                    value: "0".into(),
                },
            },
            &[(field, false)],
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

    fn blueprint(nodes: Vec<Node>, edges: Vec<Edge>) -> Blueprint {
        Blueprint {
            id: "test".into(),
            name: "Test".into(),
            description: String::new(),
            nodes,
            edges,
        }
    }

    fn messages(blueprint: &Blueprint) -> Vec<String> {
        check(blueprint)
            .into_iter()
            .map(|problem| problem.message)
            .collect()
    }

    /// The blueprint of the mockups: fix an issue, test, loop back with the log until it passes.
    fn sentry_triage() -> Blueprint {
        blueprint(
            vec![
                start(&["project"]),
                node(
                    "issues",
                    Kind::Api {
                        method: crate::blueprint::Method::Get,
                        url: "https://sentry.io/api/0/projects/{project}/issues/".into(),
                        headers: vec![crate::blueprint::Header {
                            name: "Authorization".into(),
                            value: "Bearer {secret.sentry}".into(),
                        }],
                        body: String::new(),
                    },
                    &[("project", false)],
                ),
                agent(
                    "fix",
                    "Fix the first of {body}. {output}",
                    &[("body", false), ("output", true)],
                    &["branch", "summary"],
                ),
                command("tests", "cargo test", &[("branch", false)]),
                condition("pass", "exit_code"),
                agent(
                    "pr",
                    "Open a PR for {branch}: {summary}",
                    &[("branch", false), ("summary", false)],
                    &["pr_url"],
                ),
                node(
                    "notify",
                    Kind::Notify {
                        heading: "PR ready".into(),
                        body: "{pr_url}".into(),
                    },
                    &[("pr_url", false)],
                ),
            ],
            vec![
                edge("start", "issues"),
                edge("issues", "fix"),
                edge("fix", "tests"),
                edge("tests", "pass"),
                branch("pass", "pr", Branch::Yes),
                branch("pass", "fix", Branch::No),
                edge("pr", "notify"),
            ],
        )
    }

    #[test]
    fn a_git_node_does_something_with_its_texts_and_publishes_no_secret() {
        let git = |commit: Option<&str>, push: bool, title: Option<&str>| {
            let nodes = vec![
                start(&["issue"]),
                node(
                    "git",
                    Kind::Git {
                        commit: commit.map(|message| crate::blueprint::Commit {
                            message: message.into(),
                        }),
                        push,
                        pull_request: title.map(|title| crate::blueprint::PullRequest {
                            title: title.into(),
                            body: String::new(),
                        }),
                    },
                    &[("issue", false)],
                ),
            ];
            messages(&blueprint(nodes, vec![edge("start", "git")]))
        };
        assert_eq!(
            git(Some("Fix {issue}"), true, Some("Fix {issue}")),
            Vec::<String>::new()
        );
        assert_eq!(
            git(None, false, None),
            ["The Git node does nothing: choose commit, push or pull request."]
        );
        assert_eq!(git(Some(" "), false, None), ["The commit has no message."]);
        assert_eq!(
            git(None, false, Some("")),
            ["The pull request has no title."]
        );
        assert_eq!(
            git(Some("Fix {secret.token}"), false, None),
            ["A commit or a pull request cannot hold the secret « token »: it would be published."]
        );
    }

    #[test]
    fn the_blueprint_of_the_mockups_has_no_problem() {
        assert_eq!(messages(&sentry_triage()), Vec::<String>::new());
    }

    #[test]
    fn a_need_nobody_gives_is_named() {
        let mut blueprint = sentry_triage();
        blueprint.nodes[5].needs.push(Need {
            name: "pr_title".into(),
            optional: false,
        });
        assert_eq!(
            check(&blueprint),
            vec![Problem::at(
                "pr",
                "It needs « pr_title », which no node before it gives.".into()
            )]
        );
    }

    #[test]
    fn a_field_given_only_by_a_later_pass_must_be_optional() {
        let mut blueprint = sentry_triage();
        blueprint.nodes[2].needs[1].optional = false;
        assert_eq!(
            messages(&blueprint),
            vec![
                "It needs « output », which is not given on every way to it: make it optional, or give it on each way."
            ]
        );
    }

    #[test]
    fn a_field_given_on_one_branch_only_is_not_met_after_the_join() {
        let blueprint = blueprint(
            vec![
                start(&["x"]),
                condition("if", "x"),
                agent("a", "a", &[], &["only_a"]),
                agent("b", "b", &[], &["only_b"]),
                agent("after", "use {only_a}", &[("only_a", false)], &[]),
            ],
            vec![
                edge("start", "if"),
                branch("if", "a", Branch::Yes),
                branch("if", "b", Branch::No),
                edge("a", "after"),
                edge("b", "after"),
            ],
        );
        assert_eq!(check(&blueprint).len(), 1);
        assert_eq!(check(&blueprint)[0].node.as_deref(), Some("after"));
    }

    #[test]
    fn fields_of_two_parallel_branches_are_both_met_where_they_join() {
        let blueprint = blueprint(
            vec![
                start(&[]),
                agent("a", "a", &[], &["review_a"]),
                agent("b", "b", &[], &["review_b"]),
                agent(
                    "sum",
                    "{review_a} {review_b}",
                    &[("review_a", false), ("review_b", false)],
                    &[],
                ),
            ],
            vec![
                edge("start", "a"),
                edge("start", "b"),
                edge("a", "sum"),
                edge("b", "sum"),
            ],
        );
        assert_eq!(messages(&blueprint), Vec::<String>::new());
    }

    #[test]
    fn a_placeholder_must_be_a_need_but_a_secret_need_not() {
        let blueprint = blueprint(
            vec![
                start(&["a"]),
                command("c", "echo {a} {secret.token} {b}", &[("a", false)]),
            ],
            vec![edge("start", "c")],
        );
        assert_eq!(
            messages(&blueprint),
            vec!["It uses {b} but does not need « b »."]
        );
    }

    #[test]
    fn an_agent_prompt_holds_no_secret() {
        let blueprint = blueprint(
            vec![start(&[]), agent("c", "Use {secret.token}.", &[], &[])],
            vec![edge("start", "c")],
        );
        let problems = messages(&blueprint);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("cannot hold the secret « token »"));
    }

    #[test]
    fn a_loop_without_a_condition_never_ends() {
        let blueprint = blueprint(
            vec![
                start(&[]),
                command("a", "true", &[]),
                command("b", "true", &[]),
            ],
            vec![edge("start", "a"), edge("a", "b"), edge("b", "a")],
        );
        assert_eq!(
            messages(&blueprint),
            vec![
                "The edge back to « a » makes a loop with no condition in it: it would never end."
            ]
        );
    }

    #[test]
    fn a_condition_has_one_yes_and_one_no_at_most() {
        let nodes = || {
            vec![
                start(&["x"]),
                condition("if", "x"),
                command("a", "true", &[]),
                command("b", "true", &[]),
            ]
        };
        // Nothing follows a « no ».
        let one = blueprint(
            nodes().into_iter().filter(|node| node.id != "b").collect(),
            vec![edge("start", "if"), branch("if", "a", Branch::Yes)],
        );
        assert_eq!(messages(&one), Vec::<String>::new());
        let two = blueprint(
            nodes(),
            vec![
                edge("start", "if"),
                branch("if", "a", Branch::Yes),
                branch("if", "b", Branch::Yes),
            ],
        );
        assert_eq!(
            messages(&two),
            vec!["A condition has one « yes » edge at most."]
        );
        let none = blueprint(nodes(), vec![edge("start", "if")]);
        assert!(
            messages(&none).contains(&"A condition needs a « yes » or a « no » edge.".to_owned()),
            "{:?}",
            messages(&none)
        );
    }

    #[test]
    fn shape_problems() {
        let blueprint = blueprint(
            vec![
                start(&[]),
                command("a", "true", &[]),
                command("a", "", &[]),
                command("lost", "true", &[]),
            ],
            vec![edge("start", "a"), edge("a", "nowhere"), edge("a", "start")],
        );
        let found = messages(&blueprint);
        assert!(
            found.contains(&"Two nodes have the id « a ».".to_owned()),
            "{found:?}"
        );
        assert!(
            found.contains(&"An edge goes to « nowhere », which is not a node.".to_owned()),
            "{found:?}"
        );
        assert!(
            found.contains(&"An edge goes to Start; a run only begins there.".to_owned()),
            "{found:?}"
        );
        assert!(
            found.contains(&"The command is empty.".to_owned()),
            "{found:?}"
        );
    }

    #[test]
    fn schedules_must_fill_the_inputs_of_start() {
        use crate::schedule::{Day, Missed, Schedule, When};
        let mut blueprint = sentry_triage();
        let schedule = |values: &[(&str, &str)], project: &str| Schedule {
            when: When::Week {
                days: vec![Day::Mon],
                times: vec!["08:00".into()],
            },
            missed: Missed::Once,
            project: project.into(),
            account: None,
            values: values
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        };
        let Kind::Start { schedules, .. } = &mut blueprint.nodes[0].kind else {
            panic!("start first")
        };
        schedules.push(schedule(&[("project", "kindric")], "/p"));
        assert_eq!(messages(&blueprint), Vec::<String>::new());
        let Kind::Start { schedules, .. } = &mut blueprint.nodes[0].kind else {
            panic!("start first")
        };
        schedules.push(schedule(&[("other", "1")], " "));
        assert_eq!(
            messages(&blueprint),
            vec![
                "Schedule 2 has no project to run in.",
                "Schedule 2 gives no value for « project ».",
                "Schedule 2 gives « other », which is not an input of Start.",
            ]
        );
    }

    #[test]
    fn events_must_fill_the_inputs_of_start() {
        use crate::event::{Event, Listen};
        let mut blueprint = sentry_triage();
        let Kind::Start { events, .. } = &mut blueprint.nodes[0].kind else {
            panic!("start first")
        };
        events.push(Listen {
            on: Event::PrOpened,
            project: "~/kindric".into(),
            account: None,
            values: [("project".to_owned(), "kindric".to_owned())].into(),
        });
        assert_eq!(messages(&blueprint), Vec::<String>::new());
        let Kind::Start { events, .. } = &mut blueprint.nodes[0].kind else {
            panic!("start first")
        };
        events[0].values.clear();
        assert_eq!(
            messages(&blueprint),
            vec!["Event 1 gives no value for « project »."]
        );
    }

    #[test]
    fn a_node_no_edge_reaches_is_named() {
        let blueprint = blueprint(vec![start(&[]), command("lost", "true", &[])], Vec::new());
        assert_eq!(
            check(&blueprint),
            vec![Problem::at(
                "lost",
                "No edge from Start leads to this node.".into()
            )]
        );
    }

    #[test]
    fn too_many_conditions_are_refused_rather_than_checked_for_ever() {
        let mut nodes = vec![start(&["x"])];
        let mut edges = Vec::new();
        let mut previous = "start".to_owned();
        for index in 0..=MAX_CONDITIONS {
            let id = format!("if{index}");
            nodes.push(condition(&id, "x"));
            edges.push(Edge {
                from: previous.clone(),
                to: id.clone(),
                branch: (index > 0).then_some(Branch::Yes),
            });
            let end = format!("end{index}");
            nodes.push(command(&end, "true", &[]));
            edges.push(branch(&id, &end, Branch::No));
            previous = id;
        }
        let last = "last".to_owned();
        nodes.push(command(&last, "true", &[]));
        edges.push(branch(&previous, &last, Branch::Yes));
        assert_eq!(
            messages(&blueprint(nodes, edges)),
            vec![format!(
                "More than {MAX_CONDITIONS} conditions: their needs cannot be checked."
            )]
        );
    }
}
