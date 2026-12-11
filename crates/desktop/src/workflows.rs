//! The app's side of the workflows page (decisions 739, 744, 751, 752, 754): each pass runs in its
//! own thread, which steps the runner every second until it is over or the user stops it; it never
//! waits for the user. Its agent blocks run in real sessions, started and typed into as the app
//! does for the user.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kindric_core::workflow::{Event, State, Workflow};
use kindric_core::workflow_triggers::{self, PullRequest};
use kindric_core::workflow_runner::{Runner, Sessions};
use kindric_core::launcher::resolve_directory;
use kindric_core::workflow_store;

use crate::layout::PaneId;

/// How often a pass looks at its tools and sessions.
const STEP: Duration = Duration::from_secs(1);

/// A pass kindric left running when it closed is taken up if its file changed this recently;
/// an older one is closed: its tools and sessions are long gone (decision 786).
pub const RESUME_WITHIN: Duration = Duration::from_secs(24 * 3600);

/// Why a pass left running too long ago is closed.
pub const LEFT_BEHIND: &str = "kindric was closed while it ran";

type Start = Box<dyn Fn(Option<&str>, &str, &str) -> Result<(String, String), String> + Send>;
type TypeInto = Box<dyn Fn(&str, &str, &str) -> Result<(), String> + Send>;
type Working = Box<dyn Fn(&str, &str) -> bool + Send>;

/// What a pass needs from the app.
pub struct Live {
    /// Starts a session on an account (None: the project's) in a folder, under a name: its account
    /// and short id.
    pub start: Start,
    /// Types a prompt into a session, by account and short id, as the user would.
    pub type_into: TypeInto,
    /// Whether the session, by account and short id, works or waits for the user; gone: false.
    pub working: Working,
}

/// A session as a pass keeps it: `account/short id`.
fn key(account: &str, short_id: &str) -> String {
    format!("{account}/{short_id}")
}

fn split(session: &str) -> Result<(&str, &str), String> {
    session.split_once('/').ok_or_else(|| format!("« {session} » names no session"))
}

impl Sessions for Live {
    fn start(&self, account: Option<&str>, directory: &str, name: &str, prompt: &str) -> Result<String, String> {
        let (account, short_id) = (self.start)(account, directory, name)?;
        (self.type_into)(&account, &short_id, prompt)?;
        Ok(key(&account, &short_id))
    }

    fn tell(&self, session: &str, prompt: &str) -> Result<(), String> {
        let (account, short_id) = split(session)?;
        (self.type_into)(account, short_id, prompt)
    }

    fn is_working(&self, session: &str) -> bool {
        split(session).is_ok_and(|(account, short_id)| (self.working)(account, short_id))
    }
}

/// The passes started since the app opened that still run, and the last one of each workflow
/// (decision 760: a workflow may run several times at once).
#[derive(Default)]
pub struct Passes {
    started: Mutex<Vec<Started>>,
    /// The sessions named in each pass's file, with when the file last changed: a file is read
    /// again only once it changed.
    sessions: Mutex<HashMap<PathBuf, (SystemTime, Vec<String>)>>,
}

/// A pass started since the app opened.
struct Started {
    id: String,
    slug: String,
    stop: mpsc::Sender<()>,
    /// Set by its thread once the pass is over.
    over: Arc<AtomicBool>,
    /// The tab it was started from (decision 764); none: on its own, or from the overview.
    tab: Option<PaneId>,
}

/// A new pass's id, `<slug>-<milliseconds>`: the next millisecond when a pass of the same workflow
/// started in the same one, so that two passes never share a file.
fn new_id(root: &Path, slug: &str) -> String {
    let mut millis = now_millis();
    while root.join("runs").join(format!("{slug}-{millis}.json")).exists() {
        millis += 1;
    }
    format!("{slug}-{millis}")
}

impl Passes {
    /// Starts a pass of the workflow `name` from `input`, from the tab `tab` (none: on its own, or
    /// from the overview); its id. Refused while a workflow cannot run, with its problems.
    pub fn start(&self, root: &Path, home: &Path, tab: Option<PaneId>, name: &str, input: &str, live: Live) -> Result<String, Vec<String>> {
        let workflow = workflow_store::read(root, name).map_err(|problem| vec![problem])?;
        let slug = workflow_store::slug(&workflow.name).unwrap_or_else(|| "workflow".to_string());
        let mut started = self.started();
        let id = new_id(root, &slug);
        let runner = Runner::new(&id, workflow, input, root, home)?;
        runner.save().map_err(|error| vec![format!("cannot save the pass: {error}")])?;
        launch(&mut started, slug, tab, runner, live);
        Ok(id)
    }

