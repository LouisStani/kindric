//! The service: what starts the runs and moves them on, with no window. Each step runs on a
//! thread of its own, so that the nodes ready together run together; the service alone writes
//! the runs' files. A step found going when the service starts was cut by a stop of the computer
//! or of the service: it runs again, as it was begun.
//!
//! On disk, besides the runs: `<root>/schedules.json`, when each schedule was last looked at.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::agent::Ended;
use crate::blueprint::{Blueprint, Kind};
use crate::check;
use crate::engine;
use crate::event::{self, Event, Listen, PullRequest, SeenPullRequests, SessionTurn};
use crate::files;
use crate::launch;
use crate::runs::{self, End, Run, StartedBy, StepState, Worktree};
use crate::schedule::{self, Due};
use crate::step::{self, BROKE_WAIT_SECONDS, Context, Done, Turn};
use crate::stop::Stop;
use crate::store;

/// What the service needs from the system.
pub trait World: Send + Sync {
    /// Seconds since the Unix epoch.
    fn now(&self) -> i64;
    /// The zone the schedules are read in.
    fn time_zone(&self) -> TimeZone;
    /// Runs one turn of an agent with its account.
    fn turn(&self, turn: &Turn<'_>) -> Ended;
    fn notify(&self, title: &str, body: &str) -> Result<(), String>;
    /// The GitHub CLI program, that lists and opens pull requests.
    fn gh(&self) -> &str;
    /// When the account's limit resets, in seconds since the Unix epoch, when it is known.
    fn reset_of(&self, account: Option<&str>) -> Option<i64>;
    fn secret(&self, name: &str) -> io::Result<Option<String>>;
    /// Makes the run's worktree of `project` at `path`, on the new branch `branch`, from the last
    /// commit or from the head of `pull_request`; none when the project is in no git repository.
    fn add_worktree(
        &self,
        project: &Path,
        path: &Path,
        branch: &str,
        pull_request: Option<&PullRequest>,
    ) -> Result<Option<Worktree>, String>;
    /// Removes what a run removed for its age left: its worktree.
    fn remove_worktree(&self, run: &Run) -> Result<(), String>;
    /// The account kindric picks for a session in `project`, for a run launched without one.
    fn project_account(&self, project: &Path) -> Option<String>;
    /// The user's home folder, that a project written `~/…` is read against.
    fn home(&self) -> Option<PathBuf>;
    /// The open pull requests of the repository in `folder`; Err says why they could not be
    /// listed, in a sentence the user can act on.
    fn open_pull_requests(&self, folder: &Path) -> Result<Vec<PullRequest>, String>;
    /// The sessions that finished a turn since the last call, while `watch`; when not, the
    /// sessions are not watched (it costs) and none is given.
    fn turns_ended(&self, watch: bool) -> Vec<SessionTurn>;
    /// Sends `told` to its session through kindric's messaging.
    fn tell(&self, told: &launch::Told) -> Result<(), String>;
}

/// The folder of a project as it is written: `~` and `~/…` read against `home`, anything else
/// as it is.
pub fn project_folder(project: &str, home: Option<&Path>) -> PathBuf {
    match (project.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(project),
    }
}

/// A run to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRun {
    pub project: String,
    /// None: the one kindric picks in that project ([`World::project_account`]), kept in the run.
    pub account: Option<String>,
    pub node_accounts: BTreeMap<String, String>,
    pub started_by: StartedBy,
    /// Values of the Start node's inputs.
    pub values: BTreeMap<String, String>,
    /// The pull request that started it: its worktree starts at its head.
    pub pull_request: Option<PullRequest>,
}

/// How a step on its thread ended: run id, step index, how.
type StepEnd = (String, usize, Done);

pub struct Service {
    root: PathBuf,
    world: Arc<dyn World>,
    /// The steps on a thread now: run id, step index.
    running: HashSet<(String, usize)>,
    sender: Sender<StepEnd>,
    receiver: Receiver<StepEnd>,
    /// Steps that ended and are not recorded yet.
    ended: Vec<StepEnd>,
    /// The stop of each run with a step on a thread.
    stops: HashMap<String, Stop>,
}

