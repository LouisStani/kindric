//! What the tools given to sessions do and say: list the workflows, launch one, read a run, stop
//! it. Each gives a text for the agent, or why it could not.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::blueprint::{Blueprint, Kind};
use crate::check;
use crate::launch::{self, Launch};
use crate::lock;
use crate::runs::{self, End, Purpose, Run, StartedBy, StepState};
use crate::store::{self, Unreadable};

/// How many runs `read_run` lists when it is given no id.
const LISTED_RUNS: usize = 20;

fn when(at: i64, zone: &TimeZone) -> String {
    Timestamp::from_second(at).map_or_else(
        |_| at.to_string(),
        |time| {
            zone.to_datetime(time)
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

fn inputs(blueprint: &Blueprint) -> Vec<(String, String)> {
    match blueprint.start().map(|start| &start.kind) {
        Some(Kind::Start { inputs, .. }) => inputs
            .iter()
            .map(|input| (input.name.clone(), input.description.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

/// The accounts of a closed group, for a session of the group: it sees, runs, reads and stops
/// only what runs on them (decision 816). None for the other sessions.
pub type Group<'a> = Option<&'a [String]>;

/// Whether `account` is one of `group`'s, or there is no group to keep to.
fn in_group(account: Option<&str>, group: Group<'_>) -> bool {
    group.is_none_or(|members| account.is_some_and(|account| members.iter().any(|member| member == account)))
}

/// Whether `blueprint` runs on `group`'s accounts alone: each agent node names one of them, or
/// none and takes the run's.
fn fits(blueprint: &Blueprint, group: Group<'_>) -> bool {
    group.is_none()
        || blueprint.nodes.iter().all(|node| match &node.kind {
            Kind::Agent { account: Some(account), .. } => in_group(Some(account), group),
            _ => true,
        })
}

/// Whether every account of a run or a launch is one of `group`'s: the run's, those chosen for
/// its nodes and those its blueprint names.
fn runs_in(
    account: Option<&String>,
    node_accounts: &BTreeMap<String, String>,
    blueprint: &Blueprint,
    group: Group<'_>,
) -> bool {
    group.is_none()
        || (in_group(account.map(String::as_str), group)
            && node_accounts.values().all(|account| in_group(Some(account), group))
            && fits(blueprint, group))
}

/// The blueprints `group` may see, and the files that could not be read.
fn blueprints(root: &Path, group: Group<'_>) -> Result<(Vec<Blueprint>, Vec<Unreadable>), String> {
    let (blueprints, unreadable) =
        store::list(root).map_err(|error| format!("The workflows could not be listed: {error}"))?;
    let blueprints = blueprints.into_iter().filter(|blueprint| fits(blueprint, group)).collect();
    // Another's file says nothing to the group, not even its name.
    let unreadable = if group.is_some() { Vec::new() } else { unreadable };
    Ok((blueprints, unreadable))
}

/// The workflows: name, id, what they do, their inputs and what keeps them from running.
pub fn list(root: &Path, group: Group<'_>) -> Result<String, String> {
    let (blueprints, unreadable) = blueprints(root, group)?;
    let mut lines = Vec::new();
    if blueprints.is_empty() {
        lines
            .push("No workflow yet: the user makes them in kindric's Workflows window.".to_owned());
    }
    for blueprint in &blueprints {
        lines.push(format!("- {} (id {})", blueprint.name, blueprint.id));
        if !blueprint.description.trim().is_empty() {
            lines.push(format!("  {}", blueprint.description.trim()));
        }
        let inputs = inputs(blueprint);
        if inputs.is_empty() {
            lines.push("  inputs: none".to_owned());
        } else {
            lines.push("  inputs:".to_owned());
            for (name, description) in inputs {
                lines.push(if description.trim().is_empty() {
                    format!("    {name}")
                } else {
                    format!("    {name}: {}", description.trim())
                });
            }
        }
        let problems = check::check(blueprint);
        if !problems.is_empty() {
            lines.push("  cannot run until the user fixes it:".to_owned());
            lines.extend(problems.iter().map(|problem| match &problem.node {
                Some(node) => format!("    « {node} »: {}", problem.message),
                None => format!("    {}", problem.message),
            }));
        }
    }
    lines.extend(
        unreadable
            .iter()
            .map(|file| format!("Unreadable: {}: {}", file.file.display(), file.error)),
    );
    Ok(lines.join("\n"))
}

/// The blueprint named `workflow`, by id or by name.
fn find(root: &Path, workflow: &str, group: Group<'_>) -> Result<Blueprint, String> {
    let (blueprints, _) = blueprints(root, group)?;
    if let Some(blueprint) = blueprints.iter().find(|blueprint| blueprint.id == workflow) {
        return Ok(blueprint.clone());
    }
    let named: Vec<&Blueprint> = blueprints
        .iter()
        .filter(|blueprint| blueprint.name.trim().eq_ignore_ascii_case(workflow.trim()))
        .collect();
    match named.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "No workflow « {workflow} »: list_workflows gives their names and ids."
        )),
        many => Err(format!(
            "Several workflows are named « {workflow} »: give its id, one of {}.",
            many.iter()
                .map(|blueprint| blueprint.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// What a session asks to run.
pub struct Asked<'a> {
    /// The workflow's id or name.
    pub workflow: &'a str,
    pub project: &'a Path,
    pub account: Option<String>,
    pub values: BTreeMap<String, String>,
    pub session: &'a str,
    /// The accounts the run must keep to: those of the session's closed group.
    pub group: Group<'a>,
}

/// Asks the service to run a workflow for a session; says the run's id at once.
pub fn run(root: &Path, asked: Asked<'_>, now: i64) -> Result<String, String> {
    let blueprint = find(root, asked.workflow, asked.group)?;
    if !in_group(asked.account.as_deref(), asked.group) {
        return Err("A session of a closed group runs a workflow on an account of its group.".to_owned());
    }
    let launch = Launch {
        blueprint,
        project: asked.project.display().to_string(),
        account: asked.account,
        node_accounts: BTreeMap::new(),
        started_by: StartedBy::Session {
            session: asked.session.to_owned(),
        },
        values: asked.values,
    };
    let id = launch::ask(root, &launch, now)?;
    if !lock::service_runs(root) {
        return Ok(format!(
            "The run {id} of « {} » is asked, but {NO_SERVICE} It starts once the service runs. \
             stop_workflow {id} keeps it from starting.",
            launch.blueprint.name
        ));
    }
    Ok(format!(
        "The run {id} of « {} » starts in a moment, in its own worktree of {}. You get a message \
         when it ends, with what its nodes gave: go on with your work meanwhile. read_run {id} says \
         where it is; stop_workflow {id} stops it.",
        launch.blueprint.name, launch.project
    ))
}

/// What to say when the service does not run.
const NO_SERVICE: &str = "kindric's workflow service is not running: it starts with the user's \
     session when kindric was installed with its installer, or with `kindric flow-service`.";

fn state(run: &Run, zone: &TimeZone) -> String {
    match run.ended {
        Some(ended) => match ended.end {
            End::Finished => format!("finished at {}", when(ended.at, zone)),
            End::Stopped => format!("stopped at {}", when(ended.at, zone)),
        },
        None => "going".to_owned(),
    }
}

fn started_by(by: &StartedBy) -> String {
    match by {
        StartedBy::Hand => "by hand".to_owned(),
        StartedBy::Session { session } => format!("by the session {session}"),
        StartedBy::Schedule { late: false } => "by its schedule".to_owned(),
        StartedBy::Schedule { late: true } => "by its schedule, late".to_owned(),
        StartedBy::Event { what } => format!("on {what}"),
    }
}

/// Where the run `id` is: its steps and what each gave. Without an id, the runs `session`
/// launched, latest first.
pub fn read(
    root: &Path,
    id: Option<&str>,
    session: &str,
    zone: &TimeZone,
    group: Group<'_>,
) -> Result<String, String> {
    let Some(id) = id else {
        return launched_by(root, session, zone);
    };
    let run = match runs::load(root, id) {
        Ok(run) if runs_in(run.account.as_ref(), &run.node_accounts, &run.blueprint, group) => run,
        Ok(_) => return Err(no_run(id)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(if !waits(root, id, group) {
                no_run(id)
            } else if lock::service_runs(root) {
                format!(
                    "The run {id} waits for kindric's workflow service, which starts it at its next \
                     pass."
                )
            } else {
                format!("The run {id} waits, and {NO_SERVICE}")
            });
        }
        Err(error) => return Err(format!("The run {id} could not be read: {error}")),
    };
    let mut lines = vec![
        format!(
            "Run {} of « {} »: {}.",
            run.id,
            run.blueprint.name,
            state(&run, zone)
        ),
        format!(
            "Started {} at {}, in {}.",
            started_by(&run.started_by),
            when(run.started, zone),
            run.project
        ),
    ];
    if let Some(worktree) = &run.worktree {
        lines.push(format!(
            "Works on the branch {} in {}.",
            worktree.branch, worktree.path
        ));
    }
    if let Some(account) = &run.account {
        lines.push(format!("Account: {account}."));
    }
    if !run.values.is_empty() {
        lines.push("Inputs:".to_owned());
        lines.extend(
            run.values
                .iter()
                .map(|(name, value)| format!("  {name}: {value}")),
        );
    }
    lines.push("Steps:".to_owned());
    if run.steps.is_empty() {
        lines.push("  none yet".to_owned());
    }
    for step in &run.steps {
        let state = match &step.state {
            StepState::Running => "running".to_owned(),
            StepState::Waiting { until, why } => {
                format!("waits until {}: {why}", when(*until, zone))
            }
            StepState::Done { at, .. } => format!("done at {}", when(*at, zone)),
            StepState::Stopped { at } => format!("stopped at {}", when(*at, zone)),
        };
        let pass = if step.pass > 1 {
            format!(" (pass {})", step.pass)
        } else {
            String::new()
        };
        lines.push(format!("- {}{pass}: {state}", step.node));
        match &step.purpose {
            Purpose::Flow => {}
            Purpose::Answer { asker, ask } => {
                lines.push(format!("  asked again for « {asker} », which lacks: {ask}"));
            }
            Purpose::Again { ask, .. } => lines.push(format!("  runs again with: {ask}")),
        }
        if let Some(missing) = &step.missing {
            lines.push(format!("  lacked: {}", missing.ask));
        }
        for (name, value) in &step.gives {
            lines.push(format!("  {name}: {value}"));
        }
        if let Some(session) = &step.session {
            lines.push(format!("  session: {session}"));
        }
    }
    Ok(lines.join("\n"))
}

/// `read` with the times of this machine.
pub fn read_here(root: &Path, id: Option<&str>, session: &str, group: Group<'_>) -> Result<String, String> {
    read(root, id, session, &TimeZone::system(), group)
}

fn no_run(id: &str) -> String {
    format!("No run {id}: read_run without an id lists the runs you launched.")
}

/// Whether the launch of run `id` waits for the service, on an account of `group`.
fn waits(root: &Path, id: &str, group: Group<'_>) -> bool {
    if !launch::is_waiting(root, id) {
        return false;
    }
    group.is_none()
        || launch::asked(root).is_ok_and(|(asked, _)| {
            asked.iter().any(|(asked_id, launch, _)| asked_id == id
                    && runs_in(launch.account.as_ref(), &launch.node_accounts, &launch.blueprint, group))
        })
}

fn launched_by(root: &Path, session: &str, zone: &TimeZone) -> Result<String, String> {
    let (all, _) =
        runs::list(root).map_err(|error| format!("The runs could not be listed: {error}"))?;
    let (asked, _) = launch::asked(root)
        .map_err(|error| format!("The runs asked could not be listed: {error}"))?;
    let waits = if lock::service_runs(root) {
        "waits for the service"
    } else {
        "waits for the service, which is not running"
    };
    let mut waiting: Vec<_> = asked
        .iter()
        .filter(|(_, launch, _)| {
            matches!(&launch.started_by, StartedBy::Session { session: by } if by == session)
        })
        .map(|(id, launch, file)| {
            let asked_at = fs::metadata(file).and_then(|meta| meta.modified()).ok();
            (asked_at, id, launch)
        })
        .collect();
    // The latest first, as the runs.
    waiting.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let waiting = waiting
        .into_iter()
        .map(|(_, id, launch)| format!("- {id} of « {} »: {waits}", launch.blueprint.name));
    let mine: Vec<String> = waiting
        .chain(all.iter()
        .filter(
            |run| matches!(&run.started_by, StartedBy::Session { session: by } if by == session),
        )
        .map(|run| {
            format!(
                "- {} of « {} », started {}: {}",
                run.id,
                run.blueprint.name,
                when(run.started, zone),
                state(run, zone)
            )
        }))
        .take(LISTED_RUNS)
        .collect();
    Ok(if mine.is_empty() {
        "You launched no run in the last 30 days.".to_owned()
    } else {
        mine.join("\n")
    })
}

/// Stops the run `id`, or keeps it from starting when it waits for the service.
pub fn stop(root: &Path, id: &str, group: Group<'_>) -> Result<String, String> {
    let asked = || {
        runs::ask_stop(root, id)
            .map(|()| {
                format!(
                    "The run {id} stops at the service's next pass; its worktree stays, to look at."
                )
            })
            .map_err(|error| format!("The run {id} could not be stopped: {error}"))
    };
    match runs::load(root, id) {
        Ok(run) if runs_in(run.account.as_ref(), &run.node_accounts, &run.blueprint, group) => {
            return asked();
        }
        Ok(_) => return Err(no_run(id)),
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(format!("The run {id} could not be read: {error}"));
        }
        Err(_) => {}
    }
    if !waits(root, id, group) {
        return Err(no_run(id));
    }
    match fs::remove_file(launch::file(root, id)) {
        Ok(()) => Ok(format!("The run {id} had not started: it will not.")),
        // Taken by the service meanwhile.
        Err(error) if error.kind() == io::ErrorKind::NotFound => asked(),
        Err(error) => Err(format!(
            "The run {id} could not be kept from starting: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Field, Node};
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kindric-tool-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn blueprint(id: &str, name: &str, inputs: &[(&str, &str)]) -> Blueprint {
        Blueprint {
            id: id.into(),
            name: name.into(),
            description: "Triage an issue.".into(),
            nodes: vec![Node {
                id: "start".into(),
                title: "Start".into(),
                kind: Kind::Start {
                    inputs: inputs
                        .iter()
                        .map(|(name, description)| Field {
                            name: (*name).into(),
                            description: (*description).into(),
                        })
                        .collect(),
                    schedules: Vec::new(),
                    events: Vec::new(),
                },
                needs: Vec::new(),
                x: 0.0,
                y: 0.0,
            }],
            edges: Vec::new(),
        }
    }

    fn asked<'a>(workflow: &'a str, project: &'a Path) -> Asked<'a> {
        Asked {
            workflow,
            project,
            account: None,
            values: BTreeMap::from([("issue".into(), "42".into())]),
            session: "s1",
            group: None,
        }
    }

    #[test]
    fn workflows_are_listed_with_their_inputs_and_problems() {
        let folder = Folder::new("list");
        assert_eq!(
            list(&folder.0, None).expect("listed"),
            "No workflow yet: the user makes them in kindric's Workflows window."
        );
        store::save(
            &folder.0,
            &blueprint(
                "triage",
                "Triage",
                &[("issue", "Its number"), ("label", "")],
            ),
        )
        .expect("saved");
        let mut broken = blueprint("broken", "Broken", &[]);
        broken.nodes.clear();
        store::save(&folder.0, &broken).expect("saved");
        let listed = list(&folder.0, None).expect("listed");
        assert!(listed.starts_with("- Broken (id broken)\n  Triage an issue.\n  inputs: none\n  cannot run until the user fixes it:\n    "), "{listed}");
        assert!(
            listed.ends_with("- Triage (id triage)\n  Triage an issue.\n  inputs:\n    issue: Its number\n    label"),
            "{listed}"
        );
    }

    #[test]
    fn a_workflow_is_run_by_id_or_name_and_read_while_it_waits() {
        let folder = Folder::new("run");
        let project = folder.0.join("project");
        store::save(&folder.0, &blueprint("triage", "Triage", &[("issue", "")])).expect("saved");
        let said = run(&folder.0, asked("triage", &project), 100).expect("asked");
        assert_eq!(
            said,
            "The run triage-100 of « Triage » is asked, but kindric's workflow service is not \
             running: it starts with the user's session when kindric was installed with its \
             installer, or with `kindric flow-service`. It starts once the service runs. \
             stop_workflow triage-100 keeps it from starting."
        );
        let error = read(&folder.0, Some("triage-100"), "s1", &TimeZone::UTC, None).expect_err("waits");
        assert!(
            error.starts_with("The run triage-100 waits, and kindric's workflow service is not running"),
            "{error}"
        );
        assert_eq!(
            read(&folder.0, None, "s1", &TimeZone::UTC, None).expect("listed"),
            "- triage-100 of « Triage »: waits for the service, which is not running"
        );
        let service = lock::hold(&folder.0).expect("the service");
        let said = run(&folder.0, asked("TRIAGE", &project), 100).expect("asked");
        assert!(
            said.starts_with("The run triage-100-2 of « Triage » starts in a moment"),
            "{said}"
        );
        assert_eq!(
            read(&folder.0, None, "s1", &TimeZone::UTC, None).expect("listed"),
            "- triage-100-2 of « Triage »: waits for the service\n\
             - triage-100 of « Triage »: waits for the service"
        );
        assert_eq!(
            read(&folder.0, None, "s2", &TimeZone::UTC, None).expect("listed"),
            "You launched no run in the last 30 days."
        );
        let error = run(&folder.0, asked("other", &project), 100).expect_err("unknown");
        assert_eq!(
            error,
            "No workflow « other »: list_workflows gives their names and ids."
        );
        let mut wrong = asked("triage", &project);
        wrong.values.insert("nope".into(), "x".into());
        let error = run(&folder.0, wrong, 100).expect_err("unknown input");
        assert!(
            error.contains("« nope » is not an input of « Triage »"),
            "{error}"
        );
        let error = read(&folder.0, Some("triage-100"), "s1", &TimeZone::UTC, None).expect_err("waits");
        assert_eq!(
            error,
            "The run triage-100 waits for kindric's workflow service, which starts it at its next pass."
        );
        drop(service);
        assert_eq!(
            stop(&folder.0, "triage-100", None).expect("kept from starting"),
            "The run triage-100 had not started: it will not."
        );
        assert!(!launch::is_waiting(&folder.0, "triage-100"));
        assert!(
            stop(&folder.0, "triage-100", None)
                .expect_err("gone")
                .starts_with("No run triage-100")
        );
    }

    #[test]
    fn a_run_is_read_with_its_steps_and_listed_for_its_session() {
        let folder = Folder::new("read");
        let mut run = Run {
            id: "triage-100".into(),
            blueprint: blueprint("triage", "Triage", &[("issue", "")]),
            project: "/p".into(),
            account: Some("louis".into()),
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Session {
                session: "s1".into(),
            },
            values: BTreeMap::from([("issue".into(), "42".into())]),
            started: 0,
            ended: None,
            worktree: None,
            steps: Vec::new(),
        };
        let step = |node: &str, pass: u32, state: StepState| runs::Step {
            node: node.into(),
            pass,
            started: 0,
            seq: 0,
            state,
            gives: BTreeMap::new(),
            session: None,
            account: None,
            purpose: Purpose::Flow,
            branch: None,
            missing: None,
        };
        let mut start = step("start", 1, StepState::Done { at: 60, seq: 1 });
        start.gives.insert("issue".into(), "42".into());
        let mut fix = step(
            "fix",
            2,
            StepState::Waiting {
                until: 3600,
                why: "limit".into(),
            },
        );
        fix.session = Some("abc".into());
        run.steps = vec![start, fix];
        runs::save(&folder.0, &run).expect("saved");
        assert_eq!(
            read(&folder.0, Some("triage-100"), "s1", &TimeZone::UTC, None).expect("read"),
            "Run triage-100 of « Triage »: going.\n\
             Started by the session s1 at 1970-01-01 00:00, in /p.\n\
             Account: louis.\n\
             Inputs:\n  issue: 42\n\
             Steps:\n\
             - start: done at 1970-01-01 00:01\n  issue: 42\n\
             - fix (pass 2): waits until 1970-01-01 01:00: limit\n  session: abc"
        );
        assert_eq!(
            read(&folder.0, None, "s1", &TimeZone::UTC, None).expect("listed"),
            "- triage-100 of « Triage », started 1970-01-01 00:00: going"
        );
        assert_eq!(
            read(&folder.0, None, "s2", &TimeZone::UTC, None).expect("listed"),
            "You launched no run in the last 30 days."
        );
        assert!(
            stop(&folder.0, "triage-100", None)
                .expect("asked")
                .starts_with("The run triage-100 stops")
        );
        assert!(runs::stops_asked(&folder.0).expect("stops").len() == 1);
    }

    /// `blueprint` with an agent node on `account`.
    fn on(id: &str, account: Option<&str>) -> Blueprint {
        let mut blueprint = blueprint(id, id, &[]);
        blueprint.nodes.push(Node {
            id: "fix".into(),
            title: "Fix".into(),
            kind: Kind::Agent {
                agent: crate::blueprint::Agent::ClaudeCode,
                account: account.map(str::to_owned),
                prompt: "Fix it.".into(),
                gives: Vec::new(),
            },
            needs: Vec::new(),
            x: 0.0,
            y: 0.0,
        });
        blueprint.edges.push(crate::blueprint::Edge {
            from: "start".into(),
            to: "fix".into(),
            branch: None,
        });
        blueprint
    }

    #[test]
    fn a_closed_group_sees_runs_reads_and_stops_what_runs_on_its_accounts_alone() {
        let folder = Folder::new("group");
        let project = folder.0.join("project");
        for blueprint in [on("mine", Some("pro")), on("any", None), on("theirs", Some("louis"))] {
            store::save(&folder.0, &blueprint).expect("saved");
        }
        let members = ["pro".to_owned(), "joe".to_owned()];
        let group = Some(&members[..]);
        let listed = list(&folder.0, group).expect("listed");
        assert!(listed.contains("mine") && listed.contains("any"), "{listed}");
        assert!(!listed.contains("theirs"), "another's workflow is not even named: {listed}");
        assert!(list(&folder.0, None).expect("listed").contains("theirs"));

        let on_group = |workflow, account: &str| Asked {
            account: Some(account.to_owned()),
            values: BTreeMap::new(),
            group,
            ..asked(workflow, &project)
        };
        assert!(run(&folder.0, on_group("theirs", "pro"), 100).expect_err("hidden").starts_with("No workflow « theirs »"));
        assert_eq!(
            run(&folder.0, on_group("any", "louis"), 100).expect_err("out of the group"),
            "A session of a closed group runs a workflow on an account of its group."
        );
        run(&folder.0, on_group("any", "joe"), 100).expect("asked");
        assert!(read(&folder.0, Some("any-100"), "s1", &TimeZone::UTC, group).expect_err("waits").contains("waits"));

        // Launched by the user, on accounts out of the group.
        let mut louis = Asked { account: Some("louis".to_owned()), values: BTreeMap::new(), ..asked("theirs", &project) };
        louis.session = "s2";
        run(&folder.0, louis, 200).expect("asked");
        for error in [
            read(&folder.0, Some("theirs-200"), "s1", &TimeZone::UTC, group).expect_err("hidden"),
            stop(&folder.0, "theirs-200", group).expect_err("hidden"),
        ] {
            assert!(error.starts_with("No run theirs-200"), "{error}");
        }
        assert!(launch::is_waiting(&folder.0, "theirs-200"), "left as it was");

        // A run of the group whose node was put on another account by hand.
        let mut moved = Run {
            id: "mine-300".into(),
            blueprint: on("mine", Some("pro")),
            project: "/p".into(),
            account: Some("pro".into()),
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: BTreeMap::new(),
            started: 0,
            ended: None,
            worktree: None,
            steps: Vec::new(),
        };
        runs::save(&folder.0, &moved).expect("saved");
        assert!(read(&folder.0, Some("mine-300"), "s1", &TimeZone::UTC, group).expect("read").contains("Account: pro."));
        moved.node_accounts.insert("fix".into(), "louis".into());
        runs::save(&folder.0, &moved).expect("saved");
        assert!(stop(&folder.0, "mine-300", group).expect_err("hidden").starts_with("No run mine-300"));
        assert!(runs::stops_asked(&folder.0).expect("stops").is_empty());
        assert_eq!(
            stop(&folder.0, "any-100", group).expect("kept from starting"),
            "The run any-100 had not started: it will not."
        );
    }
}