    /// Takes up the passes kindric left running when it closed (decision 786): each one whose
    /// file changed within RESUME_WITHIN goes on from where it was, as if started on its own; an
    /// older one is closed, its blocks at work failed (LEFT_BEHIND). Call it once, when the app
    /// starts and knows its sessions. The problems met, one sentence each.
    pub fn resume(&self, root: &Path, home: &Path, live: impl Fn() -> Live) -> Vec<String> {
        let mut problems = Vec::new();
        for (id, age) in left_running(root) {
            let mut runner = match Runner::resume(&id, root, home) {
                Ok(runner) => runner,
                Err(problem) => {
                    problems.push(problem);
                    continue;
                }
            };
            if age > RESUME_WITHIN {
                runner.end(LEFT_BEHIND);
                if let Err(error) = runner.save() {
                    problems.push(format!("cannot close the pass {id}: {error}"));
                }
                continue;
            }
            let slug = workflow_store::slug(&runner.run().workflow().name).unwrap_or_else(|| "workflow".to_string());
            launch(&mut self.started(), slug, None, runner, live());
        }
        problems
    }

    fn started(&self) -> std::sync::MutexGuard<'_, Vec<Started>> {
        self.started.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The last pass started of the workflow `name`, if any since the app opened.
    pub fn last(&self, name: &str) -> Option<String> {
        let slug = workflow_store::slug(name)?;
        self.started().iter().rev().find(|pass| pass.slug == slug).map(|pass| pass.id.clone())
    }

    /// The tab the pass `id` was started from; none when it started on its own, from the overview,
    /// or before the app opened.
    pub fn tab_of(&self, id: &str) -> Option<PaneId> {
        self.started().iter().find(|pass| pass.id == id).and_then(|pass| pass.tab)
    }

    /// The passes the bar shows: every one that runs, and the last of each workflow.
    pub fn ids(&self) -> Vec<String> {
        let started = self.started();
        let mut ids: Vec<String> = started.iter().enumerate().filter(|(at, pass)| !pass.over.load(Ordering::SeqCst) || is_last(&started, *at)).map(|(_, pass)| pass.id.clone()).collect();
        ids.sort();
        ids
    }

    /// Whether a pass of the workflow `name` still runs.
    pub fn running(&self, name: &str) -> bool {
        let Some(slug) = workflow_store::slug(name) else {
            return false;
        };
        self.started().iter().any(|pass| pass.slug == slug && !pass.over.load(Ordering::SeqCst))
    }