impl Service {
    /// The service of kindric's workflows folder `root` (see `store::root`).
    pub fn new(root: PathBuf, world: Arc<dyn World>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            root,
            world,
            running: HashSet::new(),
            sender,
            receiver,
            ended: Vec::new(),
            stops: HashMap::new(),
        }
    }

    /// Starts a run of `blueprint`, in its own worktree of the project; gives its id. Its nodes
    /// start at the next `tick`.
    pub fn start(&mut self, blueprint: &Blueprint, new: NewRun) -> Result<String, String> {
        let problems = check::check(blueprint);
        if let Some(problem) = problems.first() {
            return Err(format!(
                "« {} » cannot start until it is fixed: {}",
                blueprint.name, problem.message
            ));
        }
        let id = runs::new_id(&self.root, &blueprint.id, self.world.now())
            .map_err(|error| format!("No id could be made for the run: {error}"))?;
        self.start_as(id, blueprint, new)
    }

    /// Starts the run `id` of `blueprint`, checked already.
    fn start_as(
        &mut self,
        id: String,
        blueprint: &Blueprint,
        new: NewRun,
    ) -> Result<String, String> {
        let now = self.world.now();
        let (path, branch) = runs::worktree_place(&self.root, &id);
        let project = project_folder(&new.project, self.world.home().as_deref());
        let worktree =
            self.world
                .add_worktree(&project, &path, &branch, new.pull_request.as_ref())?;
        let run = Run {
            id,
            blueprint: blueprint.clone(),
            account: new.account.or_else(|| self.world.project_account(&project)),
            project: project.to_string_lossy().into_owned(),
            node_accounts: new.node_accounts,
            started_by: new.started_by,
            values: new.values,
            started: now,
            ended: None,
            worktree,
            steps: Vec::new(),
        };
        runs::save(&self.root, &run).map_err(|error| format!("The run was not kept: {error}"))?;
        Ok(run.id)
    }

    /// Waits at most `timeout` for a step to end.
    pub fn wait(&mut self, timeout: Duration) {
        if let Ok(end) = self.receiver.recv_timeout(timeout) {
            self.ended.push(end);
        }
    }

    /// How many steps are on a thread now.
    pub fn running(&self) -> usize {
        self.running.len()
    }

    /// One pass: records the steps that ended, starts the schedules due, moves each run on, and
    /// removes the runs too old. Gives what went wrong, to log; nothing stops the pass.
    pub fn tick(&mut self) -> Vec<String> {
        let mut problems = Vec::new();
        let now = self.world.now();
        self.ended.extend(self.receiver.try_iter());
        for (id, index, done) in mem::take(&mut self.ended) {
            self.running.remove(&(id.clone(), index));
            let recorded = runs::load(&self.root, &id).and_then(|mut run| {
                if run.is_going() {
                    step::record(&mut run, index, now, done);
                } else {
                    // Cut by the stop: only its agent's session is kept, to read its thread.
                    let (Done::Ended { session, .. } | Done::Wait { session, .. }) = done;
                    if let (Some(step), Some(session)) = (run.steps.get_mut(index), session) {
                        step.session = Some(session);
                    }
                }
                runs::save(&self.root, &run)
            });
            if let Err(error) = recorded {
                problems.push(format!("The end of a step of {id} was not kept: {error}"));
            }
        }
        self.stop_asked(now, &mut problems);
        self.start_launched(&mut problems);
        match store::list(&self.root) {
            Ok((blueprints, _)) => {
                self.start_scheduled(&blueprints, now, &mut problems);
                self.start_on_pull_requests(&blueprints, now, &mut problems);
                self.start_on_turns(&blueprints, &mut problems);
            }
            Err(error) => problems.push(format!("The blueprints could not be listed: {error}")),
        }
        match runs::list(&self.root) {
            Ok((all, unreadable)) => {
                for run in all.into_iter().filter(Run::is_going) {
                    if let Err(error) = self.move_on(run, now) {
                        problems.push(error);
                    }
                }
                problems.extend(
                    unreadable
                        .into_iter()
                        .map(|file| format!("{}: {}", file.file.display(), file.error)),
                );
            }
            Err(error) => problems.push(format!("The runs could not be listed: {error}")),
        }
        match runs::remove_old(&self.root, now) {
            Ok(removed) => problems.extend(
                removed
                    .iter()
                    .filter_map(|run| self.world.remove_worktree(run).err()),
            ),
            Err(error) => problems.push(format!("The old runs were not removed: {error}")),
        }
        let running = &self.running;
        self.stops
            .retain(|id, _| running.iter().any(|(run, _)| run == id));
        problems
    }

    /// Starts the launches asked from outside, each under the id it was given.
    fn start_launched(&mut self, problems: &mut Vec<String>) {
        let (asked, unreadable) = match launch::asked(&self.root) {
            Ok(asked) => asked,
            Err(error) => {
                problems.push(format!("The launches asked could not be read: {error}"));
                return;
            }
        };
        problems.extend(
            unreadable
                .into_iter()
                .map(|file| format!("{}: {}", file.file.display(), file.error)),
        );
        for (id, asked, file) in asked {
            // Started at a pass that could not remove the file: it is not started again.
            let never_started = matches!(
                runs::load(&self.root, &id),
                Err(error) if error.kind() == io::ErrorKind::NotFound
            );
            if never_started {
                let started = launch::problems(&asked)
                    .first()
                    .map_or(Ok(()), |problem| Err(problem.clone()))
                    .and_then(|()| {
                        let new = NewRun {
                            project: asked.project.clone(),
                            account: asked.account.clone(),
                            node_accounts: asked.node_accounts.clone(),
                            started_by: asked.started_by.clone(),
                            values: asked.values.clone(),
                            pull_request: None,
                        };
                        self.start_as(id.clone(), &asked.blueprint, new)
                    });
                if let Err(why) = started {
                    if let Some(told) = launch::not_started(&id, &asked, &why) {
                        self.tell(&told, problems);
                    }
                    problems.push(format!("The run {id} could not start: {why}"));
                }
            }
            if let Err(error) = files::remove(&file) {
                problems.push(format!("The launch of {id} stays asked: {error}"));
            }
        }
    }

    /// Tells a session how the run it launched went; said when it cannot be told.
    fn tell(&self, told: &launch::Told, problems: &mut Vec<String>) {
        if let Err(error) = self.world.tell(told) {
            problems.push(format!(
                "The session {} was not told how {} went: {error}",
                told.session, told.from
            ));
        }
    }

    /// Stops the runs a stop was asked for: what their steps started is killed, the steps cut
    /// and those waiting end as stopped, and so does the run. Its worktree stays, to look at.
    fn stop_asked(&mut self, now: i64, problems: &mut Vec<String>) {
        let asked = match runs::stops_asked(&self.root) {
            Ok(asked) => asked,
            Err(error) => {
                problems.push(format!("The stops asked could not be read: {error}"));
                return;
            }
        };
        for (id, file) in asked {
            if let Some(stop) = self.stops.get(&id) {
                stop.ask();
            }
            let stopped = runs::load(&self.root, &id).and_then(|mut run| {
                if !run.is_going() {
                    return Ok(None);
                }
                for step in &mut run.steps {
                    if matches!(step.state, StepState::Running | StepState::Waiting { .. }) {
                        step.state = StepState::Stopped { at: now };
                    }
                }
                run.ended = Some(runs::Ended {
                    at: now,
                    end: End::Stopped,
                });
                runs::save(&self.root, &run)?;
                Ok(launch::result(&run))
            });
            // A run gone or unreadable is not stopped again at each pass.
            if let Ok(Some(told)) = &stopped {
                self.tell(told, problems);
            }
            if let Err(error) = stopped {
                problems.push(format!("The run {id} could not be stopped: {error}"));
            }
            if let Err(error) = files::remove(&file) {
                problems.push(format!("The stop of {id} stays asked: {error}"));
            }
        }
    }

    /// Starts the steps of `run` that wait no more, those cut by a stop, and the nodes ready;
    /// ends the run when nothing is left to do.
    fn move_on(&mut self, mut run: Run, now: i64) -> Result<(), String> {
        let mut changed = false;
        let mut to_run = Vec::new();
        for (index, step) in run.steps.iter_mut().enumerate() {
            if self.running.contains(&(run.id.clone(), index)) {
                continue;
            }
            match step.state {
                StepState::Running => to_run.push(index),
                StepState::Waiting { until, .. } if until <= now => {
                    step.state = StepState::Running;
                    changed = true;
                    to_run.push(index);
                }
                _ => {}
            }
        }
        let plan = engine::plan(&run);
        for launch in &plan.launch {
            let account = match run.blueprint.node(&launch.node).map(|node| &node.kind) {
                Some(Kind::Agent { .. }) => run.account_for(&launch.node),
                _ => None,
            };
            to_run.push(engine::begin(&mut run, launch, now, account));
            changed = true;
        }
        if plan.finished {
            run.ended = Some(runs::Ended {
                at: now,
                end: End::Finished,
            });
            changed = true;
        }
        if changed {
            runs::save(&self.root, &run)
                .map_err(|error| format!("The run {} was not kept: {error}", run.id))?;
        }
        if plan.finished
            && let Some(told) = launch::result(&run)
        {
            let mut problems = Vec::new();
            self.tell(&told, &mut problems);
            if let Some(problem) = problems.pop() {
                return Err(problem);
            }
        }
        for index in to_run {
            self.spawn(&run, index);
        }
        Ok(())
    }

    fn spawn(&mut self, run: &Run, index: usize) {
        self.running.insert((run.id.clone(), index));
        let world = Arc::clone(&self.world);
        let guard = Guard {
            sender: self.sender.clone(),
            end: None,
            id: run.id.clone(),
            index,
            now: world.now(),
        };
        let run = run.clone();
        let stop = self.stops.entry(run.id.clone()).or_default().clone();
        let spawned = thread::Builder::new()
            .name(format!("flow {} {index}", run.id))
            .spawn(move || {
                let mut guard = guard;
                let secrets = |name: &str| world.secret(name);
                let turn = |turn: &Turn| world.turn(turn);
                let notify = |title: &str, body: &str| world.notify(title, body);
                let reset_of = |account: Option<&str>| world.reset_of(account);
                let now = || world.now();
                guard.end = Some(step::run(
                    &run,
                    index,
                    &Context {
                        secrets: &secrets,
                        turn: &turn,
                        notify: &notify,
                        reset_of: &reset_of,
                        now: &now,
                        stop: &stop,
                        gh: world.gh(),
                    },
                ));
            });
        // A thread that could not start dropped its closure, and so its guard: the step waits a
        // few minutes and runs again.
        drop(spawned);
    }

    /// Starts a run for each schedule that fell since it was last looked at. A schedule seen for
    /// the first time starts nothing: what fell before was before it existed.
    fn start_scheduled(&mut self, blueprints: &[Blueprint], now: i64, problems: &mut Vec<String>) {
        let file = self.root.join("schedules.json");
        let checked: BTreeMap<String, i64> = if file.exists() {
            files::read_json(&file, "the schedules' last look").unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        let (Ok(now_at), zone) = (Timestamp::from_second(now), self.world.time_zone()) else {
            return;
        };
        let mut looked = BTreeMap::new();
        for blueprint in blueprints {
            for (number, schedule) in schedules(blueprint).iter().enumerate() {
                let key = format!("{}/{number}", blueprint.id);
                let due = checked
                    .get(&key)
                    .and_then(|at| Timestamp::from_second(*at).ok())
                    .map_or(Due::Nothing, |at| {
                        schedule::due(&schedule.when, schedule.missed, at, now_at, &zone)
                    });
                looked.insert(key, now);
                let late = match due {
                    Due::Nothing => continue,
                    Due::Now(_) => false,
                    Due::Late(_) => true,
                };
                let new = NewRun {
                    project: schedule.project.clone(),
                    account: schedule.account.clone(),
                    node_accounts: BTreeMap::new(),
                    started_by: StartedBy::Schedule { late },
                    values: schedule.values.clone(),
                    pull_request: None,
                };
                if let Err(why) = self.start(blueprint, new) {
                    let title = format!("« {} » did not start", blueprint.name);
                    let _ = self.world.notify(&title, &why);
                    problems.push(format!("{title}: {why}"));
                }
            }
        }
        if looked != checked
            && let Err(error) = files::write_json(&file, &looked)
        {
            problems.push(format!("The schedules' last look was not kept: {error}"));
        }
    }
}

