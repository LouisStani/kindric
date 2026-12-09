//! Runs one pass of a workflow: starts what the engine says can start, the tools in threads and the
//! agent blocks in sessions, and gives the engine back what they return (decisions 739, 744). The
//! sessions themselves are the caller's (`Sessions`): the desktop app starts them and types into
//! them; tests use a fake.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde_json::{Map, Value};

use crate::workflow::{Kind, Run, Start, State, Workflow};
use crate::workflow_output::{self, Assignment};
use crate::workflow_tools;

/// A session that has just been started or told its task may look at rest for a moment: it is not
/// taken for one that stopped without its output before this.
pub const GRACE: Duration = Duration::from_secs(30);

/// The sessions of the agent blocks.
pub trait Sessions {
    /// Starts a session on `account` (the project's when None) in `directory`, named `name`, and
    /// gives it `prompt`. An id of the session that `tell` and `is_working` understand: the
    /// output comes back by the ticket in the prompt, never by this id.
    fn start(&self, account: Option<&str>, directory: &str, name: &str, prompt: &str) -> Result<String, String>;
    /// Gives `prompt` to a session that ran the block before: a loop sent the work back.
    fn tell(&self, session: &str, prompt: &str) -> Result<(), String>;
    /// Whether the session is still at work on its turn; at rest or gone, it stopped.
    fn is_working(&self, session: &str) -> bool;
}

struct Agent {
    session: String,
    /// What the session gives its output with, for this turn only.
    ticket: String,
    since: Instant,
}

pub struct Runner {
    pub id: String,
    run: Run,
    root: PathBuf,
    home: PathBuf,
    /// The session of each agent block, kept for the whole pass (decision 744).
    sessions: BTreeMap<String, String>,
    running: BTreeMap<String, Agent>,
    done_tools: mpsc::Receiver<ToolResult>,
    send_tools: mpsc::Sender<ToolResult>,
}

/// What the user says to a pass.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(tag = "action", content = "block", rename_all = "snake_case")]
pub enum Answer {
    /// Run again the block that could not run.
    Retry(String),
    /// Go on without the block that could not run.
    Skip(String),
    /// Let the block that ran its max run as many times again.
    AllowMore(String),
    Stop,
}

/// A tool block and what it gave.
type ToolResult = (String, Result<Map<String, Value>, String>);

impl Runner {
    /// A pass of `workflow` from `input`; `root` is the workflows folder of kindric's data.
    pub fn new(id: &str, workflow: Workflow, input: &str, root: &Path, home: &Path) -> Result<Self, Vec<String>> {
        let run = Run::new(workflow, input)?;
        let (send_tools, done_tools) = mpsc::channel();
        Ok(Self {
            id: id.to_string(),
            run,
            root: root.to_path_buf(),
            home: home.to_path_buf(),
            sessions: BTreeMap::new(),
            running: BTreeMap::new(),
            done_tools,
            send_tools,
        })
    }

    pub fn run(&self) -> &Run {
        &self.run
    }

    /// The session that runs or ran each agent block.
    pub fn sessions(&self) -> &BTreeMap<String, String> {
        &self.sessions
    }

    /// One turn: takes what tools and sessions gave, then starts what can start. Returns the
    /// problems met, each one a sentence; the pass itself says it waits for the user through
    /// `run().state()`.
    pub fn step(&mut self, sessions: &dyn Sessions) -> Vec<String> {
        let mut problems = Vec::new();
        while let Ok((block, result)) = self.done_tools.try_recv() {
            if let Err(problem) = self.run.finished(&block, result) {
                problems.push(problem);
            }
        }
        self.take_outputs(sessions, &mut problems);
        if matches!(self.run.state(), State::Working) {
            for start in self.run.next_starts() {
                if let Err(problem) = self.start(start, sessions) {
                    problems.push(problem);
                }
            }
        }
        if let Err(error) = self.save() {
            problems.push(format!("cannot save the pass {}: {error}", self.id));
        }
        problems
    }

    fn take_outputs(&mut self, sessions: &dyn Sessions, problems: &mut Vec<String>) {
        let blocks: Vec<String> = self.running.keys().cloned().collect();
        for block in blocks {
            let Some(agent) = self.running.get(&block) else {
                continue;
            };
            let result = match workflow_output::take(&self.root, &self.id, &block) {
                Ok(Some(output)) => Ok(output),
                Ok(None) if agent.since.elapsed() < GRACE || sessions.is_working(&agent.session) => continue,
                Ok(None) => Err(format!("its session stopped without giving its output ({})", agent.session)),
                Err(error) => Err(format!("kindric could not read the output it gave: {error}")),
            };
            if let Some(agent) = self.running.remove(&block) {
                // A late call with this turn's ticket must not count for the next one.
                if let Err(error) = workflow_output::revoke(&self.root, &agent.ticket) {
                    problems.push(format!("cannot take back the ticket of « {block} »: {error}"));
                }
            }
            if let Err(problem) = self.run.finished(&block, result) {
                problems.push(problem);
            }
        }
    }

