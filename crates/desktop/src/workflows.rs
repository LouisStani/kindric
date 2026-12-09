//! The app's side of the workflows page (decisions 739, 744, 751, 752, 754): each pass runs in its
//! own thread, which steps the runner every second until it is over or the user stops it; it never
//! waits for the user. Its agent blocks run in real sessions, started and typed into as the app
//! does for the user.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kindric_core::workflow::State;
use kindric_core::workflow_runner::{Runner, Sessions};
use kindric_core::workflow_store;

/// How often a pass looks at its tools and sessions.
const STEP: Duration = Duration::from_secs(1);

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

/// The passes started since the app opened: the last one of each workflow, and how to stop it.
#[derive(Default)]
pub struct Passes {
    by_workflow: Mutex<HashMap<String, (String, mpsc::Sender<()>)>>,
}

fn new_id(name: &str) -> String {
    let slug = workflow_store::slug(name).unwrap_or_else(|| "workflow".to_string());
    format!("{slug}-{}", now_millis())
}

impl Passes {
    /// Starts a pass of the workflow `name` from `input`; its id. Refused while a workflow cannot
    /// run, with its problems.
    pub fn start(&self, root: &Path, home: &Path, name: &str, input: &str, live: Live) -> Result<String, Vec<String>> {
        let workflow = workflow_store::read(root, name).map_err(|problem| vec![problem])?;
        let id = new_id(&workflow.name);
        let runner = Runner::new(&id, workflow, input, root, home)?;
        runner.save().map_err(|error| vec![format!("cannot save the pass: {error}")])?;
        let (send, stops) = mpsc::channel();
        thread::spawn(move || drive(runner, &live, &stops));
        let slug = workflow_store::slug(name).unwrap_or_default();
        self.by_workflow.lock().unwrap_or_else(PoisonError::into_inner).insert(slug, (id.clone(), send));
        Ok(id)
    }

    /// The last pass started of the workflow `name`, if any since the app opened.
    pub fn last(&self, name: &str) -> Option<String> {
        let slug = workflow_store::slug(name)?;
        self.by_workflow.lock().unwrap_or_else(PoisonError::into_inner).get(&slug).map(|(id, _)| id.clone())
    }

    /// The last pass of each workflow started since the app opened, for the bar.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.by_workflow.lock().unwrap_or_else(PoisonError::into_inner).values().map(|(id, _)| id.clone()).collect();
        ids.sort();
        ids
    }

    /// Whether the last pass started of the workflow `name` still runs.
    pub fn running(&self, root: &Path, name: &str) -> bool {
        self.last(name).and_then(|id| pass_state(root, &id).ok()).is_some_and(|state| state["state"] != "over")
    }

    /// Stops the pass `id`.
    pub fn stop(&self, id: &str) -> Result<(), String> {
        let passes = self.by_workflow.lock().unwrap_or_else(PoisonError::into_inner);
        let sender = passes.values().find(|(pass, _)| pass == id).map(|(_, sender)| sender);
        let gone = || format!("the pass {id} is over already");
        sender.ok_or_else(gone)?.send(()).map_err(|_| gone())
    }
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

/// The folder the helping session starts in: the first folder the workflow's blocks name, else home.
pub fn ask_folder(workflow: &kindric_core::workflow::Workflow) -> String {
    use kindric_core::workflow::Kind;
    workflow
        .blocks
        .iter()
        .find_map(|block| match &block.kind {
            Kind::Agent { directory, .. } | Kind::Script { directory, .. } if !directory.trim().is_empty() => Some(directory.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "~".to_string())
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
            let due = schedule.due(last_start(root, &slug), now) && !passes.running(root, &workflow.name);
            due.then_some((workflow.name, schedule.input))
        })
        .collect()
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
        let id = passes.start(&root, &std::env::temp_dir(), "review", "#118", fake(typed.clone(), false)).unwrap();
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
        let id = passes.start(&root, &std::env::temp_dir(), "Review", "", fake(Arc::new(AtomicUsize::new(0)), true)).unwrap();
        // Five tries, a second apart.
        let over = wait_for_long(&root, &id, |state| state["state"] == "over");
        assert_eq!(over["run"]["blocks"]["judge"]["status"], json!({ "state": "failed", "reason": "no account (tried 5 times)" }));
        std::fs::remove_dir_all(&root).unwrap();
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
        let id = passes.start(&root, &std::env::temp_dir(), "Nightly", "main", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap();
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
    fn a_stop_ends_the_pass() {
        let root = temp_root("stop");
        save(&root);
        let passes = Passes::default();
        let id = passes.start(&root, &std::env::temp_dir(), "Review", "", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap();
        wait_for(&root, &id, |state| state["sessions"]["judge"] == "louis/abcd1234");
        passes.stop(&id).unwrap();
        wait_for(&root, &id, |state| state["state"] == "over");
        thread::sleep(Duration::from_millis(1200));
        assert!(passes.stop(&id).is_err(), "the thread is gone");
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
        let refused = passes.start(&root, &std::env::temp_dir(), "nothing", "", fake(Arc::new(AtomicUsize::new(0)), false)).unwrap_err();
        assert!(refused[0].starts_with("no workflow is named « nothing »"));
        assert!(pass_state(&root, "../x").is_err());
    }
}
