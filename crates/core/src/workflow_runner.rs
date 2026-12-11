//! Runs one pass of a workflow: starts what the engine says can start, the tools in threads and the
//! agent blocks in sessions, and gives the engine back what they return (decisions 739, 744). The
//! sessions themselves are the caller's (`Sessions`): the desktop app starts them and types into
//! them; tests use a fake.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde::Deserialize;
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

/// A tool block and what it gave.
type ToolResult = (String, Result<Map<String, Value>, String>);

/// What `save` writes of a pass and `resume` reads back.
#[derive(Deserialize)]
struct Saved {
    run: Run,
    #[serde(default)]
    sessions: BTreeMap<String, String>,
    /// The ticket of each agent block at work.
    #[serde(default)]
    tickets: BTreeMap<String, String>,
}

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

    /// The pass `id` as its file `runs/<id>.json` left it when kindric closed (decision 786): an
    /// agent block at work waits again for its session, which outlived kindric, and its ticket; a
    /// tool at work, or an agent whose session or ticket is lost, runs again.
    pub fn resume(id: &str, root: &Path, home: &Path) -> Result<Self, String> {
        let file = root.join("runs").join(format!("{id}.json"));
        let text = fs::read_to_string(&file).map_err(|error| format!("cannot read the pass {id}: {error}"))?;
        let saved: Saved = serde_json::from_str(&text).map_err(|error| format!("the pass {id} cannot be read: {error}"))?;
        let (send_tools, done_tools) = mpsc::channel();
        let mut runner = Self {
            id: id.to_string(),
            run: saved.run,
            root: root.to_path_buf(),
            home: home.to_path_buf(),
            sessions: saved.sessions,
            running: BTreeMap::new(),
            done_tools,
            send_tools,
        };
        for block in runner.run.running() {
            let is_agent = runner.run.workflow().blocks.iter().any(|one| one.id == block && matches!(one.kind, Kind::Agent { .. }));
            let session = runner.sessions.get(&block).cloned();
            let ticket = saved.tickets.get(&block).cloned().or_else(|| workflow_output::ticket_of(root, id, &block));
            match (is_agent, session, ticket) {
                (true, Some(session), Some(ticket)) => {
                    runner.running.insert(block, Agent { session, ticket, since: Instant::now() });
                }
                _ => runner.run.requeue(&block),
            }
        }
        Ok(runner)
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

    /// Stops the pass: the tickets of the agents at work are taken back. The sessions of those
    /// blocks, for the caller to stop.
    pub fn stop(&mut self) -> Vec<String> {
        self.end("stopped by the user")
    }

    /// Ends the pass for `reason`, the blocks at work failed with it, as `stop` does; the sessions
    /// of those blocks, for the caller to stop.
    pub fn end(&mut self, reason: &str) -> Vec<String> {
        self.run.halt(reason);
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
        let state = match self.run.state() {
            State::Working => "working",
            State::Over => "over",
        };
        let state = serde_json::json!({
            "id": self.id,
            "state": state,
            "loops": self.run.loop_links(),
            "run": self.run,
            "sessions": self.sessions,
            "tickets": self.running.iter().map(|(block, agent)| (block.clone(), agent.ticket.clone())).collect::<BTreeMap<_, _>>(),
        });
        write_atomic(&folder.join(format!("{}.json", self.id)), &state.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{Block, Condition, DEFAULT_MAX_PARALLEL, DEFAULT_MAX_RUNS, Field, FieldKind, Link, Op, Status};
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
        Workflow { name: "repair".into(), blocks: vec![fix, tests], links, max_parallel: DEFAULT_MAX_PARALLEL, schedule: None, folder: None }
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
    fn a_session_that_rests_without_its_output_is_told_again() {
        let root = temp_root("rest");
        let fake = Fake::default();
        let mut runner = Runner::new("r2", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&fake);
        fake.resting.borrow_mut().push("s1".into());
        if let Some(agent) = runner.running.get_mut("fix") {
            agent.since = Instant::now() - GRACE;
        }
        runner.step(&fake);
        let late = workflow_output::give(&root, &ticket_in(&fake.started.borrow()[0].1), &json!({ "done": true }));
        assert!(late.is_err(), "the ticket of a turn that failed is taken back");
        assert_eq!(fake.told.borrow().len(), 1, "told again on its own, with a new ticket");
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
    fn a_session_that_cannot_start_is_tried_again_then_fails() {
        let root = temp_root("refused");
        let fake = Fake { refuse: true, ..Fake::default() };
        let mut runner = Runner::new("r3", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        for _ in 0..DEFAULT_MAX_RUNS + 1 {
            runner.step(&fake);
        }
        let fix = runner.run().block("fix").unwrap();
        assert_eq!(fix.runs, DEFAULT_MAX_RUNS);
        assert_eq!(fix.status, Status::Failed { reason: format!("account louis is out of usage (tried {DEFAULT_MAX_RUNS} times)") });
        assert_eq!(runner.run().state(), State::Over, "nothing waits for the user");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    fn saved(root: &Path, id: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(root.join("runs").join(format!("{id}.json"))).unwrap()).unwrap()
    }

    #[cfg(unix)]
    fn rewrite(root: &Path, id: &str, change: impl FnOnce(&mut Value)) {
        let mut state = saved(root, id);
        change(&mut state);
        std::fs::write(root.join("runs").join(format!("{id}.json")), state.to_string()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_pass_taken_up_after_a_restart_waits_for_the_session_at_work_and_its_output() {
        let root = temp_root("resume-agent");
        let before = Fake::default();
        let mut runner = Runner::new("r2", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&before);
        let ticket = ticket_in(&before.started.borrow()[0].1);
        assert_eq!(saved(&root, "r2")["tickets"]["fix"], ticket.as_str(), "the file keeps the ticket at work");
        drop(runner);
        let after = Fake::default();
        let mut resumed = Runner::resume("r2", &root, &std::env::temp_dir()).unwrap();
        assert_eq!(resumed.run().running(), vec!["fix".to_string()]);
        workflow_output::give(&root, &ticket, &json!({ "done": true })).unwrap();
        step_until(&mut resumed, &after, |runner| runner.run().state() == State::Over);
        assert!(after.started.borrow().is_empty() && after.told.borrow().is_empty(), "the session was neither started nor told again");
        assert_eq!(resumed.run().block("fix").unwrap().runs, 1);
        assert_eq!(resumed.run().block("tests").unwrap().status, Status::Done);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_pass_saved_without_its_tickets_finds_them_among_the_tickets_given() {
        let root = temp_root("resume-old");
        let before = Fake::default();
        let mut runner = Runner::new("r3", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&before);
        let ticket = ticket_in(&before.started.borrow()[0].1);
        drop(runner);
        rewrite(&root, "r3", |state| {
            state.as_object_mut().unwrap().remove("tickets");
        });
        assert_eq!(workflow_output::ticket_of(&root, "r3", "fix"), Some(ticket.clone()));
        assert_eq!(workflow_output::ticket_of(&root, "r3", "tests"), None);
        let after = Fake::default();
        let mut resumed = Runner::resume("r3", &root, &std::env::temp_dir()).unwrap();
        workflow_output::give(&root, &ticket, &json!({ "done": true })).unwrap();
        step_until(&mut resumed, &after, |runner| runner.run().state() == State::Over);
        assert!(after.started.borrow().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_at_work_or_an_agent_without_its_session_runs_again_after_a_restart() {
        let root = temp_root("resume-tool");
        let before = Fake::default();
        let mut runner = Runner::new("r4", fix_then_tests("sleep 0.3; true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&before);
        workflow_output::give(&root, &ticket_in(&before.started.borrow()[0].1), &json!({ "done": true })).unwrap();
        step_until(&mut runner, &before, |runner| runner.run().running() == vec!["tests".to_string()]);
        drop(runner);
        let after = Fake::default();
        let mut resumed = Runner::resume("r4", &root, &std::env::temp_dir()).unwrap();
        assert!(resumed.run().running().is_empty(), "the tool's thread died with kindric: it waits to run again");
        step_until(&mut resumed, &after, |runner| runner.run().state() == State::Over);
        assert_eq!(resumed.run().block("tests").unwrap().runs, 2);

        let mut runner = Runner::new("r5", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&before);
        drop(runner);
        rewrite(&root, "r5", |state| state["sessions"] = json!({}));
        let lost = Fake::default();
        let mut resumed = Runner::resume("r5", &root, &std::env::temp_dir()).unwrap();
        resumed.step(&lost);
        assert_eq!(lost.started.borrow().len(), 1, "a new session takes the block");
        assert_eq!(resumed.run().block("fix").unwrap().runs, 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_pass_ended_for_a_reason_fails_its_blocks_at_work_with_it() {
        let root = temp_root("end");
        let fake = Fake::default();
        let mut runner = Runner::new("r6", fix_then_tests("true"), "", &root, &std::env::temp_dir()).unwrap();
        runner.step(&fake);
        assert_eq!(runner.end("kindric was closed while it ran"), vec!["s1".to_string()]);
        assert_eq!(runner.run().block("fix").unwrap().status, Status::Failed { reason: "kindric was closed while it ran".into() });
        assert_eq!(runner.run().state(), State::Over);
        assert_eq!(workflow_output::ticket_of(&root, "r6", "fix"), None, "its ticket is taken back");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_pass_that_cannot_be_read_is_not_taken_up() {
        let root = temp_root("resume-none");
        let problem = Runner::resume("r7", &root, &std::env::temp_dir()).err().unwrap();
        assert!(problem.starts_with("cannot read the pass r7:"), "{problem}");
    }
}