impl Service {
    /// Starts a run for each pull request opened since the last look in a project some blueprint
    /// listens to, every `PR_EVERY_SECONDS`. A project looked at for the first time starts
    /// nothing; one whose pull requests could not be listed is looked at again next time.
    fn start_on_pull_requests(
        &mut self,
        blueprints: &[Blueprint],
        now: i64,
        problems: &mut Vec<String>,
    ) {
        let home = self.world.home();
        let mut by_project: BTreeMap<String, Vec<(&Blueprint, &Listen)>> = BTreeMap::new();
        for blueprint in blueprints {
            for listen in listeners(blueprint) {
                if listen.on == Event::PrOpened {
                    let folder = project_folder(&listen.project, home.as_deref());
                    by_project
                        .entry(folder.to_string_lossy().into_owned())
                        .or_default()
                        .push((blueprint, listen));
                }
            }
        }
        if by_project.is_empty() {
            return;
        }
        let file = self.root.join("events.json");
        let mut seen: event::Seen = if file.exists() {
            match files::read_json(&file, "the events seen") {
                Ok(seen) => seen,
                Err(error) => {
                    problems.push(error.to_string());
                    return;
                }
            }
        } else {
            event::Seen::default()
        };
        let mut changed = false;
        for (folder, listening) in by_project {
            let before = seen.pull_requests.get_mut(&folder);
            if before
                .as_ref()
                .is_some_and(|before| now - before.asked_at < event::PR_EVERY_SECONDS)
            {
                continue;
            }
            let open = match self.world.open_pull_requests(Path::new(&folder)) {
                Ok(open) => open,
                Err(why) => {
                    problems.push(why);
                    continue;
                }
            };
            let (kept, fresh) = SeenPullRequests::fresh(before, open, now);
            seen.pull_requests.insert(folder, kept);
            changed = true;
            for pr in &fresh {
                for (blueprint, listen) in &listening {
                    self.start_on_event(
                        blueprint,
                        listen,
                        format!("pull request #{} opened: {}", pr.number, pr.title),
                        pr.fields(),
                        Some(pr),
                        problems,
                    );
                }
            }
        }
        if changed && let Err(error) = files::write_json(&file, &seen) {
            problems.push(format!("The events seen were not kept: {error}"));
        }
    }