    fn start(&mut self, start: Start, sessions: &dyn Sessions) -> Result<(), String> {
        let Kind::Agent { account, agent, directory, prompt, output } = &start.kind else {
            let send = self.send_tools.clone();
            let home = self.home.clone();
            thread::spawn(move || {
                let result = workflow_tools::run(&start, &home, workflow_tools::TIMEOUT);
                // The runner gone, nobody waits for the result.
                let _ = send.send((start.block, result));
            });
            return Ok(());
        };
        // The ticket exists before the session reads it: a quick answer finds it (decision 749).
        let ticket = workflow_output::new_ticket();
        let assignment = Assignment { run: self.id.clone(), block: start.block.clone(), fields: output.clone() };
        if let Err(error) = workflow_output::assign(&self.root, &ticket, &assignment) {
            return self.run.finished(&start.block, Err(format!("kindric could not write the ticket of this turn: {error}")));
        }
        let hand_over = agent.as_ref().map(|agent| format!("Hand this task to the agent `{agent}`, then give its result.\n\n")).unwrap_or_default();
        let task = format!("{hand_over}{prompt}\n\n{}", workflow_output::instructions(&ticket, output));
        let told = match self.sessions.get(&start.block) {
            Some(session) => sessions.tell(session, &task).map(|()| session.clone()),
            None => {
                let name = format!("{} · {}", self.run.workflow().name, start.block);
                sessions.start(account.as_deref(), directory, &name, &task)
            }
        };
        let session = match told {
            Ok(session) => session,
            Err(reason) => {
                // Revoking a ticket nobody was told fails only if its file cannot be removed: it
                // then names a turn that is over and gives nothing the runner takes.
                let _ = workflow_output::revoke(&self.root, &ticket);
                // The engine waits for the user on this block (decision 747).
                return self.run.finished(&start.block, Err(reason));
            }
        };
        self.sessions.insert(start.block.clone(), session.clone());
        self.running.insert(start.block, Agent { session, ticket, since: Instant::now() });
        Ok(())
    }

    /// What the user answered to a pause, or a stop.
    pub fn answer(&mut self, answer: &Answer) -> Result<(), String> {
        match answer {
            Answer::Retry(block) => self.run.retry(block),
            Answer::Skip(block) => self.run.skip(block),
            Answer::AllowMore(block) => self.run.allow_more(block),
            Answer::Stop => {
                self.stop();
                Ok(())
            }
        }
    }

    /// Stops the pass: the tickets of the agents at work are taken back. The sessions of those
    /// blocks, for the caller to stop.
    pub fn stop(&mut self) -> Vec<String> {
        self.run.stop();
        let mut stopped = Vec::new();
        for (block, agent) in std::mem::take(&mut self.running) {
            let _ = workflow_output::revoke(&self.root, &agent.ticket);
            let _ = workflow_output::discard(&self.root, &self.id, &block);
            stopped.push(agent.session);
        }
        stopped
    }

