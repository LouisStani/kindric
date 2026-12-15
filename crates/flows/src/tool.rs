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
use crate::store;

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

/// The workflows: name, id, what they do, their inputs and what keeps them from running.
pub fn list(root: &Path) -> Result<String, String> {
    let (blueprints, unreadable) =
        store::list(root).map_err(|error| format!("The workflows could not be listed: {error}"))?;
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
fn find(root: &Path, workflow: &str) -> Result<Blueprint, String> {
    let (blueprints, _) =
        store::list(root).map_err(|error| format!("The workflows could not be listed: {error}"))?;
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
}

/// Asks the service to run a workflow for a session; says the run's id at once.
pub fn run(root: &Path, asked: Asked<'_>, now: i64) -> Result<String, String> {
    let blueprint = find(root, asked.workflow)?;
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
) -> Result<String, String> {
    let Some(id) = id else {
        return launched_by(root, session, zone);
    };
    let run = match runs::load(root, id) {
        Ok(run) => run,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(if launch::is_waiting(root, id) && lock::service_runs(root) {
                format!(
                    "The run {id} waits for kindric's workflow service, which starts it at its next \
                     pass."
                )
            } else if launch::is_waiting(root, id) {
                format!("The run {id} waits, and {NO_SERVICE}")
            } else {
                format!("No run {id}: read_run without an id lists the runs you launched.")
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
pub fn read_here(root: &Path, id: Option<&str>, session: &str) -> Result<String, String> {
    read(root, id, session, &TimeZone::system())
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
pub fn stop(root: &Path, id: &str) -> Result<String, String> {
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
        Ok(_) => return asked(),
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(format!("The run {id} could not be read: {error}"));
        }
        Err(_) => {}
    }
    if !launch::is_waiting(root, id) {
        return Err(format!(
            "No run {id}: read_run without an id lists the runs you launched."
        ));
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
        }
    }

    #[test]
    fn workflows_are_listed_with_their_inputs_and_problems() {
        let folder = Folder::new("list");
        assert_eq!(
            list(&folder.0).expect("listed"),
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
        let listed = list(&folder.0).expect("listed");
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
        let error = read(&folder.0, Some("triage-100"), "s1", &TimeZone::UTC).expect_err("waits");
        assert!(
            error.starts_with("The run triage-100 waits, and kindric's workflow service is not running"),
            "{error}"
        );
        assert_eq!(
            read(&folder.0, None, "s1", &TimeZone::UTC).expect("listed"),
            "- triage-100 of « Triage »: waits for the service, which is not running"
        );
        let service = lock::hold(&folder.0).expect("the service");
        let said = run(&folder.0, asked("TRIAGE", &project), 100).expect("asked");
        assert!(
            said.starts_with("The run triage-100-2 of « Triage » starts in a moment"),
            "{said}"
        );
        assert_eq!(
            read(&folder.0, None, "s1", &TimeZone::UTC).expect("listed"),
            "- triage-100-2 of « Triage »: waits for the service\n\
             - triage-100 of « Triage »: waits for the service"
        );
        assert_eq!(
            read(&folder.0, None, "s2", &TimeZone::UTC).expect("listed"),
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
        let error = read(&folder.0, Some("triage-100"), "s1", &TimeZone::UTC).expect_err("waits");
        assert_eq!(
            error,
            "The run triage-100 waits for kindric's workflow service, which starts it at its next pass."
        );
        drop(service);
        assert_eq!(
            stop(&folder.0, "triage-100").expect("kept from starting"),
            "The run triage-100 had not started: it will not."
        );
        assert!(!launch::is_waiting(&folder.0, "triage-100"));
        assert!(
            stop(&folder.0, "triage-100")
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
            read(&folder.0, Some("triage-100"), "s1", &TimeZone::UTC).expect("read"),
            "Run triage-100 of « Triage »: going.\n\
             Started by the session s1 at 1970-01-01 00:00, in /p.\n\
             Account: louis.\n\
             Inputs:\n  issue: 42\n\
             Steps:\n\
             - start: done at 1970-01-01 00:01\n  issue: 42\n\
             - fix (pass 2): waits until 1970-01-01 01:00: limit\n  session: abc"
        );
        assert_eq!(
            read(&folder.0, None, "s1", &TimeZone::UTC).expect("listed"),
            "- triage-100 of « Triage », started 1970-01-01 00:00: going"
        );
        assert_eq!(
            read(&folder.0, None, "s2", &TimeZone::UTC).expect("listed"),
            "You launched no run in the last 30 days."
        );
        assert!(
            stop(&folder.0, "triage-100")
                .expect("asked")
                .starts_with("The run triage-100 stops")
        );
        assert!(runs::stops_asked(&folder.0).expect("stops").len() == 1);
    }
}