    /// Starts a run for each session of a listened project that finished a turn: one whose folder
    /// is the project's or inside it. The sessions of the runs start nothing.
    fn start_on_turns(&mut self, blueprints: &[Blueprint], problems: &mut Vec<String>) {
        let home = self.world.home();
        let listening: Vec<(&Blueprint, &Listen, PathBuf)> = blueprints
            .iter()
            .flat_map(|blueprint| {
                listeners(blueprint)
                    .iter()
                    .map(move |listen| (blueprint, listen))
            })
            .filter(|(_, listen)| listen.on == Event::SessionDone)
            .map(|(blueprint, listen)| {
                let folder = project_folder(&listen.project, home.as_deref());
                (blueprint, listen, folder)
            })
            .collect();
        let turns = self.world.turns_ended(!listening.is_empty());
        if turns.is_empty() {
            return;
        }
        let worktrees = self.root.join("worktrees");
        let of_runs: HashSet<String> = runs::list(&self.root)
            .map(|(all, _)| all)
            .unwrap_or_default()
            .into_iter()
            .flat_map(|run| run.steps.into_iter().filter_map(|step| step.session))
            .collect();
        for turn in turns {
            if turn.folder.starts_with(&worktrees) || of_runs.contains(&turn.session_id) {
                continue;
            }
            for (blueprint, listen, folder) in &listening {
                if turn.folder.starts_with(folder) {
                    self.start_on_event(
                        blueprint,
                        listen,
                        format!("session « {} » finished a turn", turn.name),
                        turn.fields(),
                        None,
                        problems,
                    );
                }
            }
        }
    }

    /// Starts `blueprint` for `listen`, on the event that `what` says and that gave `fields`.
    fn start_on_event(
        &mut self,
        blueprint: &Blueprint,
        listen: &Listen,
        what: String,
        fields: BTreeMap<String, String>,
        pull_request: Option<&PullRequest>,
        problems: &mut Vec<String>,
    ) {
        let inputs = start_inputs(blueprint);
        let new = NewRun {
            project: listen.project.clone(),
            account: listen.account.clone(),
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Event { what },
            values: event::values(listen, fields, &inputs),
            pull_request: pull_request.cloned(),
        };
        if let Err(why) = self.start(blueprint, new) {
            let title = format!("« {} » did not start", blueprint.name);
            let _ = self.world.notify(&title, &why);
            problems.push(format!("{title}: {why}"));
        }
    }
}

fn listeners(blueprint: &Blueprint) -> &[Listen] {
    blueprint
        .nodes
        .iter()
        .find_map(|node| match &node.kind {
            Kind::Start { events, .. } => Some(events.as_slice()),
            _ => None,
        })
        .unwrap_or_default()
}