    /// Every session a pass started, of every pass kept under `root` (decision 762: they show only
    /// under their pass), as `account/short id`, sorted.
    pub fn sessions(&self, root: &Path) -> Vec<String> {
        let mut known = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let files: Vec<(PathBuf, SystemTime)> = std::fs::read_dir(root.join("runs"))
            .map(|entries| {
                entries
                    .filter_map(|entry| {
                        let path = entry.ok()?.path();
                        let changed = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok()?;
                        (path.extension()? == "json").then_some((path, changed))
                    })
                    .collect()
            })
            .unwrap_or_default();
        known.retain(|path, _| files.iter().any(|(file, _)| file == path));
        for (path, changed) in files {
            if known.get(&path).is_some_and(|(seen, _)| *seen == changed) {
                continue;
            }
            known.insert(path.clone(), (changed, sessions_of(&path)));
        }
        let mut all: Vec<String> = known.values().flat_map(|(_, sessions)| sessions.iter().cloned()).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Stops the pass `id`.
    pub fn stop(&self, id: &str) -> Result<(), String> {
        let started = self.started();
        let gone = || format!("the pass {id} is over already");
        let pass = started.iter().find(|pass| pass.id == id).ok_or_else(gone)?;
        pass.stop.send(()).map_err(|_| gone())
    }
}

/// The sessions a pass's file names; none when it cannot be read.
fn sessions_of(file: &Path) -> Vec<String> {
    let Some(pass) = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else {
        return Vec::new();
    };
    pass["sessions"].as_object().map(|sessions| sessions.values().filter_map(|session| session.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// Runs `runner` in its own thread until it is over or stopped, and keeps it in `started`; what
/// is over goes, but for the last pass of each workflow, which the bar and the page show.
fn launch(started: &mut Vec<Started>, slug: String, tab: Option<PaneId>, runner: Runner, live: Live) {
    let id = runner.id.clone();
    let (stop, stops) = mpsc::channel();
    let over = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&over);
    thread::spawn(move || {
        drive(runner, &live, &stops);
        done.store(true, Ordering::SeqCst);
    });
    started.push(Started { id, slug, stop, over, tab });
    let kept: Vec<bool> = (0..started.len()).map(|at| !started[at].over.load(Ordering::SeqCst) || is_last(started, at)).collect();
    let mut kept = kept.into_iter();
    started.retain(|_| kept.next().unwrap_or(true));
}

/// The passes whose file under `root` says they still run, with how long ago it last changed:
/// the app that ran them closed (Passes::resume). By id.
fn left_running(root: &Path) -> Vec<(String, Duration)> {
    let Ok(entries) = std::fs::read_dir(root.join("runs")) else {
        return Vec::new();
    };
    let mut found: Vec<(String, Duration)> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let id = path.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            let state = pass_state(root, &id).ok()?;
            if state["state"] != "working" {
                return None;
            }
            let age = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok()?.elapsed().unwrap_or_default();
            Some((id, age))
        })
        .collect();
    found.sort();
    found
}

/// Whether the pass at `at` is the last started of its workflow.
fn is_last(started: &[Started], at: usize) -> bool {
    started[at + 1..].iter().all(|later| later.slug != started[at].slug)
}

/// Steps the pass until it is over or stopped.
fn drive(mut runner: Runner, live: &dyn Sessions, stops: &mpsc::Receiver<()>) {
    loop {
        if stops.try_recv().is_ok() {
            runner.stop();
        }
        // What went wrong in a step is kept in the pass's file, on the block that failed; a save
        // that fails is tried again at the next step.
        let _ = runner.step(live);
        if runner.run().state() == State::Over {
            let _ = runner.save();
            return;
        }
        thread::sleep(STEP);
    }
}

/// What the session asked to help with the workflow `name` is told (decision 752).
pub fn ask_prompt(name: &str, request: &str) -> String {
    format!(
        "Use the kindric-workflows skill. The user has the kindric workflow « {name} » open in kindric's workflows page and asks you:\n\n{}\n\n\
Read it with read_workflow first, then change it with write_workflow, as many times as needed: the page shows each version you write. \
The user may move or change blocks meanwhile, so read it again before each write. Never run it: the user does.",
        request.trim()
    )
}

/// The folder the helping session starts in: the workflow's own folder, else the first folder its
/// blocks name, else home.
pub fn ask_folder(workflow: &kindric_core::workflow::Workflow) -> String {
    workflow.folders().into_iter().next().unwrap_or_else(|| "~".to_string())
}

/// The state of the pass `id`, as its file keeps it, for the page.
pub fn pass_state(root: &Path, id: &str) -> Result<serde_json::Value, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("« {id} » is no pass"));
    }
    let file: PathBuf = root.join("runs").join(format!("{id}.json"));
    let text = std::fs::read_to_string(&file).map_err(|error| format!("cannot read the pass {id}: {error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("the pass {id} cannot be read: {error}"))
}

/// When the last pass of the workflow `slug` started, in milliseconds since the epoch, read from
/// the names of the passes kept (`runs/<slug>-<millis>.json`), so that it holds after a restart.
pub fn last_start(root: &Path, slug: &str) -> Option<u128> {
    let prefix = format!("{slug}-");
    std::fs::read_dir(root.join("runs"))
        .ok()?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let millis = name.strip_suffix(".json")?.strip_prefix(&prefix)?;
            if millis.is_empty() || !millis.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            millis.parse::<u128>().ok()
        })
        .max()
}

/// The workflows kindric starts on its own now (decision 754), with their input: each one that has
/// a schedule, can run, is not running, and whose last pass started long enough ago.
pub fn due_now(root: &Path, passes: &Passes, now: u128) -> Vec<(String, String)> {
    let Ok(list) = workflow_store::list(root) else {
        return Vec::new();
    };
    list.into_iter()
        .filter(|summary| summary.problems.is_empty())
        .filter_map(|summary| {
            let workflow = workflow_store::read(root, &summary.name).ok()?;
            let schedule = workflow.schedule?;
            let slug = workflow_store::slug(&workflow.name)?;
            let kindric_core::workflow::Schedule::Every { input, .. } = &schedule else {
                return None;
            };
            let due = schedule.due(last_start(root, &slug), now) && !passes.running(&workflow.name);
            due.then(|| (workflow.name, input.clone()))
        })
        .collect()
}

