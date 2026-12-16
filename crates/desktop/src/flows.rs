//! What the Workflows page reads and writes in kindric-flows' folder: blueprints, runs, launches
//! by hand and stops. The service (`kindric flow-service`) runs what is launched here; the page
//! only asks it, through the same box the sessions use.

use std::collections::BTreeMap;
use std::path::Path;

use kindric_core::attach::Agent;
use kindric_flows::blueprint::{self, Blueprint, Kind};
use kindric_flows::launch::{self, Launch};
use kindric_flows::runs::{self, Ended, Run, StartedBy, StepState};
use kindric_flows::{check, helper, store, tool};
use serde::Serialize;

/// A value the run list shows is cut to this many characters; the run itself has it whole.
const SHOWN_CHARS: usize = 200;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Problem {
    /// The node it is about, when it is about one.
    pub node: Option<String>,
    pub message: String,
}

/// A blueprint and what keeps it from being launched: nothing when it can be.
#[derive(Debug, Serialize)]
pub struct Checked {
    pub blueprint: Blueprint,
    pub problems: Vec<Problem>,
    /// Node ids in the order a run meets them: what a row of the page shows.
    pub order: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Blueprints {
    pub blueprints: Vec<Checked>,
    /// Files that could not be read, each with why.
    pub unreadable: Vec<String>,
}

fn checked(blueprint: Blueprint) -> Checked {
    let problems = check::check(&blueprint).into_iter().map(|problem| Problem { node: problem.node, message: problem.message }).collect();
    let order = order(&blueprint);
    Checked { blueprint, problems, order }
}

/// The node ids in the order a run meets them: from the Start along the edges, breadth first, an
/// edge back to a node already met adding nothing; then the nodes no edge reaches, as written.
pub fn order(blueprint: &Blueprint) -> Vec<String> {
    let mut met: Vec<String> = blueprint.start().map(|start| vec![start.id.clone()]).unwrap_or_default();
    let mut next = 0;
    while next < met.len() {
        let from = met[next].clone();
        for edge in blueprint.edges.iter().filter(|edge| edge.from == from) {
            if !met.contains(&edge.to) && blueprint.node(&edge.to).is_some() {
                met.push(edge.to.clone());
            }
        }
        next += 1;
    }
    for node in &blueprint.nodes {
        if !met.contains(&node.id) {
            met.push(node.id.clone());
        }
    }
    met
}

fn unreadable_lines(unreadable: Vec<store::Unreadable>) -> Vec<String> {
    unreadable.into_iter().map(|file| format!("{}: {}", file.file.display(), file.error)).collect()
}

pub fn blueprints(root: &Path) -> Result<Blueprints, String> {
    let (blueprints, unreadable) = store::list(root).map_err(|error| format!("The workflows could not be read: {error}"))?;
    Ok(Blueprints { blueprints: blueprints.into_iter().map(checked).collect(), unreadable: unreadable_lines(unreadable) })
}

pub fn blueprint(root: &Path, id: &str) -> Result<Checked, String> {
    store::load(root, id).map(checked).map_err(|error| format!("The workflow « {id} » could not be read: {error}"))
}

/// Saves `blueprint`, problems or not: one with problems is kept, only not launched. A blueprint
/// with no id yet gets one made from its name.
pub fn save(root: &Path, mut blueprint: Blueprint) -> Result<Checked, String> {
    if blueprint.name.trim().is_empty() {
        return Err("A workflow needs a name.".to_owned());
    }
    if blueprint.id.is_empty() {
        blueprint.id = store::new_id(root, &blueprint.name).map_err(|error| format!("No id could be made for « {} »: {error}", blueprint.name))?;
    }
    store::save(root, &blueprint).map_err(|error| format!("« {} » could not be saved: {error}", blueprint.name))?;
    Ok(checked(blueprint))
}

pub fn delete(root: &Path, id: &str) -> Result<(), String> {
    store::delete(root, id).map_err(|error| format!("The workflow « {id} » could not be removed: {error}"))
}

/// Where one node of a run is: its last pass.
#[derive(Debug, Serialize, PartialEq)]
pub struct NodeStage {
    pub id: String,
    pub title: String,
    pub kind: &'static str,
    /// 0 while the run has not reached it.
    pub pass: u32,
    pub state: Option<StepState>,
    /// What an agent said it lacked, on its last pass.
    pub missing: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Gave {
    pub node: String,
    pub name: String,
    /// Cut to `SHOWN_CHARS`.
    pub value: String,
}

/// A run as the page lists it: its global stage, not its sessions.
#[derive(Debug, Serialize, PartialEq)]
pub struct RunRow {
    pub id: String,
    pub blueprint: String,
    pub name: String,
    pub project: String,
    pub account: Option<String>,
    pub started_by: StartedBy,
    pub started: i64,
    pub ended: Option<Ended>,
    /// In the order a run meets them (`order`).
    pub nodes: Vec<NodeStage>,
    /// The fields of the last pass of each node, in the order the nodes last ran.
    pub gave: Vec<Gave>,
}

/// A launch the service has not taken yet.
#[derive(Debug, Serialize, PartialEq)]
pub struct Waiting {
    pub id: String,
    pub blueprint: String,
    pub name: String,
    pub project: String,
    pub started_by: StartedBy,
}

#[derive(Debug, Serialize)]
pub struct Runs {
    /// Latest first.
    pub runs: Vec<RunRow>,
    pub waiting: Vec<Waiting>,
    pub unreadable: Vec<String>,
}

pub fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Start { .. } => "start",
        Kind::Agent { .. } => "agent",
        Kind::Api { .. } => "api",
        Kind::Command { .. } => "command",
        Kind::Condition { .. } => "condition",
        Kind::Notify { .. } => "notify",
        Kind::Git { .. } => "git",
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(SHOWN_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn row(run: Run) -> RunRow {
    let nodes = order(&run.blueprint)
        .iter()
        .filter_map(|id| run.blueprint.node(id))
        .map(|node| {
            let last = run.last_step(&node.id);
            NodeStage {
                id: node.id.clone(),
                title: node.title.clone(),
                kind: kind_name(&node.kind),
                pass: last.map_or(0, |step| step.pass),
                state: last.map(|step| step.state.clone()),
                missing: last.and_then(|step| step.missing.as_ref()).map(|missing| missing.ask.clone()),
            }
        })
        .collect();
    let mut last_done: Vec<&runs::Step> = Vec::new();
    for step in run.steps.iter().filter(|step| matches!(step.state, StepState::Done { .. })) {
        last_done.retain(|kept| kept.node != step.node);
        last_done.push(step);
    }
    let gave = last_done
        .iter()
        .flat_map(|step| step.gives.iter().map(|(name, value)| Gave { node: step.node.clone(), name: name.clone(), value: cut(value) }))
        .collect();
    RunRow {
        id: run.id,
        blueprint: run.blueprint.id,
        name: run.blueprint.name,
        project: run.project,
        account: run.account,
        started_by: run.started_by,
        started: run.started,
        ended: run.ended,
        nodes,
        gave,
    }
}

pub fn runs(root: &Path) -> Result<Runs, String> {
    let (found, mut unreadable) = runs::list(root).map_err(|error| format!("The runs could not be read: {error}"))?;
    let mut rows: Vec<RunRow> = found.into_iter().map(row).collect();
    rows.sort_by(|a, b| b.started.cmp(&a.started).then_with(|| b.id.cmp(&a.id)));
    let (asked, unreadable_launches) = launch::asked(root).map_err(|error| format!("The launches could not be read: {error}"))?;
    unreadable.extend(unreadable_launches);
    let waiting = asked
        .into_iter()
        .map(|(id, launch, _)| Waiting { id, blueprint: launch.blueprint.id, name: launch.blueprint.name, project: launch.project, started_by: launch.started_by })
        .collect();
    Ok(Runs { runs: rows, waiting, unreadable: unreadable_lines(unreadable) })
}

pub fn run(root: &Path, id: &str) -> Result<Run, String> {
    runs::load(root, id).map_err(|error| format!("The run {id} could not be read: {error}"))
}

/// A run whole, as its canvas shows it: the copy of the blueprint it started with, its steps, the
/// order its nodes come in, the nodes a condition's answer left out of the current pass, and those
/// that ran in a pass an edge back ended and are to come again.
#[derive(Debug, Serialize)]
pub struct RunView {
    pub run: Run,
    pub order: Vec<String>,
    pub skipped: Vec<String>,
    pub again: Vec<String>,
}

pub fn run_view(root: &Path, id: &str) -> Result<RunView, String> {
    let found = run(root, id)?;
    Ok(RunView { order: order(&found.blueprint), skipped: kindric_flows::engine::skipped(&found), again: kindric_flows::engine::to_come_again(&found), run: found })
}

/// What the launch dialog sends.
#[derive(Debug, serde::Deserialize)]
pub struct ByHand {
    pub blueprint: String,
    pub project: String,
    /// None: the account kindric picks in the project.
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub node_accounts: BTreeMap<String, String>,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

/// Asks the service to run a blueprint launched by hand; gives the run's id at once. Refused, with
/// every problem, when it could not start.
pub fn launch_by_hand(root: &Path, asked: ByHand, now: i64) -> Result<String, String> {
    let blueprint = store::load(root, &asked.blueprint).map_err(|error| format!("The workflow « {} » could not be read: {error}", asked.blueprint))?;
    let launch = Launch {
        blueprint,
        project: asked.project,
        account: asked.account.filter(|account| !account.is_empty()),
        node_accounts: asked.node_accounts,
        started_by: StartedBy::Hand,
        values: asked.values,
    };
    launch::ask(root, &launch, now)
}

/// Stops a run, or keeps one waiting for the service from starting; says which.
pub fn stop(root: &Path, id: &str) -> Result<String, String> {
    tool::stop(root, id, None)
}

/// The thread of one pass of an Agent node, read only: which agent, on which account, and its
/// last steps.
#[derive(Debug, Serialize)]
pub struct ThreadView {
    pub agent: &'static str,
    pub account: String,
    pub steps: Vec<kindric_core::steps::Step>,
}

/// How the page names an agent.
pub fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
    }
}

/// The agent session of one pass of an Agent node: its agent, account and session id.
#[derive(Debug, PartialEq, Eq)]
pub struct Thread {
    pub agent: Agent,
    pub account: String,
    pub session: String,
}

/// Where to read the thread of pass `pass` of `node` in `run`. An error says why there is none.
pub fn thread_of(run: &Run, node: &str, pass: u32) -> Result<Thread, String> {
    let Some(found) = run.blueprint.node(node) else {
        return Err(format!("The run {} has no node « {node} ».", run.id));
    };
    let Kind::Agent { agent, .. } = &found.kind else {
        return Err(format!("« {} » is not an agent: it has no thread.", found.title));
    };
    let Some(step) = run.steps.iter().find(|step| step.node == node && step.pass == pass) else {
        return Err(format!("« {} » has no pass {pass} yet.", found.title));
    };
    let Some(session) = step.session.clone() else {
        return Err(format!("« {} » has no session yet on pass {pass}: its agent has not started.", found.title));
    };
    let Some(account) = step.account.clone().or_else(|| run.account_for(node)) else {
        return Err(format!("The account of « {} » on pass {pass} is not known.", found.title));
    };
    let agent = match agent {
        blueprint::Agent::ClaudeCode => Agent::ClaudeCode,
        blueprint::Agent::Codex => Agent::Codex,
        blueprint::Agent::OpenCode => Agent::OpenCode,
    };
    Ok(Thread { agent, account, session })
}

/// The talk with the helper of a blueprint, and whether it is answering: the editor is locked
/// meanwhile.
#[derive(Debug, Serialize)]
pub struct HelperView {
    pub talk: helper::Talk,
    pub working: bool,
}

pub fn helper_view(root: &Path, id: &str) -> Result<HelperView, String> {
    let talk = helper::talk(root, id).map_err(|error| format!("The talk with the helper could not be read: {error}"))?;
    Ok(HelperView { talk, working: helper::is_working(root, id) })
}

/// Whether the helper of `id` can be told `text` on `account` now; the message to send, trimmed.
pub fn helper_message<'a>(root: &Path, id: &str, account: &str, text: &'a str) -> Result<&'a str, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Write something to the helper first.".into());
    }
    if account.is_empty() {
        return Err("Choose the account the helper works on.".into());
    }
    store::load(root, id).map_err(|error| format!("The workflow « {id} » could not be read: {error}"))?;
    if helper::is_working(root, id) {
        return Err("The helper is answering: wait for its reply, or stop it.".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use kindric_flows::blueprint::{Edge, Field, Node};
    use kindric_flows::runs::{End, Missing, Purpose, Step};

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("kindric-desktop-flows-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn node(id: &str, title: &str, kind: Kind) -> Node {
        Node { id: id.into(), title: title.into(), kind, needs: Vec::new(), x: 0.0, y: 0.0 }
    }

    fn start(inputs: &[&str]) -> Node {
        let inputs = inputs.iter().map(|name| Field { name: (*name).into(), description: String::new() }).collect();
        node("start", "Start", Kind::Start { inputs, schedules: Vec::new(), events: Vec::new() })
    }

    fn agent(id: &str, account: Option<&str>) -> Node {
        node(id, "Fix it", Kind::Agent { agent: blueprint::Agent::Codex, account: account.map(Into::into), prompt: "Fix the issue.".into(), gives: Vec::new() })
    }

    fn edge(from: &str, to: &str) -> Edge {
        Edge { from: from.into(), to: to.into(), branch: None }
    }

    fn triage(id: &str) -> Blueprint {
        Blueprint {
            id: id.into(),
            name: "Sentry triage → PR".into(),
            description: String::new(),
            nodes: vec![start(&["issue"]), agent("fix", None), node("ping", "PR ready", Kind::Notify { heading: "Done".into(), body: String::new() })],
            edges: vec![edge("start", "fix"), edge("fix", "ping")],
        }
    }

    fn step(node: &str, pass: u32, state: StepState) -> Step {
        Step {
            node: node.into(),
            pass,
            started: 10,
            seq: 0,
            state,
            gives: BTreeMap::new(),
            session: None,
            account: None,
            purpose: Purpose::Flow,
            branch: None,
            missing: None,
        }
    }

    fn going(id: &str, started: i64, steps: Vec<Step>) -> Run {
        Run {
            id: id.into(),
            blueprint: triage("triage"),
            project: "/work/kindric".into(),
            account: Some("louis".into()),
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: BTreeMap::new(),
            started,
            ended: None,
            worktree: None,
            steps,
        }
    }

    #[test]
    fn a_new_blueprint_gets_an_id_from_its_name_and_is_kept_with_its_problems() {
        let folder = Folder::new("save");
        let mut new = triage("");
        new.edges.clear();
        let saved = save(&folder.0, new).expect("saved");
        assert_eq!(saved.blueprint.id, "sentry-triage-pr");
        assert!(!saved.problems.is_empty(), "nodes no edge reaches are a problem");
        let listed = blueprints(&folder.0).expect("listed");
        assert_eq!(listed.blueprints.len(), 1);
        assert_eq!(listed.blueprints[0].problems, saved.problems);
        let again = save(&folder.0, triage("sentry-triage-pr")).expect("saved over");
        assert_eq!(again.problems, Vec::new());
        assert_eq!(blueprint(&folder.0, "sentry-triage-pr").expect("read").problems, Vec::new());
        delete(&folder.0, "sentry-triage-pr").expect("removed");
        assert!(blueprints(&folder.0).expect("listed").blueprints.is_empty());
    }

    #[test]
    fn nodes_come_in_the_order_a_run_meets_them() {
        let mut looped = triage("triage");
        looped.nodes.reverse();
        looped.nodes.push(node("alone", "Alone", Kind::Command { command: "true".into() }));
        looped.edges.push(edge("ping", "fix"));
        assert_eq!(order(&looped), vec!["start", "fix", "ping", "alone"]);
        assert_eq!(checked(looped).order, vec!["start", "fix", "ping", "alone"]);
    }

    #[test]
    fn a_blueprint_needs_a_name_and_a_bad_file_hides_no_other() {
        let folder = Folder::new("bad");
        let mut nameless = triage("");
        nameless.name = " ".into();
        assert_eq!(save(&folder.0, nameless).unwrap_err(), "A workflow needs a name.");
        save(&folder.0, triage("triage")).expect("saved");
        fs::write(folder.0.join("blueprints").join("broken.json"), "{").expect("written");
        let listed = blueprints(&folder.0).expect("listed");
        assert_eq!(listed.blueprints.len(), 1);
        assert_eq!(listed.unreadable.len(), 1);
        assert!(listed.unreadable[0].contains("broken.json"), "{:?}", listed.unreadable);
    }

    #[test]
    fn a_run_row_says_where_each_node_is_and_what_the_last_passes_gave() {
        let mut first = step("fix", 1, StepState::Done { at: 20, seq: 2 });
        first.gives.insert("branch".into(), "old".into());
        let mut second = step("fix", 2, StepState::Running);
        second.missing = Some(Missing { fields: Vec::new(), ask: "the log".into() });
        let mut start_done = step("start", 1, StepState::Done { at: 11, seq: 1 });
        start_done.gives.insert("issue".into(), "x".repeat(SHOWN_CHARS + 5));
        let row = row(going("triage-10", 10, vec![start_done, first, second]));
        let stages: Vec<(&str, &str, u32)> = row.nodes.iter().map(|stage| (stage.id.as_str(), stage.kind, stage.pass)).collect();
        assert_eq!(stages, vec![("start", "start", 1), ("fix", "agent", 2), ("ping", "notify", 0)]);
        assert_eq!(row.nodes[1].state, Some(StepState::Running));
        assert_eq!(row.nodes[1].missing.as_deref(), Some("the log"));
        assert_eq!(row.nodes[2].state, None);
        let gave: Vec<(&str, &str)> = row.gave.iter().map(|gave| (gave.node.as_str(), gave.name.as_str())).collect();
        assert_eq!(gave, vec![("start", "issue"), ("fix", "branch")]);
        assert_eq!(row.gave[0].value.chars().count(), SHOWN_CHARS + 1, "cut, with …");
    }

    #[test]
    fn runs_come_latest_first_with_the_launches_still_waiting() {
        let folder = Folder::new("runs");
        runs::save(&folder.0, &going("triage-10", 10, Vec::new())).expect("saved");
        let mut ended = going("triage-30", 30, Vec::new());
        ended.ended = Some(Ended { at: 40, end: End::Finished });
        runs::save(&folder.0, &ended).expect("saved");
        store::save(&folder.0, &triage("triage")).expect("saved");
        // A full path on every system: « /work/kindric » is not one on Windows.
        let project = folder.0.join("kindric").to_string_lossy().into_owned();
        let asked = ByHand { blueprint: "triage".into(), project: project.clone(), account: Some(String::new()), node_accounts: BTreeMap::new(), values: BTreeMap::from([("issue".into(), "42".into())]) };
        let id = launch_by_hand(&folder.0, asked, 50).expect("asked");
        let listed = runs(&folder.0).expect("listed");
        let ids: Vec<&str> = listed.runs.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, vec!["triage-30", "triage-10"]);
        assert_eq!(listed.waiting, vec![Waiting { id: id.clone(), blueprint: "triage".into(), name: "Sentry triage → PR".into(), project, started_by: StartedBy::Hand }]);
        let (launches, _) = launch::asked(&folder.0).expect("read");
        assert_eq!(launches[0].1.account, None, "an empty account is kindric's pick");
        assert!(stop(&folder.0, &id).expect("kept from starting").contains("had not started"));
        assert!(runs(&folder.0).expect("listed").waiting.is_empty());
    }

    #[test]
    fn a_launch_by_hand_is_refused_with_its_problems() {
        let folder = Folder::new("refused");
        store::save(&folder.0, &triage("triage")).expect("saved");
        let asked = ByHand { blueprint: "triage".into(), project: "work".into(), account: None, node_accounts: BTreeMap::from([("ping".into(), "louis".into())]), values: BTreeMap::from([("label".into(), "bug".into())]) };
        let refused = launch_by_hand(&folder.0, asked, 50).unwrap_err();
        assert!(refused.contains("is not a full path"), "{refused}");
        assert!(refused.contains("« label » is not an input"), "{refused}");
        assert!(refused.contains("« ping » is not an agent"), "{refused}");
        assert!(launch::asked(&folder.0).expect("read").0.is_empty());
        let missing = ByHand { blueprint: "nothing".into(), project: "/work".into(), account: None, node_accounts: BTreeMap::new(), values: BTreeMap::new() };
        assert!(launch_by_hand(&folder.0, missing, 50).unwrap_err().starts_with("The workflow « nothing » could not be read"));
    }

    #[test]
    fn a_run_comes_whole_with_the_order_of_its_nodes() {
        let folder = Folder::new("view");
        runs::save(&folder.0, &going("triage-10", 10, vec![step("start", 1, StepState::Done { at: 11, seq: 1 })])).expect("saved");
        let view = run_view(&folder.0, "triage-10").expect("read");
        assert_eq!(view.run.steps.len(), 1);
        assert_eq!(view.order, vec!["start", "fix", "ping"]);
        assert!(view.skipped.is_empty());
        assert!(view.again.is_empty());
        assert!(run_view(&folder.0, "nothing").unwrap_err().starts_with("The run nothing could not be read"));
        assert_eq!(agent_name(Agent::OpenCode), "OpenCode");
    }

    #[test]
    fn the_thread_of_a_pass_is_its_session_on_its_account() {
        let mut with_session = step("fix", 1, StepState::Running);
        with_session.session = Some("thread-1".into());
        with_session.account = Some("codex-acc".into());
        let mut without_account = step("fix", 2, StepState::Running);
        without_account.session = Some("thread-2".into());
        let run = going("triage-10", 10, vec![with_session, without_account, step("start", 1, StepState::Running)]);
        assert_eq!(thread_of(&run, "fix", 1), Ok(Thread { agent: Agent::Codex, account: "codex-acc".into(), session: "thread-1".into() }));
        assert_eq!(thread_of(&run, "fix", 2).expect("the run's account").account, "louis");
        assert_eq!(thread_of(&run, "fix", 3).unwrap_err(), "« Fix it » has no pass 3 yet.");
        assert_eq!(thread_of(&run, "start", 1).unwrap_err(), "« Start » is not an agent: it has no thread.");
        assert_eq!(thread_of(&run, "nope", 1).unwrap_err(), "The run triage-10 has no node « nope ».");
    }

    #[test]
    fn a_message_to_the_helper_needs_words_an_account_and_a_blueprint() {
        let folder = Folder::new("helper");
        let root = &folder.0;
        let blueprint = Blueprint { id: "b".into(), name: "B".into(), description: String::new(), nodes: Vec::new(), edges: Vec::new() };
        store::save(root, &blueprint).unwrap();
        assert_eq!(helper_message(root, "b", "a", "  hi \n").unwrap(), "hi");
        assert!(helper_message(root, "b", "a", "  ").unwrap_err().contains("Write something"));
        assert!(helper_message(root, "b", "", "hi").unwrap_err().contains("account"));
        assert!(helper_message(root, "none", "a", "hi").unwrap_err().contains("could not be read"));
        let view = helper_view(root, "b").unwrap();
        assert!(!view.working);
        assert!(view.talk.messages.is_empty());
    }
}
