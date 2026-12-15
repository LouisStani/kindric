//! One step of a run, from its start to its end: the node does its work and says what it gave.
//! Nothing here fails: what goes wrong with a command or a request is what it gives (see
//! `exec`), and an agent that cannot do its turn makes the step wait, then run again: until the
//! account's reset when it reached its limit, a few minutes when it broke.

use std::collections::BTreeMap;
use std::path::Path;

use crate::agent::{self, Ended};
use crate::blueprint::{Agent, Branch, Commit, Kind, Node, PullRequest};
use crate::engine::{self, Outcome};
use crate::exec::{self, Secrets};
use crate::git;
use crate::runs::{Run, Step, StepState};
use crate::stop::Stop;

/// How long a step waits when its agent could not do its turn, before it tries again.
pub const BROKE_WAIT_SECONDS: i64 = 5 * 60;
/// How long a step waits for an account at its limit when its reset is not known.
pub const UNKNOWN_RESET_WAIT_SECONDS: i64 = 30 * 60;

/// One turn of an agent, for the caller to run with the account's launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn<'a> {
    pub agent: Agent,
    pub account: Option<&'a str>,
    /// Where the agent starts.
    pub folder: &'a Path,
    /// The only place it writes in.
    pub writable: &'a Path,
    /// The node's session in this run, resumed.
    pub session: Option<&'a str>,
    pub message: &'a str,
    /// Asked when the run is stopped: the agent is killed with all it started.
    pub stop: &'a Stop,
}

/// What a step needs from the world, given by the service.
pub struct Context<'a> {
    pub secrets: Secrets<'a>,
    pub turn: &'a dyn Fn(&Turn) -> Ended,
    pub notify: &'a dyn Fn(&str, &str) -> Result<(), String>,
    /// When the account's limit resets, in seconds since the Unix epoch, when it is known.
    pub reset_of: &'a dyn Fn(Option<&str>) -> Option<i64>,
    /// Seconds since the Unix epoch.
    pub now: &'a dyn Fn() -> i64,
    /// The run's stop, that kills what its steps started.
    pub stop: &'a Stop,
    /// The GitHub CLI, that opens pull requests.
    pub gh: &'a str,
}

/// How a step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    Ended {
        outcome: Outcome,
        /// The agent's session, to keep for its next turn in this run.
        session: Option<String>,
    },
    /// The step runs again at `until`.
    Wait {
        until: i64,
        why: String,
        session: Option<String>,
    },
}

/// Runs the step `index` of `run`, already begun, to its end.
pub fn run(run: &Run, index: usize, context: &Context) -> Done {
    let Some(step) = run.steps.get(index) else {
        return ended(Outcome::Gave(BTreeMap::new()));
    };
    let Some(node) = run.blueprint.node(&step.node) else {
        return ended(Outcome::Gave(BTreeMap::new()));
    };
    let fields = engine::fields(run);
    let folder = Path::new(run.folder());
    let outcome = match &node.kind {
        Kind::Start { inputs, .. } => Outcome::Gave(
            inputs
                .iter()
                .map(|input| {
                    let value = run.values.get(&input.name).cloned().unwrap_or_default();
                    (input.name.clone(), value)
                })
                .collect(),
        ),
        Kind::Condition { test } => Outcome::Took(if engine::holds(test, &fields) {
            Branch::Yes
        } else {
            Branch::No
        }),
        Kind::Command { command } => Outcome::Gave(run_command(
            node,
            command,
            &fields,
            context.secrets,
            folder,
            context.stop,
        )),
        Kind::Api { .. } => Outcome::Gave(match exec::request(node, &fields, context.secrets) {
            Ok(Some(request)) => exec::send(&request),
            Ok(None) => BTreeMap::new(),
            Err(why) => exec::could_not_run(node, &why),
        }),
        Kind::Notify { heading, body } => {
            let no_secret = |name: &str| {
                Err(std::io::Error::other(format!(
                    "a notification cannot show the secret « {name} »"
                )))
            };
            // A notification that cannot be shown changes nothing else for the run: it says why.
            let shown = exec::fill(heading, &fields, &no_secret)
                .and_then(|title| Ok((title, exec::fill(body, &fields, &no_secret)?)))
                .and_then(|(title, body)| (context.notify)(&title, &body));
            let error = shown.err().unwrap_or_default();
            Outcome::Gave(BTreeMap::from([("error".to_owned(), error)]))
        }
        Kind::Git {
            commit,
            push,
            pull_request,
        } => Outcome::Gave(run_git(
            run,
            node,
            commit.as_ref(),
            *push,
            pull_request.as_ref(),
            &fields,
            context,
        )),
        Kind::Agent { agent, .. } => {
            return run_agent(run, step, node, *agent, &fields, context);
        }
    };
    ended(outcome)
}