/// The workflows that can run and start on `event` (decision 766).
pub fn listening(root: &Path, event: Event) -> Vec<Workflow> {
    let Ok(list) = workflow_store::list(root) else {
        return Vec::new();
    };
    list.into_iter()
        .filter(|summary| summary.problems.is_empty())
        .filter_map(|summary| workflow_store::read(root, &summary.name).ok())
        .filter(|workflow| workflow.schedule.as_ref().and_then(|schedule| schedule.event()) == Some(event))
        .collect()
}

/// The names of the workflows of `listening` that a session of the tab `tab` starts when it
/// finishes a turn: those whose tabs (workflow_tabs) hold it.
pub fn started_by_turn(listening: &[Workflow], tab: PaneId, home: &Path, owner_of: impl Fn(&Path) -> PaneId) -> Vec<String> {
    listening.iter().filter(|workflow| workflow_tabs(&workflow.folders(), home, &owner_of).contains(&tab)).map(|workflow| workflow.name.clone()).collect()
}

/// The passes pull requests start now (decision 766): for each workflow started by one and due a
/// look, the pull requests `look` finds open in its folder (the first it works in) and it has not
/// seen; each with the workflow's name, the pass's input and the folder.
pub fn pull_request_starts(root: &Path, home: &Path, now: u128, look: impl Fn(&Path) -> Result<Vec<PullRequest>, String>) -> Vec<(String, String, PathBuf)> {
    let mut starts = Vec::new();
    for workflow in listening(root, Event::PrOpened) {
        let Some(slug) = workflow_store::slug(&workflow.name) else {
            continue;
        };
        if !workflow_triggers::pr_look_due(root, &slug, now) {
            continue;
        }
        let first = workflow.folders().into_iter().next().unwrap_or_default();
        let folder = resolve_directory(&first, home).map_err(|error| format!("the folder « {first} » of this workflow: {error}"));
        let open = folder.as_ref().map_err(String::clone).and_then(|folder| look(folder));
        let Ok(fresh) = workflow_triggers::new_pull_requests(root, &slug, open, now) else {
            continue;
        };
        if let Ok(folder) = folder {
            starts.extend(fresh.iter().map(|pr| (workflow.name.clone(), workflow_triggers::pr_input(pr), folder.clone())));
        }
    }
    starts
}

/// Milliseconds since the epoch.
pub fn now_millis() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis())
}

/// The passes `ids` as the bar shows them: each one's state, with `age`, the seconds since it last
/// changed. A pass whose file cannot be read is left out.
pub fn passes_for_bar(root: &Path, ids: &[String]) -> Vec<serde_json::Value> {
    ids.iter()
        .filter_map(|id| {
            let mut state = pass_state(root, id).ok()?;
            let changed = std::fs::metadata(root.join("runs").join(format!("{id}.json"))).and_then(|meta| meta.modified()).ok();
            let age = changed.and_then(|at| at.elapsed().ok()).map_or(0, |since| since.as_secs());
            state["age"] = serde_json::json!(age);
            Some(state)
        })
        .collect()
}

/// The tabs a pass started on its own or from the overview shows in (decision 761): those of its
/// workflow (workflow_tabs). One started from a tab shows only there (decision 764, shown_tabs).
pub fn pass_tabs(pass: &serde_json::Value, home: &Path, owner_of: impl Fn(&Path) -> PaneId) -> Vec<PaneId> {
    let workflow = serde_json::from_value::<kindric_core::workflow::Workflow>(pass["run"]["workflow"].clone());
    workflow_tabs(&workflow.map(|workflow| workflow.folders()).unwrap_or_default(), home, owner_of)
}

/// The tabs a workflow belongs to (decisions 761, 763), from its `folders` (Workflow::folders):
/// those of the projects they are in, by `owner_of`, the tab a folder belongs to; when none of them
/// exists, the tab of the home folder. Each tab once, in the folders' order.
pub fn workflow_tabs(folders: &[String], home: &Path, owner_of: impl Fn(&Path) -> PaneId) -> Vec<PaneId> {
    let folders = folders.iter().filter_map(|text| resolve_directory(text, home).ok());
    let mut tabs: Vec<PaneId> = Vec::new();
    for tab in folders.map(|folder| owner_of(&folder)) {
        if !tabs.contains(&tab) {
            tabs.push(tab);
        }
    }
    if tabs.is_empty() {
        tabs.push(owner_of(home));
    }
    tabs
}