    /// Writes the pass and its sessions in `runs/<id>.json`, for the page and after a restart.
    pub fn save(&self) -> io::Result<()> {
        let folder = self.root.join("runs");
        create_private_dir(&folder)?;
        let (state, pause) = match self.run.state() {
            State::Working => ("working", None),
            State::Paused(pause) => ("paused", Some(pause)),
            State::Over => ("over", None),
        };
        let state = serde_json::json!({
            "id": self.id,
            "state": state,
            "pause": pause,
            "loops": self.run.loop_links(),
            "run": self.run,
            "sessions": self.sessions,
        });
        write_atomic(&folder.join(format!("{}.json", self.id)), &state.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{Block, Condition, DEFAULT_MAX_PARALLEL, Field, FieldKind, Link, Op, Pause};
    use serde_json::json;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        started: RefCell<Vec<(String, String)>>,
        told: RefCell<Vec<(String, String)>>,
        resting: RefCell<Vec<String>>,
        refuse: bool,
    }

    impl Sessions for Fake {
        fn start(&self, _: Option<&str>, _: &str, name: &str, prompt: &str) -> Result<String, String> {
            if self.refuse {
                return Err("account louis is out of usage".into());
            }
            let id = format!("s{}", self.started.borrow().len() + 1);
            self.started.borrow_mut().push((name.to_string(), prompt.to_string()));
            Ok(id)
        }
        fn tell(&self, session: &str, prompt: &str) -> Result<(), String> {
            self.told.borrow_mut().push((session.to_string(), prompt.to_string()));
            Ok(())
        }
        fn is_working(&self, session: &str) -> bool {
            !self.resting.borrow().iter().any(|resting| resting == session)
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-workflow-runner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn fix_then_tests(command: &str) -> Workflow {
        let fix = Block {
            id: "fix".into(),
            title: String::new(),
            kind: Kind::Agent {
                account: None,
                agent: None,
                directory: "~".into(),
                prompt: "Fix. Last tests: {{tests.output}}".into(),
                output: vec![Field { name: "done".into(), kind: FieldKind::YesNo, description: String::new() }],
            },
            max_runs: 5,
            position: None,
        };
        let home = std::env::temp_dir().display().to_string();
        let tests = Block { id: "tests".into(), title: String::new(), kind: Kind::Script { command: command.into(), directory: home }, max_runs: 5, position: None };
        let again = Condition { field: "ok".into(), op: Op::Is, value: "false".into() };
        let links = vec![Link { from: "fix".into(), to: "tests".into(), condition: None }, Link { from: "tests".into(), to: "fix".into(), condition: Some(again) }];
        Workflow { name: "repair".into(), blocks: vec![fix, tests], links, max_parallel: DEFAULT_MAX_PARALLEL }
    }

    /// The ticket a task names.
    fn ticket_in(prompt: &str) -> String {
        let start = prompt.find("`ticket` \"").unwrap() + "`ticket` \"".len();
        prompt[start..start + 32].to_string()
    }

    /// Steps until `done` holds, at most 5 s.
    #[cfg(unix)]
    fn step_until(runner: &mut Runner, fake: &Fake, done: impl Fn(&Runner) -> bool) {
        let start = Instant::now();
        while !done(runner) {
            assert!(runner.step(fake).is_empty());
            assert!(start.elapsed() < Duration::from_secs(5), "{:?}", runner.run().state());
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_and_a_tool_loop_until_the_tests_pass_in_the_same_session() {
        let root = temp_root("loop");
        let fake = Fake::default();
        // Fails the first time, passes the second: the file marks the first run.
        let mark = root.join("mark");
        let command = format!("test -e '{0}' || {{ mkdir -p '{1}'; touch '{0}'; echo broken; exit 1; }}", mark.display(), root.display());
        let mut runner = Runner::new("r1", fix_then_tests(&command), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&fake);
        let (name, prompt) = fake.started.borrow()[0].clone();
        assert_eq!(name, "repair · fix");
        assert!(prompt.starts_with("Fix. Last tests: \n\nThis task is one block of a kindric workflow."), "{prompt}");
        let workflows = root.clone();
        workflow_output::give(&workflows, &ticket_in(&prompt), &json!({ "done": true })).unwrap();
        step_until(&mut runner, &fake, |_| !fake.told.borrow().is_empty());
        let (session, prompt) = fake.told.borrow()[0].clone();
        assert_eq!(session, "s1", "the loop goes back to the same session");
        assert!(prompt.starts_with("Fix. Last tests: broken\n"), "{prompt}");
        workflow_output::give(&workflows, &ticket_in(&prompt), &json!({ "done": true })).unwrap();
        step_until(&mut runner, &fake, |runner| runner.run().state() == State::Over);
        assert_eq!(fake.started.borrow().len(), 1);
        assert_eq!(runner.run().block("fix").unwrap().runs, 2);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(root.join("runs").join("r1.json")).unwrap()).unwrap();
        assert_eq!(saved["sessions"]["fix"], "s1");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_that_rests_without_its_output_waits_for_the_user() {
        let root = temp_root("rest");
        let fake = Fake::default();
        let mut runner = Runner::new("r2", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&fake);
        fake.resting.borrow_mut().push("s1".into());
        if let Some(agent) = runner.running.get_mut("fix") {
            agent.since = Instant::now() - GRACE;
        }
        runner.step(&fake);
        let State::Paused(Pause::Failed { block, reason }) = runner.run().state() else { panic!("{:?}", runner.run().state()) };
        assert_eq!(block, "fix");
        assert_eq!(reason, "its session stopped without giving its output (s1)");
        let late = workflow_output::give(&root, &ticket_in(&fake.started.borrow()[0].1), &json!({ "done": true }));
        assert!(late.is_err(), "the ticket of a turn that failed is taken back");
        runner.run.retry("fix").unwrap();
        runner.step(&fake);
        assert_eq!(fake.told.borrow().len(), 1, "told again, with a new ticket");
        assert!(runner.running.contains_key("fix"));
        runner.step(&fake);
        assert!(runner.running.contains_key("fix"), "nothing from the earlier turn is taken");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_stopped_pass_takes_back_the_tickets_of_its_agents() {
        let root = temp_root("stop");
        let fake = Fake::default();
        let mut runner = Runner::new("r4", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&fake);
        assert_eq!(runner.stop(), vec!["s1"]);
        assert!(workflow_output::give(&root, &ticket_in(&fake.started.borrow()[0].1), &json!({ "done": true })).is_err());
        assert_eq!(runner.run().state(), State::Over);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_that_cannot_start_waits_for_the_user() {
        let root = temp_root("refused");
        let fake = Fake { refuse: true, ..Fake::default() };
        let mut runner = Runner::new("r3", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        assert!(runner.step(&fake).is_empty());
        assert_eq!(runner.run().state(), State::Paused(Pause::Failed { block: "fix".into(), reason: "account louis is out of usage".into() }));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