/// Records in `run` how the step `index` ended: its agent's session, then its outcome, or the
/// time it runs again.
pub fn record(run: &mut Run, index: usize, now: i64, done: Done) {
    let (Done::Ended { session, .. } | Done::Wait { session, .. }) = &done;
    if let (Some(step), Some(session)) = (run.steps.get_mut(index), session) {
        step.session = Some(session.clone());
    }
    match done {
        Done::Ended { outcome, .. } => engine::finish(run, index, now, outcome),
        Done::Wait { until, why, .. } => {
            if let Some(step) = run.steps.get_mut(index) {
                step.state = StepState::Waiting { until, why };
            }
        }
    }
}

/// The steps of `run` that waited and are due at `now`: they run again, as they were begun.
pub fn due(run: &Run, now: i64) -> Vec<usize> {
    run.steps
        .iter()
        .enumerate()
        .filter(|(_, step)| matches!(step.state, StepState::Waiting { until, .. } if until <= now))
        .map(|(index, _)| index)
        .collect()
}

fn ended(outcome: Outcome) -> Done {
    Done::Ended {
        outcome,
        session: None,
    }
}

fn run_command(
    node: &Node,
    text: &str,
    fields: &BTreeMap<String, String>,
    secrets: Secrets,
    folder: &Path,
    stop: &Stop,
) -> BTreeMap<String, String> {
    let mut command = match exec::command(text, &node.needs, fields, secrets, folder) {
        Ok(command) => command,
        Err(why) => return exec::could_not_run(node, &why),
    };
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let output = stop
        .spawn(&mut command)
        .and_then(|(child, _watched)| child.wait_with_output());
    match output {
        Ok(output) => exec::command_gives(output.status.code(), &output.stdout, &output.stderr),
        Err(error) => exec::could_not_run(
            node,
            &format!(
                "The command could not start in {}: {error}",
                folder.display()
            ),
        ),
    }
}

fn run_git(
    run: &Run,
    node: &Node,
    commit: Option<&Commit>,
    push: bool,
    pull_request: Option<&PullRequest>,
    fields: &BTreeMap<String, String>,
    context: &Context,
) -> BTreeMap<String, String> {
    let Some(worktree) = &run.worktree else {
        return exec::could_not_run(
            node,
            &format!(
                "{} is in no git repository: the run has no branch to commit on.",
                run.project
            ),
        );
    };
    let no_secret = |name: &str| {
        Err(std::io::Error::other(format!(
            "a commit or a pull request cannot hold the secret « {name} »"
        )))
    };
    let fill = |text: &str| exec::fill(text, fields, &no_secret);
    let filled = (|| -> Result<git::Work, String> {
        Ok(git::Work {
            message: commit.map(|commit| fill(&commit.message)).transpose()?,
            push,
            pull_request: match pull_request {
                Some(asked) => Some((fill(&asked.title)?, fill(&asked.body)?)),
                None => None,
            },
        })
    })();
    match filled {
        Ok(work) => git::run(
            &work,
            git::Place {
                worktree: Path::new(&worktree.path),
                branch: &worktree.branch,
                project: Path::new(&run.project),
            },
            context.gh,
            context.stop,
        ),
        Err(why) => exec::could_not_run(node, &why),
    }
}