fn start_inputs(blueprint: &Blueprint) -> Vec<&str> {
    blueprint
        .nodes
        .iter()
        .find_map(|node| match &node.kind {
            Kind::Start { inputs, .. } => {
                Some(inputs.iter().map(|input| input.name.as_str()).collect())
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn schedules(blueprint: &Blueprint) -> &[schedule::Schedule] {
    blueprint
        .nodes
        .iter()
        .find_map(|node| match &node.kind {
            Kind::Start { schedules, .. } => Some(schedules.as_slice()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Sends how its step ended when the thread ends, even when it panicked: then the step waits a
/// few minutes and runs again.
struct Guard {
    sender: Sender<StepEnd>,
    end: Option<Done>,
    id: String,
    index: usize,
    now: i64,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let end = self.end.take().unwrap_or_else(|| Done::Wait {
            until: self.now + BROKE_WAIT_SECONDS,
            why: "The step stopped short.".into(),
            session: None,
        });
        let _ = self.sender.send((mem::take(&mut self.id), self.index, end));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;
    use crate::blueprint::{Agent, Edge, Field, Node};
    use crate::schedule::{Missed, Schedule, When};

    /// 2026-12-14 00:00:00 UTC, a Monday.
    const MIDNIGHT: i64 = 1_797_206_400;

    struct Fake {
        now: AtomicI64,
        shown: Mutex<Vec<String>>,
        turns: Mutex<Vec<Option<String>>>,
        panics: bool,
        pull_requests: Mutex<Result<Vec<PullRequest>, String>>,
        asked: Mutex<Vec<PathBuf>>,
        turns_ended: Mutex<Vec<SessionTurn>>,
        watched: Mutex<Vec<bool>>,
        /// The pull request each worktree was asked from.
        from: Mutex<Vec<Option<u64>>>,
        told: Mutex<Vec<launch::Told>>,
    }

    impl World for Fake {
        fn now(&self) -> i64 {
            self.now.load(Ordering::SeqCst)
        }
        fn time_zone(&self) -> TimeZone {
            TimeZone::UTC
        }
        fn turn(&self, turn: &Turn<'_>) -> Ended {
            assert!(!self.panics, "the agent broke");
            self.turns
                .lock()
                .expect("turns")
                .push(turn.session.map(str::to_owned));
            Ended::Replied {
                session: "s1".into(),
                reply: "```json\n{\"y\": \"done\"}\n```".into(),
            }
        }
        fn gh(&self) -> &str {
            "kindric-no-such-gh"
        }
        fn notify(&self, title: &str, body: &str) -> Result<(), String> {
            self.shown
                .lock()
                .expect("shown")
                .push(format!("{title}|{body}"));
            Ok(())
        }
        fn reset_of(&self, _: Option<&str>) -> Option<i64> {
            None
        }
        fn secret(&self, _: &str) -> io::Result<Option<String>> {
            Ok(None)
        }
        fn add_worktree(
            &self,
            _: &Path,
            _: &Path,
            _: &str,
            pull_request: Option<&PullRequest>,
        ) -> Result<Option<Worktree>, String> {
            self.from
                .lock()
                .expect("from")
                .push(pull_request.map(|pr| pr.number));
            Ok(None)
        }
        fn remove_worktree(&self, _: &Run) -> Result<(), String> {
            Ok(())
        }
        fn project_account(&self, _: &Path) -> Option<String> {
            Some("louis".into())
        }
        fn home(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/home/louis"))
        }
        fn open_pull_requests(&self, folder: &Path) -> Result<Vec<PullRequest>, String> {
            self.asked.lock().expect("asked").push(folder.to_path_buf());
            self.pull_requests.lock().expect("pull requests").clone()
        }
        fn turns_ended(&self, watch: bool) -> Vec<SessionTurn> {
            self.watched.lock().expect("watched").push(watch);
            mem::take(&mut *self.turns_ended.lock().expect("turns ended"))
        }
        fn tell(&self, told: &launch::Told) -> Result<(), String> {
            self.told.lock().expect("told").push(told.clone());
            Ok(())
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kindric-service-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("folder");
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fake(panics: bool) -> Arc<Fake> {
        Arc::new(Fake {
            now: AtomicI64::new(MIDNIGHT),
            shown: Mutex::new(Vec::new()),
            turns: Mutex::new(Vec::new()),
            panics,
            pull_requests: Mutex::new(Ok(Vec::new())),
            asked: Mutex::new(Vec::new()),
            turns_ended: Mutex::new(Vec::new()),
            watched: Mutex::new(Vec::new()),
            from: Mutex::new(Vec::new()),
            told: Mutex::new(Vec::new()),
        })
    }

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

    fn edge(from: &str, to: &str) -> Edge {
        Edge {
            from: from.into(),
            to: to.into(),
            branch: None,
        }
    }

    /// Start → a command → an agent → a notification of what the agent gave.
    fn blueprint(schedules: Vec<Schedule>) -> Blueprint {
        let mut notify = node(
            "tell",
            Kind::Notify {
                heading: "Done".into(),
                body: "{y}".into(),
            },
        );
        notify.needs.push(crate::blueprint::Need {
            name: "y".into(),
            optional: false,
        });
        Blueprint {
            id: "chain".into(),
            name: "Chain".into(),
            description: String::new(),
            nodes: vec![
                node(
                    "start",
                    Kind::Start {
                        inputs: Vec::new(),
                        schedules,
                        events: Vec::new(),
                    },
                ),
                node(
                    "say",
                    Kind::Command {
                        command: "echo hi".into(),
                    },
                ),
                node(
                    "agent",
                    Kind::Agent {
                        agent: Agent::ClaudeCode,
                        account: None,
                        prompt: "Do it.".into(),
                        gives: vec![Field {
                            name: "y".into(),
                            description: String::new(),
                        }],
                    },
                ),
                notify,
            ],
            edges: vec![
                edge("start", "say"),
                edge("say", "agent"),
                edge("agent", "tell"),
            ],
        }
    }

    #[test]
    fn a_stopped_run_kills_what_its_steps_started_and_ends() {
        let root = Folder::new("stop");
        let world = fake(false);
        let mut service = Service::new(root.0.clone(), world.clone());
        let mut slow = blueprint(Vec::new());
        // sh and PowerShell both know it.
        slow.nodes[1].kind = Kind::Command {
            command: "sleep 30".into(),
        };
        let mut new = by_hand(&root.0);
        new.started_by = StartedBy::Session {
            session: "s2".into(),
        };
        let id = service.start(&slow, new).expect("started");
        let sleeping = |run: &Run| {
            run.steps
                .iter()
                .any(|step| step.node == "say" && step.state == StepState::Running)
        };
        let begun = std::time::Instant::now();
        while !(sleeping(&runs::load(&root.0, &id).expect("run")) && service.running() == 1) {
            assert!(
                begun.elapsed() < Duration::from_secs(10),
                "the command starts"
            );
            assert!(service.tick().is_empty());
            service.wait(Duration::from_millis(50));
        }
        runs::ask_stop(&root.0, &id).expect("asked");
        let asked = std::time::Instant::now();
        assert!(service.tick().is_empty());
        let stopped = |run: &Run| {
            assert_eq!(run.ended.map(|ended| ended.end), Some(End::Stopped));
            let say = run.last_step("say").expect("say");
            assert_eq!(say.state, StepState::Stopped { at: MIDNIGHT });
            assert!(run.last_step("agent").is_none());
        };
        stopped(&runs::load(&root.0, &id).expect("run"));
        while service.running() > 0 {
            assert!(
                asked.elapsed() < Duration::from_secs(10),
                "the command is killed"
            );
            service.wait(Duration::from_millis(50));
            assert!(service.tick().is_empty());
        }
        stopped(&runs::load(&root.0, &id).expect("run"));
        assert!(runs::stops_asked(&root.0).expect("stops").is_empty());
        assert!(runs::ask_stop(&root.0, &id).is_err(), "it already ended");
        let told = world.told.lock().expect("told").clone();
        assert_eq!(told.len(), 1, "told once");
        assert_eq!(told[0].session, "s2");
        assert!(
            told[0]
                .text
                .starts_with(&format!("The run {id} of « Chain » was stopped.")),
            "{}",
            told[0].text
        );
    }

    #[test]
    fn a_project_written_from_home_is_read_against_it() {
        let home = Path::new("/home/louis");
        let read = |project| project_folder(project, Some(home));
        assert_eq!(read("~/kindric"), home.join("kindric"));
        assert_eq!(read("~"), home.to_path_buf());
        assert_eq!(read("~louis/kindric"), PathBuf::from("~louis/kindric"));
        assert_eq!(read("/srv/kindric"), PathBuf::from("/srv/kindric"));
        assert_eq!(
            project_folder("~/kindric", None),
            PathBuf::from("~/kindric")
        );
    }

    #[test]
    fn a_run_keeps_its_project_read_against_home() {
        let root = Folder::new("home");
        let mut service = Service::new(root.0.clone(), fake(false));
        let id = service
            .start(&blueprint(Vec::new()), by_hand(Path::new("~/kindric")))
            .expect("started");
        let run = runs::load(&root.0, &id).expect("run");
        assert_eq!(Path::new(&run.project), Path::new("/home/louis/kindric"));
    }

    fn by_hand(project: &Path) -> NewRun {
        NewRun {
            project: project.display().to_string(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: BTreeMap::new(),
            pull_request: None,
        }
    }

    /// Ticks until every run ended, at most a few seconds.
    fn drive(service: &mut Service, root: &Path) -> Vec<Run> {
        for _ in 0..200 {
            assert_eq!(service.tick(), Vec::<String>::new());
            let all = runs::list(root).expect("runs").0;
            if all.iter().all(|run| !run.is_going()) && service.running() == 0 {
                return all;
            }
            service.wait(Duration::from_millis(50));
        }
        panic!("the runs did not end");
    }

    #[test]
    fn a_run_goes_from_its_start_to_its_last_node_and_ends() {
        let folder = Folder::new("chain");
        let world = fake(false);
        let mut service = Service::new(folder.0.clone(), world.clone());
        let id = service
            .start(&blueprint(Vec::new()), by_hand(&folder.0))
            .expect("starts");
        let all = drive(&mut service, &folder.0);
        assert_eq!(all.len(), 1);
        let run = &all[0];
        assert_eq!(run.id, id);
        assert_eq!(run.account.as_deref(), Some("louis"));
        assert_eq!(run.ended.map(|ended| ended.end), Some(End::Finished));
        let nodes: Vec<&str> = run.steps.iter().map(|step| step.node.as_str()).collect();
        assert_eq!(nodes, ["start", "say", "agent", "tell"]);
        // As the shell writes it: cmd ends its lines with \r\n.
        let line_end = if cfg!(windows) { "\r\n" } else { "\n" };
        assert_eq!(run.steps[1].gives["output"], format!("hi{line_end}"));
        assert_eq!(run.steps[2].session.as_deref(), Some("s1"));
        assert_eq!(*world.shown.lock().expect("shown"), ["Done|done"]);
    }

    #[test]
    fn a_launch_asked_starts_its_run_under_the_id_it_was_given() {
        let folder = Folder::new("launch");
        let world = fake(false);
        let mut service = Service::new(folder.0.clone(), world.clone());
        let asked = launch::Launch {
            blueprint: blueprint(Vec::new()),
            project: folder.0.display().to_string(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Session {
                session: "s9".into(),
            },
            values: BTreeMap::new(),
        };
        let id = launch::ask(&folder.0, &asked, MIDNIGHT).expect("asked");
        assert!(launch::is_waiting(&folder.0, &id));
        let all = drive(&mut service, &folder.0);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, id);
        assert_eq!(all[0].ended.map(|ended| ended.end), Some(End::Finished));
        assert!(!launch::is_waiting(&folder.0, &id));
        let told = world.told.lock().expect("told").clone();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].session, "s9");
        assert!(
            told[0]
                .text
                .starts_with(&format!("The run {id} of « Chain » finished.\n")),
            "{}",
            told[0].text
        );
        assert!(
            told[0].text.contains("\nagent:\n  y: done"),
            "{}",
            told[0].text
        );
        // The id of the run is taken: the next launch has another one.
        let next = launch::ask(&folder.0, &asked, MIDNIGHT).expect("asked");
        assert_ne!(next, id);
    }

    #[test]
    fn a_launch_that_can_no_longer_start_is_said_and_dropped() {
        let folder = Folder::new("launch-broken");
        let world = fake(false);
        let mut service = Service::new(folder.0.clone(), world.clone());
        let mut broken = blueprint(Vec::new());
        broken.edges.clear();
        let asked = launch::Launch {
            blueprint: broken,
            project: folder.0.display().to_string(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Session {
                session: "s9".into(),
            },
            values: BTreeMap::new(),
        };
        // Written by hand: the tool would refuse it.
        let file = folder.0.join("launches").join("chain-1.json");
        files::write_json(&file, &asked).expect("written");
        let problems = service.tick();
        assert!(
            problems
                .iter()
                .any(|problem| problem.starts_with("The run chain-1 could not start: ")),
            "{problems:?}"
        );
        assert!(!file.exists());
        assert!(runs::list(&folder.0).expect("runs").0.is_empty());
        let told = world.told.lock().expect("told").clone();
        assert_eq!(told.len(), 1);
        assert_eq!(
            (told[0].session.as_str(), told[0].from.as_str()),
            ("s9", "chain-1")
        );
        assert!(
            told[0]
                .text
                .starts_with("The run chain-1 of « Chain » could not start: "),
            "{}",
            told[0].text
        );
    }

    #[test]
    fn a_blueprint_with_a_problem_does_not_start() {
        let folder = Folder::new("problem");
        let mut broken = blueprint(Vec::new());
        broken.edges.pop();
        let mut service = Service::new(folder.0.clone(), fake(false));
        let error = service
            .start(&broken, by_hand(&folder.0))
            .expect_err("refused");
        assert!(error.starts_with("« Chain » cannot start"), "{error}");
        assert!(runs::list(&folder.0).expect("runs").0.is_empty());
    }

    #[test]
    fn a_step_cut_by_a_stop_runs_again_and_one_that_waits_runs_at_its_time() {
        let folder = Folder::new("again");
        let world = fake(false);
        let id = Service::new(folder.0.clone(), world.clone())
            .start(&blueprint(Vec::new()), by_hand(&folder.0))
            .expect("starts");
        // The service stopped while the agent was going, after the command ended.
        let mut run = runs::load(&folder.0, &id).expect("run");
        for launch in ["start", "say"] {
            let index = {
                let launch = engine::plan(&run).launch[0].clone();
                engine::begin(&mut run, &launch, MIDNIGHT, None)
            };
            assert_eq!(run.steps[index].node, launch);
            engine::finish(
                &mut run,
                index,
                MIDNIGHT,
                engine::Outcome::Gave(BTreeMap::new()),
            );
        }
        let index = {
            let launch = engine::plan(&run).launch[0].clone();
            engine::begin(&mut run, &launch, MIDNIGHT, None)
        };
        run.steps[index].state = StepState::Waiting {
            until: MIDNIGHT + 600,
            why: "limit".into(),
        };
        run.steps[index].session = Some("s0".into());
        runs::save(&folder.0, &run).expect("saved");
        let mut service = Service::new(folder.0.clone(), world.clone());
        assert!(service.tick().is_empty());
        assert_eq!(service.running(), 0, "it waits");
        world.now.store(MIDNIGHT + 600, Ordering::SeqCst);
        let all = drive(&mut service, &folder.0);
        assert_eq!(all[0].ended.map(|ended| ended.end), Some(End::Finished));
        // The agent went on in its session, once.
        assert_eq!(*world.turns.lock().expect("turns"), [Some("s0".to_owned())]);
        // Cut while going: the notification runs again.
        let mut run = all[0].clone();
        let last = run.steps.len() - 1;
        run.steps[last].state = StepState::Running;
        run.ended = None;
        runs::save(&folder.0, &run).expect("saved");
        let all = drive(
            &mut Service::new(folder.0.clone(), world.clone()),
            &folder.0,
        );
        assert_eq!(all[0].steps.len(), run.steps.len());
        assert_eq!(world.shown.lock().expect("shown").len(), 2);
    }

    #[test]
    fn an_agent_that_panics_makes_its_step_wait() {
        let folder = Folder::new("panic");
        let world = fake(true);
        let mut service = Service::new(folder.0.clone(), world.clone());
        let id = service
            .start(&blueprint(Vec::new()), by_hand(&folder.0))
            .expect("starts");
        for _ in 0..200 {
            assert!(service.tick().is_empty());
            let run = runs::load(&folder.0, &id).expect("run");
            if let Some(StepState::Waiting { until, why }) =
                run.last_step("agent").map(|step| step.state.clone())
            {
                assert_eq!(until, MIDNIGHT + BROKE_WAIT_SECONDS);
                assert_eq!(why, "The step stopped short.");
                return;
            }
            service.wait(Duration::from_millis(50));
        }
        panic!("the step did not wait");
    }

    #[test]
    fn a_schedule_starts_a_run_once_when_it_falls_and_never_for_what_fell_before() {
        let folder = Folder::new("schedule");
        let project = Folder::new("schedule-project");
        let world = fake(false);
        let every = Schedule {
            when: When::Minutes { minutes: 15 },
            missed: Missed::Once,
            project: project.0.display().to_string(),
            account: None,
            values: BTreeMap::new(),
        };
        store::save(&folder.0, &blueprint(vec![every])).expect("saved");
        let mut service = Service::new(folder.0.clone(), world.clone());
        // Seen for the first time a minute after a start: nothing.
        world.now.store(MIDNIGHT + 60, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        assert!(runs::list(&folder.0).expect("runs").0.is_empty());
        world.now.store(MIDNIGHT + 15 * 60 + 5, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        assert!(service.tick().is_empty());
        let all = runs::list(&folder.0).expect("runs").0;
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].started_by, StartedBy::Schedule { late: false });
        assert_eq!(all[0].project, project.0.display().to_string());
        // Off for a day: run once, late.
        drive(&mut service, &folder.0);
        world
            .now
            .store(MIDNIGHT + 26 * 3600 + 10 * 60, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        let all = runs::list(&folder.0).expect("runs").0;
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].started_by, StartedBy::Schedule { late: true });
    }

    fn pull_request(number: u64) -> PullRequest {
        PullRequest {
            number,
            title: format!("Fix {number}"),
            branch: format!("fix-{number}"),
            url: format!("https://github.com/o/r/pull/{number}"),
        }
    }

    #[test]
    fn a_pull_request_opened_after_the_first_look_starts_one_run() {
        let folder = Folder::new("pull-request");
        let world = fake(false);
        let mut listening = blueprint(Vec::new());
        let Kind::Start { inputs, events, .. } = &mut listening.nodes[0].kind else {
            panic!("start first")
        };
        inputs.extend(["number", "goal"].map(|name| Field {
            name: name.into(),
            description: String::new(),
        }));
        events.push(Listen {
            on: Event::PrOpened,
            project: "~/api".into(),
            account: Some("pro".into()),
            values: [("goal".to_owned(), "review".to_owned())].into(),
        });
        store::save(&folder.0, &listening).expect("saved");
        let mut service = Service::new(folder.0.clone(), world.clone());
        *world.pull_requests.lock().expect("prs") = Ok(vec![pull_request(1)]);
        assert!(service.tick().is_empty());
        assert!(runs::list(&folder.0).expect("runs").0.is_empty());
        // Opened since, but asked for again only five minutes after.
        *world.pull_requests.lock().expect("prs") = Ok(vec![pull_request(1), pull_request(2)]);
        world.now.store(MIDNIGHT + 60, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        assert!(runs::list(&folder.0).expect("runs").0.is_empty());
        world.now.store(MIDNIGHT + 5 * 60, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        let all = runs::list(&folder.0).expect("runs").0;
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0].started_by,
            StartedBy::Event {
                what: "pull request #2 opened: Fix 2".into()
            }
        );
        assert_eq!(all[0].account.as_deref(), Some("pro"));
        assert_eq!(Path::new(&all[0].project), Path::new("/home/louis/api"));
        assert_eq!(*world.from.lock().expect("from"), [Some(2)]);
        assert_eq!(
            all[0].values,
            [
                ("goal".to_owned(), "review".to_owned()),
                ("number".to_owned(), "2".to_owned())
            ]
            .into()
        );
        // Still open later: no second run.
        world.now.store(MIDNIGHT + 10 * 60, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        assert_eq!(runs::list(&folder.0).expect("runs").0.len(), 1);
        assert_eq!(
            world.asked.lock().expect("asked").as_slice(),
            [Path::new("/home/louis/api")].repeat(3)
        );
    }

    #[test]
    fn pull_requests_that_cannot_be_listed_are_asked_for_again_and_said() {
        let folder = Folder::new("pull-request-broken");
        let world = fake(false);
        let mut listening = blueprint(Vec::new());
        let Kind::Start { events, .. } = &mut listening.nodes[0].kind else {
            panic!("start first")
        };
        events.push(Listen {
            on: Event::PrOpened,
            project: "/srv/api".into(),
            account: None,
            values: BTreeMap::new(),
        });
        store::save(&folder.0, &listening).expect("saved");
        let mut service = Service::new(folder.0.clone(), world.clone());
        *world.pull_requests.lock().expect("prs") = Err("gh is not logged in".into());
        assert_eq!(service.tick(), vec!["gh is not logged in".to_owned()]);
        assert!(!folder.0.join("events.json").exists());
        *world.pull_requests.lock().expect("prs") = Ok(vec![pull_request(4)]);
        world.now.store(MIDNIGHT + 20, Ordering::SeqCst);
        assert!(service.tick().is_empty());
        assert!(folder.0.join("events.json").exists());
        assert!(runs::list(&folder.0).expect("runs").0.is_empty());
    }

    #[test]
    fn nothing_is_asked_for_when_no_blueprint_listens() {
        let folder = Folder::new("pull-request-none");
        let world = fake(false);
        store::save(&folder.0, &blueprint(Vec::new())).expect("saved");
        let mut service = Service::new(folder.0.clone(), world.clone());
        assert!(service.tick().is_empty());
        assert!(world.asked.lock().expect("asked").is_empty());
        assert!(!folder.0.join("events.json").exists());
    }

    fn turn(session_id: &str, folder: &str) -> SessionTurn {
        SessionTurn {
            session_id: session_id.into(),
            key: format!("louis/{session_id}"),
            name: format!("Session {session_id}"),
            folder: PathBuf::from(folder),
            reply: "Done.".into(),
        }
    }

    #[test]
    fn a_session_of_the_project_that_finished_a_turn_starts_one_run() {
        let folder = Folder::new("turn");
        let world = fake(false);
        // Nothing listens: the sessions are not watched.
        store::save(&folder.0, &blueprint(Vec::new())).expect("saved");
        let mut service = Service::new(folder.0.clone(), world.clone());
        assert!(service.tick().is_empty());
        let mut listening = blueprint(Vec::new());
        listening.id = "listening".into();
        let Kind::Start { inputs, events, .. } = &mut listening.nodes[0].kind else {
            panic!("start first")
        };
        inputs.extend(["reply", "goal"].map(|name| Field {
            name: name.into(),
            description: String::new(),
        }));
        events.push(Listen {
            on: Event::SessionDone,
            project: "~/web".into(),
            account: None,
            values: [("goal".to_owned(), "check".to_owned())].into(),
        });
        store::save(&folder.0, &listening).expect("saved");
        let run_folder = folder.0.join("worktrees").join("x").join("web");
        *world.turns_ended.lock().expect("turns") = vec![
            turn("in", "/home/louis/web/src"),
            turn("out", "/home/louis/webshop"),
            turn("run", &run_folder.display().to_string()),
        ];
        assert!(service.tick().is_empty());
        assert_eq!(*world.watched.lock().expect("watched"), vec![false, true]);
        let all = runs::list(&folder.0).expect("runs").0;
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0].started_by,
            StartedBy::Event {
                what: "session « Session in » finished a turn".into()
            }
        );
        assert_eq!(Path::new(&all[0].project), Path::new("/home/louis/web"));
        assert_eq!(
            all[0].values,
            [
                ("goal".to_owned(), "check".to_owned()),
                ("reply".to_owned(), "Done.".to_owned())
            ]
            .into()
        );
        // The session of an agent of a run starts nothing.
        let mut run = all[0].clone();
        run.steps.push(crate::runs::Step {
            session: Some("agent".into()),
            ..run.steps[0].clone()
        });
        runs::save(&folder.0, &run).expect("saved");
        *world.turns_ended.lock().expect("turns") = vec![turn("agent", "/home/louis/web")];
        assert!(service.tick().is_empty());
        assert_eq!(runs::list(&folder.0).expect("runs").0.len(), 1);
    }
}