/// The tabs the bar shows a pass in (decision 764): the tab it was started from while that tab is
/// open (`open`), else `of_workflow` (pass_tabs).
pub fn shown_tabs(started_from: Option<PaneId>, open: impl Fn(PaneId) -> bool, of_workflow: impl FnOnce() -> Vec<PaneId>) -> Vec<PaneId> {
    match started_from.filter(|tab| open(*tab)) {
        Some(tab) => vec![tab],
        None => of_workflow(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-desktop-workflows-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn fake(typed: Arc<AtomicUsize>, refuse: bool) -> Live {
        Live {
            start: Box::new(move |account, _, _| if refuse { Err("no account".into()) } else { Ok((account.unwrap_or("louis").to_string(), "abcd1234".into())) }),
            type_into: Box::new(move |_, _, _| {
                typed.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
            working: Box::new(|_, _| true),
        }
    }

    fn save(root: &Path) {
        let workflow = json!({ "name": "Review", "blocks": [
            { "id": "judge", "kind": { "type": "agent", "directory": "~", "prompt": "Judge {{input}}",
              "output": [ { "name": "ok", "kind": "yes_no" } ] } } ] });
        workflow_store::write(root, &workflow).unwrap();
    }

    /// Reads the pass until `done` holds, at most 5 s.
    fn wait_for(root: &Path, id: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        wait(root, id, 100, done)
    }

    /// The same, at most 10 s.
    fn wait_for_long(root: &Path, id: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        wait(root, id, 200, done)
    }

    fn wait(root: &Path, id: &str, tries: u32, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        for _ in 0..tries {
            if let Ok(state) = pass_state(root, id)
                && done(&state)
            {
                return state;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("{:?}", pass_state(root, id));
    }

    #[test]
    fn a_pass_starts_its_agent_in_a_session_and_ends_with_its_output() {
        let root = temp_root("pass");
        save(&root);
        let typed = Arc::new(AtomicUsize::new(0));
        let passes = Passes::default();
        let id = passes.start(&root, &std::env::temp_dir(), None, "review", "#118", fake(typed.clone(), false)).unwrap();
        assert_eq!(passes.last("Review").as_deref(), Some(id.as_str()));
        assert_eq!(passes.ids(), vec![id.clone()], "the bar knows the pass");
        let state = wait_for(&root, &id, |state| state["sessions"]["judge"] == "louis/abcd1234");
        assert_eq!(state["state"], "working");
        assert_eq!(typed.load(Ordering::SeqCst), 1, "the task typed once into the new session");
        let tickets = std::fs::read_dir(root.join("tickets")).unwrap().next().unwrap().unwrap().path();
        let ticket = tickets.file_stem().unwrap().to_string_lossy().into_owned();
        kindric_core::workflow_output::give(&root, &ticket, &json!({ "ok": true })).unwrap();
        let over = wait_for(&root, &id, |state| state["state"] == "over");
        assert_eq!(over["run"]["blocks"]["judge"]["status"]["state"], "done");
        let bar = passes_for_bar(&root, &[id.clone(), "gone-1".into()]);
        assert_eq!(bar.len(), 1, "a pass without its file is left out");
        assert_eq!(bar[0]["run"]["workflow"]["name"], "Review", "the bar names the workflow");
        assert!(bar[0]["age"].as_u64().is_some_and(|age| age < 60));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_that_cannot_start_fails_without_waiting_for_the_user() {
        let root = temp_root("refused-pass");
        save(&root);
        let passes = Passes::default();
        let id = passes.start(&root, &std::env::temp_dir(), None, "Review", "", fake(Arc::new(AtomicUsize::new(0)), true)).unwrap();
        // Five tries, a second apart.
        let over = wait_for_long(&root, &id, |state| state["state"] == "over");
        assert_eq!(over["run"]["blocks"]["judge"]["status"], json!({ "state": "failed", "reason": "no account (tried 5 times)" }));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn listener(root: &Path, name: &str, on: &str, folder: &str) {
        let workflow = json!({ "name": name, "folder": folder, "schedule": { "on": on }, "blocks": [
            { "id": "s", "kind": { "type": "script", "command": "true", "directory": folder } } ] });
        workflow_store::write(root, &workflow).unwrap();
    }

    #[test]
    fn a_turn_that_ends_starts_the_workflows_of_its_project_only() {
        let root = temp_root("turn");
        let home = temp_root("turn-home");
        for folder in ["web", "api"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        listener(&root, "Web check", "session_done", "~/web");
        listener(&root, "Api check", "session_done", "~/api");
        listener(&root, "Web PRs", "pr_opened", "~/web");
        save(&root);
        let listening = listening(&root, Event::SessionDone);
        let mut names: Vec<_> = listening.iter().map(|workflow| workflow.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Api check", "Web check"], "neither a PR workflow nor one with no schedule");
        let owner_of = |folder: &Path| if folder.starts_with(home.join("web")) { 2 } else if folder.starts_with(home.join("api")) { 1 } else { 0 };
        assert_eq!(started_by_turn(&listening, 2, &home, owner_of), ["Web check"]);
        assert_eq!(started_by_turn(&listening, 0, &home, owner_of), Vec::<String>::new(), "a session of no project starts neither");
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_new_pull_request_starts_a_pass_in_the_workflow_folder() {
        let root = temp_root("prs");
        let home = temp_root("prs-home");
        std::fs::create_dir_all(home.join("web")).unwrap();
        listener(&root, "Web PRs", "pr_opened", "~/web");
        let pr = |number: u64| PullRequest { number, title: "t".into(), branch: "b".into(), url: "u".into() };
        let asked = std::sync::Mutex::new(Vec::new());
        let look = |folder: &Path| {
            asked.lock().unwrap().push(folder.to_path_buf());
            Ok(vec![pr(1), pr(2)])
        };
        assert!(pull_request_starts(&root, &home, 1_000, look).is_empty(), "the first look starts nothing");
        assert_eq!(asked.lock().unwrap().clone(), vec![home.join("web")], "gh is asked in the workflow's folder");
        assert!(pull_request_starts(&root, &home, 2_000, look).is_empty(), "not due yet: gh is not asked");
        assert_eq!(asked.lock().unwrap().len(), 1);
        let later = 1_000 + 5 * 60_000;
        let starts = pull_request_starts(&root, &home, later, |_: &Path| Ok(vec![pr(1), pr(2), pr(3)]));
        assert_eq!(starts, vec![("Web PRs".to_string(), workflow_triggers::pr_input(&pr(3)), home.join("web"))]);
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_scheduled_workflow_is_due_at_first_then_after_its_minutes_and_never_twice_at_once() {
        let root = temp_root("schedule");
        let workflow = json!({ "name": "Nightly", "schedule": { "every_minutes": 60, "input": "main" }, "blocks": [
            { "id": "judge", "kind": { "type": "agent", "directory": "~", "prompt": "Judge {{input}}",
              "output": [ { "name": "ok", "kind": "yes_no" } ] } } ] });
        workflow_store::write(&root, &workflow).unwrap();
        save(&root);
        let passes = Passes::default();
        assert_eq!(due_now(&root, &passes, 10_000_000), vec![("Nightly".to_string(), "main".to_string())], "never started: now; Review has no schedule");
        let id = passes.start(&root, &std::env::temp_dir(), None, "Nightly", "main", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap();
        let started = last_start(&root, "nightly").unwrap();
        assert_eq!(id, format!("nightly-{started}"));
        assert!(due_now(&root, &passes, started + 61 * 60_000).is_empty(), "still running: not twice at once");
        passes.stop(&id).unwrap();
        wait_for(&root, &id, |state| state["state"] == "over");
        assert!(due_now(&root, &passes, started + 59 * 60_000).is_empty(), "not an hour yet");
        assert_eq!(due_now(&root, &passes, started + 60 * 60_000).len(), 1);
        std::fs::write(root.join("runs").join("nightly-docs-99.json"), "{}").unwrap();
        assert_eq!(last_start(&root, "nightly"), Some(started), "another workflow's pass is not this one's");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_pass_left_running_goes_on_after_a_restart_and_an_old_one_is_closed() {
        let root = temp_root("resume");
        save(&root);
        let workflow = workflow_store::read(&root, "Review").unwrap();
        for id in ["review-1", "review-2"] {
            Runner::new(id, workflow.clone(), "#1", &root, &std::env::temp_dir()).unwrap().save().unwrap();
        }
        let old = std::fs::File::options().write(true).open(root.join("runs").join("review-1.json")).unwrap();
        old.set_modified(SystemTime::now() - RESUME_WITHIN - Duration::from_secs(60)).unwrap();
        drop(old);
        let mut stopped = Runner::new("review-3", workflow, "", &root, &std::env::temp_dir()).unwrap();
        stopped.end("stopped by the user");
        stopped.save().unwrap();
        let typed = Arc::new(AtomicUsize::new(0));
        let passes = Passes::default();
        assert!(passes.resume(&root, &std::env::temp_dir(), || fake(typed.clone(), false)).is_empty());
        assert_eq!(passes.ids(), vec!["review-2".to_string()], "only the recent pass that ran is taken up");
        assert!(passes.running("Review"));
        let closed = pass_state(&root, "review-1").unwrap();
        assert_eq!(closed["state"], "over");
        assert_eq!(closed["run"]["blocks"]["judge"]["status"]["state"], "pending", "nothing ran: nothing failed");
        let state = wait_for(&root, "review-2", |state| state["sessions"]["judge"] == "louis/abcd1234");
        assert_eq!(state["state"], "working");
        assert_eq!(typed.load(Ordering::SeqCst), 1);
        passes.stop("review-2").unwrap();
        wait_for(&root, "review-2", |state| state["state"] == "over");
        thread::sleep(Duration::from_millis(1200));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_stop_ends_the_pass() {
        let root = temp_root("stop");
        save(&root);
        let passes = Passes::default();
        let id = passes.start(&root, &std::env::temp_dir(), None, "Review", "", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap();
        wait_for(&root, &id, |state| state["sessions"]["judge"] == "louis/abcd1234");
        passes.stop(&id).unwrap();
        wait_for(&root, &id, |state| state["state"] == "over");
        thread::sleep(Duration::from_millis(1200));
        assert!(passes.stop(&id).is_err(), "the thread is gone");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_workflow_runs_twice_at_once_and_each_pass_stops_on_its_own() {
        let root = temp_root("twice");
        save(&root);
        let passes = Passes::default();
        let first = passes.start(&root, &std::env::temp_dir(), Some(4), "Review", "#1", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap();
        let second = passes.start(&root, &std::env::temp_dir(), None, "Review", "#2", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap();
        assert_ne!(first, second);
        assert_eq!((passes.tab_of(&first), passes.tab_of(&second)), (Some(4), None), "each pass knows the tab it was started from");
        assert_eq!(passes.last("Review").as_deref(), Some(second.as_str()));
        let mut both = vec![first.clone(), second.clone()];
        both.sort();
        assert_eq!(passes.ids(), both, "the bar shows both");
        wait_for(&root, &first, |state| state["sessions"]["judge"] == "louis/abcd1234");
        wait_for(&root, &second, |state| state["sessions"]["judge"] == "louis/abcd1234");
        assert!(passes.running("Review"));
        passes.stop(&first).unwrap();
        wait_for(&root, &first, |state| state["state"] == "over");
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(pass_state(&root, &second).unwrap()["state"], "working", "the other pass goes on");
        assert!(passes.running("Review"));
        assert_eq!(passes.ids(), vec![second.clone()], "an earlier pass that is over leaves the bar");
        passes.stop(&second).unwrap();
        wait_for(&root, &second, |state| state["state"] == "over");
        thread::sleep(Duration::from_millis(1200));
        assert!(!passes.running("Review"));
        assert_eq!(passes.ids(), vec![second.clone()], "the last one stays, as before");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn two_passes_started_in_the_same_millisecond_get_their_own_file() {
        let root = temp_root("same-millisecond");
        std::fs::create_dir_all(root.join("runs")).unwrap();
        let now = now_millis();
        for millis in now..now + 1000 {
            std::fs::write(root.join("runs").join(format!("review-{millis}.json")), "{}").unwrap();
        }
        let id = new_id(&root, "review");
        let millis: u128 = id.strip_prefix("review-").unwrap().parse().unwrap();
        assert!(millis >= now + 1000, "{id}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_pass_shows_in_the_tabs_of_its_blocks_folders() {
        let home = temp_root("tabs");
        for folder in ["api/src", "web"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        // Tab 1 holds the project ~/api, tab 2 ~/web; anything else belongs to tab 0, "other".
        let owner_of = |folder: &Path| if folder.starts_with(home.join("api")) { 1 } else if folder.starts_with(home.join("web")) { 2 } else { 0 };
        let pass = |folders: &[&str]| {
            let blocks: Vec<_> = folders.iter().map(|folder| json!({ "id": "b", "kind": { "type": "script", "command": "true", "directory": folder } })).collect();
            json!({ "run": { "workflow": { "name": "w", "blocks": blocks } } })
        };
        assert_eq!(pass_tabs(&pass(&["~/web", "~/api/src", "~/web"]), &home, owner_of), vec![2, 1], "each tab once, in the blocks' order");
        assert_eq!(pass_tabs(&pass(&["~/gone"]), &home, owner_of), vec![0], "no folder that exists: the home folder's tab");
        let page = json!({ "run": { "workflow": { "name": "w", "blocks": [ { "id": "p", "kind": { "type": "page", "url": "https://x" } } ] } } });
        assert_eq!(pass_tabs(&page, &home, owner_of), vec![0]);
        let mut made_in_api = pass(&["~/web"]);
        made_in_api["run"]["workflow"]["folder"] = json!("~/api");
        assert_eq!(pass_tabs(&made_in_api, &home, owner_of), vec![1, 2], "the project it was made in first");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_pass_shows_only_in_the_tab_it_was_started_from_while_that_tab_is_open() {
        let of_workflow = || vec![2, 0];
        assert_eq!(shown_tabs(Some(3), |_| true, of_workflow), vec![3]);
        assert_eq!(shown_tabs(Some(3), |_| false, of_workflow), vec![2, 0], "its tab closed: the tabs of its workflow");
        assert_eq!(shown_tabs(None, |_| true, of_workflow), vec![2, 0], "started on its own or from the overview");
    }

    #[test]
    fn a_workflow_belongs_to_the_tabs_of_its_folders() {
        let home = temp_root("workflow-tabs");
        std::fs::create_dir_all(home.join("web")).unwrap();
        let owner_of = |folder: &Path| if folder.starts_with(home.join("web")) { 2 } else { 0 };
        let folders = |list: &[&str]| list.iter().map(|text| text.to_string()).collect::<Vec<_>>();
        assert_eq!(workflow_tabs(&folders(&["~/web", "~"]), &home, owner_of), vec![2, 0]);
        assert_eq!(workflow_tabs(&folders(&["~/web"]), &home, owner_of), vec![2], "not in « other »");
        assert_eq!(workflow_tabs(&[], &home, owner_of), vec![0], "no folder: « other »");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_sessions_of_every_pass_kept_are_known_even_after_a_restart() {
        let root = temp_root("sessions");
        std::fs::create_dir_all(root.join("runs")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join("runs").join(name), text).unwrap();
        write("review-1.json", r#"{ "sessions": { "judge": "louis/aaaa1111", "fix": "pro/bbbb2222" } }"#);
        write("docs-2.json", r#"{ "sessions": { "write": "louis/aaaa1111" } }"#);
        write("broken-3.json", "not json");
        write("notes.txt", r#"{ "sessions": { "x": "louis/cccc3333" } }"#);
        let passes = Passes::default();
        assert_eq!(passes.sessions(&root), vec!["louis/aaaa1111", "pro/bbbb2222"]);
        thread::sleep(Duration::from_millis(20));
        write("docs-2.json", r#"{ "sessions": { "write": "louis/dddd4444" } }"#);
        std::fs::remove_file(root.join("runs").join("review-1.json")).unwrap();
        assert_eq!(passes.sessions(&root), vec!["louis/dddd4444"], "a changed file is read again, a removed one forgotten");
        assert!(Passes::default().sessions(&root.join("nothing")).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_helping_session_is_told_the_workflow_the_skill_and_never_to_run_it() {
        let prompt = ask_prompt("Review", "  add a block that posts the verdict on Slack \n");
        assert!(prompt.starts_with("Use the kindric-workflows skill. The user has the kindric workflow « Review » open"));
        assert!(prompt.contains("\n\nadd a block that posts the verdict on Slack\n\n"));
        assert!(prompt.ends_with("Never run it: the user does."));
        let workflow: kindric_core::workflow::Workflow = serde_json::from_value(json!({ "name": "w", "blocks": [
            { "id": "p", "kind": { "type": "page", "url": "https://x" } },
            { "id": "s", "kind": { "type": "script", "command": "true", "directory": "~/Dev/app" } } ] }))
        .unwrap();
        assert_eq!(ask_folder(&workflow), "~/Dev/app");
        assert_eq!(ask_folder(&serde_json::from_value(json!({ "name": "w", "blocks": [] })).unwrap()), "~");
    }

    #[test]
    fn a_workflow_that_cannot_run_is_not_started() {
        let root = temp_root("refused");
        let passes = Passes::default();
        let refused = passes.start(&root, &std::env::temp_dir(), None, "nothing", "", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap_err();
        assert!(refused[0].starts_with("no workflow is named « nothing »"));
        assert!(pass_state(&root, "../x").is_err());
    }
}