fn run_agent(
    run: &Run,
    step: &Step,
    node: &Node,
    agent: Agent,
    fields: &BTreeMap<String, String>,
    context: &Context,
) -> Done {
    let account = step.account.clone().or_else(|| run.account_for(&node.id));
    // The node's own session in this run: it goes on where it was.
    let session = run
        .steps
        .iter()
        .rev()
        .filter(|earlier| earlier.node == node.id)
        .find_map(|earlier| earlier.session.clone());
    let message = match agent::message(&run.blueprint, node, &step.purpose, fields) {
        Ok(message) => message,
        Err(_) => return ended(agent::read_what_is_there(node, "")),
    };
    let folder = Path::new(run.folder());
    let writable = Path::new(run.worktree.as_ref().map_or(&run.project, |w| &w.path));
    let turn = |session: Option<&str>, message: &str| {
        (context.turn)(&Turn {
            agent,
            account: account.as_deref(),
            folder,
            writable,
            session,
            message,
            stop: context.stop,
        })
    };
    let (session, reply) = match turn(session.as_deref(), &message) {
        Ended::Replied { session, reply } => (session, reply),
        other => return wait(other, account.as_deref(), context),
    };
    let problem = match agent::read_reply(node, &reply) {
        Ok(outcome) => {
            return Done::Ended {
                outcome,
                session: Some(session),
            };
        }
        Err(problem) => problem,
    };
    // Asked once more for its block; what it still does not give is empty.
    let again = match agent::ask_for_block(node, &problem) {
        Ok(again) => again,
        Err(_) => {
            return Done::Ended {
                outcome: agent::read_what_is_there(node, &reply),
                session: Some(session),
            };
        }
    };
    match turn(Some(&session), &again) {
        Ended::Replied { session, reply } => Done::Ended {
            outcome: agent::read_reply(node, &reply)
                .unwrap_or_else(|_| agent::read_what_is_there(node, &reply)),
            session: Some(session),
        },
        other => wait(other, account.as_deref(), context),
    }
}

/// The wait of a turn that did not end with a reply.
fn wait(ended: Ended, account: Option<&str>, context: &Context) -> Done {
    let now = (context.now)();
    match ended {
        Ended::Limited { session, message } => Done::Wait {
            until: (context.reset_of)(account)
                .filter(|reset| *reset > now)
                .unwrap_or(now + UNKNOWN_RESET_WAIT_SECONDS),
            why: message,
            session,
        },
        Ended::Broke { session, message } => Done::Wait {
            until: now + BROKE_WAIT_SECONDS,
            why: message,
            session,
        },
        Ended::Replied { session, .. } => Done::Wait {
            until: now,
            why: String::new(),
            session: Some(session),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::blueprint::{Blueprint, Edge, Field, Need, Op, Test};
    use crate::runs::{Purpose, StartedBy};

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

    fn agent_node(gives: &[&str]) -> Node {
        node(
            "a",
            Kind::Agent {
                agent: Agent::Codex,
                account: Some("work".into()),
                prompt: "Do it with {x}.".into(),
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

    fn step(node: &str, seq: u64, session: Option<&str>, done: bool) -> Step {
        Step {
            node: node.into(),
            pass: 1,
            started: 0,
            seq,
            state: if done {
                StepState::Done {
                    at: 0,
                    seq: seq + 1,
                }
            } else {
                StepState::Running
            },
            gives: if node == "x" {
                BTreeMap::from([("x".into(), "7".into())])
            } else {
                BTreeMap::new()
            },
            session: session.map(str::to_owned),
            account: None,
            purpose: Purpose::Flow,
            branch: None,
            missing: None,
        }
    }

    /// A run whose last step, of `last`, has begun; `x` gave 7 before it.
    fn run_of(last: Node, folder: &Path) -> Run {
        let id = last.id.clone();
        let x = node(
            "x",
            Kind::Command {
                command: String::new(),
            },
        );
        Run {
            id: "r".into(),
            blueprint: Blueprint {
                id: "b".into(),
                name: "B".into(),
                description: String::new(),
                nodes: vec![
                    node(
                        "start",
                        Kind::Start {
                            inputs: vec![
                                Field {
                                    name: "topic".into(),
                                    description: String::new(),
                                },
                                Field {
                                    name: "other".into(),
                                    description: String::new(),
                                },
                            ],
                            schedules: Vec::new(),
                            events: Vec::new(),
                        },
                    ),
                    x,
                    last,
                ],
                edges: vec![Edge {
                    from: "x".into(),
                    to: id.clone(),
                    branch: None,
                }],
            },
            project: folder.display().to_string(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: BTreeMap::from([("topic".into(), "rust".into())]),
            started: 0,
            ended: None,
            worktree: None,
            steps: vec![step("x", 1, None, true), step(&id, 3, None, false)],
        }
    }

    fn last(run: &Run) -> usize {
        run.steps.len() - 1
    }

    /// A turn as the fake agent saw it: agent, account, session, message.
    type TurnSeen = (Agent, Option<String>, Option<String>, String);

    struct World {
        turns: RefCell<Vec<TurnSeen>>,
        replies: RefCell<Vec<Ended>>,
        shown: RefCell<Vec<(String, String)>>,
        reset: Option<i64>,
    }

    impl World {
        fn new(replies: Vec<Ended>) -> Self {
            Self {
                turns: RefCell::new(Vec::new()),
                replies: RefCell::new(replies),
                shown: RefCell::new(Vec::new()),
                reset: None,
            }
        }

        fn run(&self, run: &Run) -> Done {
            let no_secret = |_: &str| Ok(None);
            let turn = |turn: &Turn| {
                self.turns.borrow_mut().push((
                    turn.agent,
                    turn.account.map(str::to_owned),
                    turn.session.map(str::to_owned),
                    turn.message.to_owned(),
                ));
                self.replies.borrow_mut().remove(0)
            };
            let notify = |title: &str, body: &str| {
                if title == "unseen" {
                    return Err("no notification service".to_owned());
                }
                self.shown.borrow_mut().push((title.into(), body.into()));
                Ok(())
            };
            let reset = |_: Option<&str>| self.reset;
            let now = || 1_000;
            super::run(
                run,
                last(run),
                &Context {
                    secrets: &no_secret,
                    turn: &turn,
                    notify: &notify,
                    reset_of: &reset,
                    now: &now,
                    stop: &Stop::default(),
                    gh: "kindric-no-such-gh",
                },
            )
        }
    }

    fn replied(session: &str, reply: &str) -> Ended {
        Ended::Replied {
            session: session.into(),
            reply: reply.into(),
        }
    }

    fn gave(pairs: &[(&str, &str)]) -> Outcome {
        Outcome::Gave(
            pairs
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect(),
        )
    }

    fn here() -> std::path::PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn start_gives_its_inputs_and_an_empty_one_for_a_value_not_given() {
        let mut run = run_of(
            node(
                "y",
                Kind::Notify {
                    heading: String::new(),
                    body: String::new(),
                },
            ),
            &here(),
        );
        run.steps.push(step("start", 5, None, false));
        assert_eq!(
            World::new(Vec::new()).run(&run),
            ended(gave(&[("other", ""), ("topic", "rust")]))
        );
    }

    #[test]
    fn a_condition_answers_with_the_values_given() {
        let test = |value: &str| {
            node(
                "if",
                Kind::Condition {
                    test: Test {
                        field: "x".into(),
                        op: Op::Equals,
                        value: value.into(),
                    },
                },
            )
        };
        let world = World::new(Vec::new());
        assert_eq!(
            world.run(&run_of(test("7"), &here())),
            ended(Outcome::Took(Branch::Yes))
        );
        assert_eq!(
            world.run(&run_of(test("8"), &here())),
            ended(Outcome::Took(Branch::No))
        );
    }

    #[test]
    fn a_command_runs_in_the_run_folder_with_its_values() {
        let text = if cfg!(windows) {
            "Write-Output \"$env:KINDRIC_X $(Split-Path -Leaf (Get-Location))\"; exit 3"
        } else {
            "echo \"$KINDRIC_X $(basename \"$PWD\")\"; exit 3"
        };
        let mut command = node(
            "c",
            Kind::Command {
                command: text.into(),
            },
        );
        command.needs.push(Need {
            name: "x".into(),
            optional: false,
        });
        let folder = std::env::temp_dir().join(format!("kindric-step-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let done = World::new(Vec::new()).run(&run_of(command, &folder));
        std::fs::remove_dir(&folder).expect("clean");
        let name = folder
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            done,
            ended(gave(&[
                ("exit_code", "3"),
                ("output", &format!("7 {name}{}", if cfg!(windows) { "\r\n" } else { "\n" }))
            ]))
        );
    }

    #[test]
    fn a_command_that_cannot_be_made_gives_why() {
        let command = node(
            "c",
            Kind::Command {
                command: "echo {secret.token}".into(),
            },
        );
        let Done::Ended {
            outcome: Outcome::Gave(gives),
            ..
        } = World::new(Vec::new()).run(&run_of(command, &here()))
        else {
            panic!("ended");
        };
        assert_eq!(gives["exit_code"], "-1");
        assert!(gives["output"].contains("token"), "{gives:?}");
    }

    #[test]
    fn a_notification_shows_the_values_and_gives_no_error() {
        let notify = node(
            "n",
            Kind::Notify {
                heading: "Done {x}".into(),
                body: "topic {topic}".into(),
            },
        );
        let world = World::new(Vec::new());
        assert_eq!(world.run(&run_of(notify, &here())), ended(gave(&[("error", "")])));
        assert_eq!(*world.shown.borrow(), [("Done 7".into(), "topic ".into())]);
    }

    #[test]
    fn a_notification_not_shown_gives_why() {
        let notify = |heading: &str| {
            node(
                "n",
                Kind::Notify {
                    heading: heading.into(),
                    body: String::new(),
                },
            )
        };
        let world = World::new(Vec::new());
        assert_eq!(
            world.run(&run_of(notify("unseen"), &here())),
            ended(gave(&[("error", "no notification service")]))
        );
        let Done::Ended {
            outcome: Outcome::Gave(gives),
            ..
        } = world.run(&run_of(notify("{secret.token}"), &here()))
        else {
            panic!("ended");
        };
        assert!(gives["error"].contains("cannot show the secret « token »"), "{gives:?}");
        assert!(world.shown.borrow().is_empty());
    }

    fn git_node(message: &str) -> Node {
        node(
            "g",
            Kind::Git {
                commit: Some(Commit {
                    message: message.into(),
                }),
                push: true,
                pull_request: None,
            },
        )
    }

    fn gave_by(done: Done) -> BTreeMap<String, String> {
        let Done::Ended {
            outcome: Outcome::Gave(gives),
            ..
        } = done
        else {
            panic!("ended: {done:?}");
        };
        gives
    }

    #[test]
    fn a_git_node_commits_on_the_run_s_branch_with_its_values_and_pushes_it() {
        let repo = crate::git::tests::repo("step");
        std::fs::write(repo.worktree.join("a.txt"), "two\n").expect("write");
        let mut run = run_of(git_node("Fix {x}"), &repo.worktree);
        run.project = repo.project.display().to_string();
        run.worktree = Some(crate::runs::Worktree {
            path: repo.worktree.display().to_string(),
            folder: repo.worktree.display().to_string(),
            branch: "flow/run".into(),
        });
        let gives = gave_by(World::new(Vec::new()).run(&run));
        assert_eq!(gives["error"], "", "{gives:?}");
        assert_eq!(gives["branch"], "flow/run");
        let setup = crate::git::tests::setup;
        assert_eq!(
            setup(&repo.worktree, &["log", "-1", "--format=%s"]),
            "Fix 7"
        );
        assert_eq!(
            setup(&repo.remote, &["rev-parse", "flow/run"]),
            gives["commit"]
        );
    }

    #[test]
    fn a_git_node_out_of_a_repository_or_with_a_secret_says_why() {
        let gives = gave_by(World::new(Vec::new()).run(&run_of(git_node("Fix {x}"), &here())));
        assert!(gives["error"].contains("no git repository"), "{gives:?}");
        assert_eq!(gives["commit"], "");
        let mut run = run_of(git_node("Fix {secret.token}"), &here());
        run.worktree = Some(crate::runs::Worktree {
            path: "/nowhere".into(),
            folder: "/nowhere".into(),
            branch: "flow/run".into(),
        });
        let gives = gave_by(World::new(Vec::new()).run(&run));
        assert!(gives["error"].contains("secret « token »"), "{gives:?}");
    }

    #[test]
    fn an_agent_gives_its_fields_and_keeps_its_session() {
        let world = World::new(vec![replied("s1", "Done.\n```json\n{\"y\": \"8\"}\n```")]);
        let mut run = run_of(agent_node(&["y"]), &here());
        // An earlier pass of the node in this run: its session goes on.
        run.steps.insert(1, step("a", 2, Some("s0"), true));
        run.steps[2].seq = 4;
        assert_eq!(
            world.run(&run),
            Done::Ended {
                outcome: gave(&[("y", "8")]),
                session: Some("s1".into()),
            }
        );
        let turns = world.turns.borrow();
        let (agent, account, session, message) = &turns[0];
        assert_eq!(*agent, Agent::Codex);
        assert_eq!(account.as_deref(), Some("work"));
        assert_eq!(session.as_deref(), Some("s0"));
        assert!(message.starts_with("Do it with 7."), "{message}");
    }

    #[test]
    fn an_agent_is_asked_once_more_for_its_block_then_what_lacks_is_empty() {
        let world = World::new(vec![
            replied("s1", "I did it."),
            replied("s1", "```json\n{\"y\": \"8\"}\n```"),
        ]);
        let run = run_of(agent_node(&["y", "z"]), &here());
        assert_eq!(
            world.run(&run),
            Done::Ended {
                outcome: gave(&[("y", "8"), ("z", "")]),
                session: Some("s1".into()),
            }
        );
        let turns = world.turns.borrow();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[1].2.as_deref(), Some("s1"));
        assert!(
            turns[1].3.starts_with("Your last reply has no JSON block"),
            "{}",
            turns[1].3
        );
    }

    #[test]
    fn an_agent_at_its_limit_waits_for_the_reset_and_a_broken_one_a_few_minutes() {
        let limited = || Ended::Limited {
            session: Some("s1".into()),
            message: "limit".into(),
        };
        let run = run_of(agent_node(&["y"]), &here());
        let mut world = World::new(vec![limited()]);
        world.reset = Some(5_000);
        assert_eq!(
            world.run(&run),
            Done::Wait {
                until: 5_000,
                why: "limit".into(),
                session: Some("s1".into()),
            }
        );
        // A reset passed already, or not known.
        world = World::new(vec![limited()]);
        world.reset = Some(500);
        assert!(
            matches!(world.run(&run), Done::Wait { until, .. } if until == 1_000 + UNKNOWN_RESET_WAIT_SECONDS)
        );
        let world = World::new(vec![Ended::Broke {
            session: None,
            message: "no codex".into(),
        }]);
        assert_eq!(
            world.run(&run),
            Done::Wait {
                until: 1_000 + BROKE_WAIT_SECONDS,
                why: "no codex".into(),
                session: None,
            }
        );
    }

    #[test]
    fn an_agent_that_lacks_something_says_it() {
        let world = World::new(vec![replied(
            "s1",
            "```json\n{\"missing\": {\"fields\": [\"x\"], \"ask\": \"the log\"}}\n```",
        )]);
        let Done::Ended {
            outcome: Outcome::Lacked(missing),
            ..
        } = world.run(&run_of(agent_node(&["y"]), &here()))
        else {
            panic!("lacked");
        };
        assert_eq!(missing.ask, "the log");
    }

    #[test]
    fn a_step_that_waits_is_due_at_its_time_then_ends_with_its_session() {
        let mut run = run_of(agent_node(&["y"]), &here());
        let index = last(&run);
        record(
            &mut run,
            index,
            1_000,
            Done::Wait {
                until: 2_000,
                why: "limit".into(),
                session: Some("s1".into()),
            },
        );
        assert_eq!(run.steps[index].session.as_deref(), Some("s1"));
        assert!(due(&run, 1_999).is_empty());
        assert_eq!(due(&run, 2_000), [index]);
        record(&mut run, index, 2_100, ended(gave(&[("y", "8")])));
        assert!(matches!(
            run.steps[index].state,
            StepState::Done { at: 2_100, .. }
        ));
        assert_eq!(run.steps[index].session.as_deref(), Some("s1"));
        assert_eq!(run.steps[index].gives["y"], "8");
        assert!(due(&run, 9_000).is_empty());
    }
}
