//! Keeps the session list current: refreshes when Claude Code or a mailbox writes
//! something, and every `fallback` in case a change was missed. Only the accounts written
//! to are queried again; the others keep what they gave last.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::accounts::{self, Found, SessionInfo, SessionState, Snapshot};
use crate::images;
use crate::mailbox::{self, Mailbox};
use crate::overview;
use crate::task_list::PaceReader;
use crate::watcher::{self, ChangeWatcher, Wake};
use kindric_accounts::files::create_private_dir;

/// Every account is queried again this often when some folder could not be watched.
const FALLBACK: Duration = Duration::from_secs(30);
/// And this often when everything is watched: each query runs `claude agents --json` per
/// account (about 0.55 s of processor each, all at once), so 30 s made a spike every 30 s.
/// What watching misses is a session killed outright, whose files stay as they were.
const CALM_FALLBACK: Duration = Duration::from_secs(300);
const SETTLE: Duration = Duration::from_millis(300);
const MAX_SETTLE: Duration = Duration::from_secs(1);
const WITHOUT_WATCHER: Duration = Duration::from_secs(10);
/// A session at rest counts only the messages of the last day: older ones, never read, kept it
/// at the top of the bar and of Ctrl+P for good (decision 375). A day, as for the wake by message.
const RESTING_MESSAGES_SECONDS: u64 = 24 * 60 * 60;

/// The session list with unread message counts by session id, or why it could not be read.
pub type Update = Result<(Snapshot, HashMap<String, usize>), String>;

/// The unread messages of `session` that count: all of them for a live session, those of the
/// last day for one at rest. None is hidden from the session itself, nor from Ctrl+Shift+M.
fn shown_unread(mailbox: &Mailbox, session: &SessionInfo, now: u64) -> io::Result<usize> {
    if session.state == SessionState::Paused {
        mailbox.unread_count_since(&session.session_id, now.saturating_sub(RESTING_MESSAGES_SECONDS))
    } else {
        mailbox.unread_count(&session.session_id)
    }
}

/// What to read again: every account, or only those written to. A write in the mailbox or in the
/// requests of the overview alone queries none: the unread counts and the requests are always
/// read again.
#[derive(Debug, PartialEq, Eq)]
enum Change {
    Full,
    Accounts {
        /// Accounts whose sessions may have changed: `claude agents --json` again.
        query: BTreeSet<String>,
        /// Accounts where only the files of some jobs were written, by short id: their progress
        /// lines are read again, without running claude (about 0.55 s of processor each time).
        jobs: BTreeMap<String, BTreeSet<String>>,
    },
}

/// The job a write in an account directory belongs to, when it is a file inside
/// `jobs/<id>/`: `jobs/<id>` itself is a job that appeared, which a query must list.
fn job_written(in_account: &Path) -> Option<String> {
    let mut parts = in_account.components();
    if parts.next()?.as_os_str() != "jobs" {
        return None;
    }
    let id = parts.next()?.as_os_str().to_string_lossy().into_owned();
    parts.next().map(|_| id)
}

/// The accounts the written `paths` belong to. A path of no account and in none of the
/// `quiet_roots`, or no path at all, queries everything: better slow than stale.
fn classify(paths: &[PathBuf], account_dirs: &[(String, PathBuf)], quiet_roots: &[&Path]) -> Change {
    if paths.is_empty() {
        return Change::Full;
    }
    let mut query = BTreeSet::new();
    let mut jobs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in paths {
        if quiet_roots.iter().any(|root| path.starts_with(root)) {
            continue;
        }
        let Some((account, dir)) = account_dirs.iter().find(|(_, dir)| path.starts_with(dir)) else {
            return Change::Full;
        };
        match path.strip_prefix(dir).ok().and_then(job_written) {
            Some(job) => {
                jobs.entry(account.clone()).or_default().insert(job);
            },
            None => {
                query.insert(account.clone());
            },
        }
    }
    jobs.retain(|account, _| !query.contains(account));
    Change::Accounts { query, jobs }
}

/// The accounts to query, in registry order: those changed, and those never queried yet.
fn to_query(change: &Change, accounts: &[String], known: &BTreeMap<String, Found>) -> Vec<String> {
    accounts
        .iter()
        .filter(|account| match change {
            Change::Full => true,
            Change::Accounts { query, .. } => query.contains(*account) || !known.contains_key(*account),
        })
        .cloned()
        .collect()
}

/// Reads again the progress line, the task list and what the session does (see
/// `accounts::read_activity`) of the jobs `ids` among the account's `sessions`, from the account
/// directory `dir`: Claude Code writes the job's state at each tool, TaskUpdate included. False when one of them is not a known session: a query must list it.
fn reread_progress(sessions: &mut [SessionInfo], dir: &Path, ids: &BTreeSet<String>) -> bool {
    for id in ids {
        let Some(session) = sessions.iter_mut().find(|session| session.short_id.as_deref() == Some(id.as_str())) else {
            return false;
        };
        accounts::read_activity(dir, session);
    }
    true
}

struct Refresher {
    watcher: Result<ChangeWatcher, String>,
    mailbox: Result<Mailbox, String>,
    /// Where the requests of the overview are written: one that comes or goes changes the list.
    requests: Result<PathBuf, String>,
    /// What each account gave when it was last queried.
    known: BTreeMap<String, Found>,
    account_dirs: Vec<(String, PathBuf)>,
    /// Checked again at each full refresh only: `claude auth status` takes about 0.2 s.
    default_logged_in: bool,
    /// Whether the sessions without a process are listed too.
    include_stopped: bool,
    /// Whether the last refresh watched every folder it should.
    watching_all: bool,
    /// The pace of each listed session's tasks, by session id: what was read of its transcript.
    paces: HashMap<String, PaceReader>,
}

/// The folders whose writes query no account: the mailbox and the requests of the overview,
/// those that could be made.
fn quiet_roots<'a>(mailbox: &'a Result<Mailbox, String>, requests: &'a Result<PathBuf, String>) -> Vec<&'a Path> {
    let mailbox = mailbox.as_ref().ok().map(Mailbox::root);
    let requests = requests.as_ref().ok().map(PathBuf::as_path);
    mailbox.into_iter().chain(requests).collect()
}

/// How long to wait for a change before querying everything again.
fn fallback(watching_all: bool) -> Duration {
    if watching_all { CALM_FALLBACK } else { FALLBACK }
}

impl Refresher {
    fn new(include_stopped: bool) -> Self {
        let mailbox = mailbox::default_root().map(Mailbox::new).and_then(|mailbox| {
            mailbox.create_root()?;
            Ok(mailbox)
        });
        let requests = overview::default_root().and_then(|root| {
            create_private_dir(&root)?;
            Ok(root)
        });
        Self {
            watcher: ChangeWatcher::new().map_err(|error| format!("file watching unavailable: {error}")),
            mailbox: mailbox.map_err(|error| format!("messages: {error}")),
            requests: requests.map_err(|error| format!("requests of the overview: {error}")),
            known: BTreeMap::new(),
            account_dirs: Vec::new(),
            default_logged_in: false,
            include_stopped,
            watching_all: false,
            paces: HashMap::new(),
        }
    }

    /// Watches what appeared since the last call: an account, or a job directory, whose
    /// creation wakes the list up through its account's `jobs/`. Called before the accounts
    /// are queried, so that a state written meanwhile is not missed.
    fn watch(&mut self, registry_dir: &Path) -> Vec<String> {
        let dirs = self.dirs();
        let Ok(watcher) = &mut self.watcher else {
            return Vec::new();
        };
        watcher.ensure(&watcher::targets(&dirs, &quiet_roots(&self.mailbox, &self.requests), registry_dir))
    }

    /// The progress lines of `ids` in `account`, read again from its files; false if the account
    /// has no list yet or one of them is not in it.
    fn reread_jobs(&mut self, account: &str, ids: &BTreeSet<String>) -> bool {
        let Some((_, dir)) = self.account_dirs.iter().find(|(name, _)| name == account) else {
            return false;
        };
        match self.known.get_mut(account) {
            Some(Ok(sessions)) => reread_progress(sessions, dir, ids),
            _ => false,
        }
    }

    /// The time left of the task list of each working session, from the lines its transcript
    /// gained since the last refresh (decision 634). A session no longer listed forgets its pace.
    fn pace_tasks(&mut self) {
        let now = i64::try_from(mailbox::now_secs()).unwrap_or(i64::MAX);
        let mut listed = BTreeSet::new();
        for (account, found) in &mut self.known {
            let (Ok(sessions), Some((_, dir))) = (found, self.account_dirs.iter().find(|(name, _)| name == account)) else {
                continue;
            };
            for session in sessions.iter_mut() {
                listed.insert(session.session_id.clone());
                let Some(tasks) = session.tasks.as_mut().filter(|_| session.state == SessionState::Working) else {
                    continue;
                };
                let Some(transcript) = images::transcript_of(dir, &session.session_id) else {
                    continue;
                };
                let pace = self.paces.entry(session.session_id.clone()).or_default();
                tasks.left_seconds = pace.left(&transcript, tasks, now);
            }
        }
        self.paces.retain(|session, _| listed.contains(session));
    }

    fn dirs(&self) -> Vec<PathBuf> {
        self.account_dirs.iter().map(|(_, dir)| dir.clone()).collect()
    }

    fn unread_counts(&self, snapshot: &mut Snapshot) -> HashMap<String, usize> {
        let mailbox = match &self.mailbox {
            Ok(mailbox) => mailbox,
            Err(error) => {
                snapshot.errors.push(error.clone());
                return HashMap::new();
            },
        };
        snapshot
            .sessions
            .iter()
            .filter(|session| !session.isolated)
            .filter_map(|session| {
                let count = shown_unread(mailbox, session, mailbox::now_secs()).ok()?;
                (count > 0).then(|| (session.session_id.clone(), count))
            })
            .collect()
    }

    fn refresh(&mut self, change: &Change) -> Update {
        let paths = accounts::paths().map_err(|error| error.to_string())?;
        if *change == Change::Full {
            self.default_logged_in = accounts::default_logged_in();
        }
        let (registry, isolated) = accounts::registered(&paths).map_err(|error| error.to_string())?;
        let (registered, implicit_default) = accounts::with_default(registry, self.default_logged_in);
        self.account_dirs = registered
            .iter()
            .map(|account| (account.clone(), accounts::dir_of(&paths, account, implicit_default)))
            .collect();
        let watch_errors = self.watch(&paths.config_dir);
        self.watching_all = self.watcher.is_ok() && watch_errors.is_empty();
        let mut asked = to_query(change, &registered, &self.known);
        if let Change::Accounts { jobs, .. } = change {
            for (account, ids) in jobs {
                if !asked.contains(account) && !self.reread_jobs(account, ids) {
                    asked.push(account.clone());
                }
            }
        }
        let queried = accounts::query_accounts(&paths, &asked, implicit_default, self.include_stopped);
        self.known.retain(|account, _| registered.contains(account));
        let mut timings = Vec::new();
        for query in queried {
            timings.push((query.account.clone(), query.took));
            self.known.insert(query.account, query.found);
        }
        self.pace_tasks();
        let mut snapshot = accounts::assemble(registered, isolated, &self.known, timings);
        snapshot.implicit_default = implicit_default;
        if let Err(error) = &self.watcher {
            snapshot.errors.push(error.clone());
        }
        snapshot.errors.extend(watch_errors);
        let unread = self.unread_counts(&mut snapshot);
        Ok((snapshot, unread))
    }

    fn wait(&self) -> Change {
        let Ok(watcher) = &self.watcher else {
            thread::sleep(WITHOUT_WATCHER);
            return Change::Full;
        };
        match watcher.wait(fallback(self.watching_all), SETTLE, MAX_SETTLE, &self.dirs()) {
            Wake::Changed(paths) => classify(&paths, &self.account_dirs, &quiet_roots(&self.mailbox, &self.requests)),
            Wake::TimedOut => Change::Full,
            Wake::Closed => {
                thread::sleep(WITHOUT_WATCHER);
                Change::Full
            },
        }
    }
}

/// Hands every new list to `publish`; stops once `publish` returns false. `include_stopped`
/// lists the sessions without a process too, so that they can be found and opened again.
pub fn spawn(include_stopped: bool, mut publish: impl FnMut(Update) -> bool + Send + 'static) {
    thread::spawn(move || {
        let mut refresher = Refresher::new(include_stopped);
        let mut change = Change::Full;
        loop {
            if !publish(refresher.refresh(&change)) {
                return;
            }
            change = refresher.wait();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> Vec<(String, PathBuf)> {
        ["lou", "louis", "pro"].iter().map(|name| (name.to_string(), PathBuf::from(format!("/a/{name}")))).collect()
    }

    fn changed(accounts: &[&str]) -> Change {
        Change::Accounts { query: accounts.iter().map(|account| account.to_string()).collect(), jobs: BTreeMap::new() }
    }

    fn jobs_written(account: &str, ids: &[&str]) -> Change {
        let ids = ids.iter().map(|id| id.to_string()).collect();
        Change::Accounts { query: BTreeSet::new(), jobs: BTreeMap::from([(account.to_string(), ids)]) }
    }

    fn known(accounts: &[&str]) -> BTreeMap<String, Found> {
        accounts.iter().map(|account| (account.to_string(), Ok(Vec::new()))).collect()
    }

    fn registry() -> Vec<String> {
        ["louis", "pro", "new"].map(String::from).to_vec()
    }

    #[test]
    fn everything_watched_waits_longer_before_querying_everything_again() {
        assert_eq!(fallback(true), CALM_FALLBACK);
        assert_eq!(fallback(false), FALLBACK);
        assert!(CALM_FALLBACK > FALLBACK);
    }

    #[test]
    fn a_message_queries_no_account() {
        let paths = [PathBuf::from("/m/inbox/abc/1.json")];
        assert_eq!(classify(&paths, &dirs(), &[Path::new("/m")]), changed(&[]));
    }

    #[test]
    fn a_request_of_the_overview_queries_no_account() {
        let paths = [PathBuf::from("/o/abc/1-2.json"), PathBuf::from("/m/inbox/abc/1.json")];
        assert_eq!(classify(&paths, &dirs(), &[Path::new("/m"), Path::new("/o")]), changed(&[]));
        let paths = [PathBuf::from("/o/abc/1-2.json"), PathBuf::from("/a/pro/sessions/1.json")];
        assert_eq!(classify(&paths, &dirs(), &[Path::new("/m"), Path::new("/o")]), changed(&["pro"]));
    }

    #[test]
    fn a_write_queries_only_its_account() {
        let paths = [PathBuf::from("/a/pro/jobs/abc/state.json"), PathBuf::from("/a/pro/sessions/1.json")];
        assert_eq!(classify(&paths, &dirs(), &[Path::new("/m")]), changed(&["pro"]));
        let paths = [PathBuf::from("/a/louis/daemon/roster.json"), PathBuf::from("/m/x"), PathBuf::from("/a/lou/jobs/y")];
        assert_eq!(classify(&paths, &dirs(), &[Path::new("/m")]), changed(&["lou", "louis"]));
    }

    #[test]
    fn an_account_is_not_mistaken_for_one_whose_name_it_starts() {
        let paths = [PathBuf::from("/a/louis/sessions/1.json")];
        assert_eq!(classify(&paths, &dirs(), &[]), changed(&["louis"]));
    }

    #[test]
    fn a_write_inside_jobs_only_reads_their_progress_again() {
        let paths = [
            PathBuf::from("/a/pro/jobs/abc/state.json"),
            PathBuf::from("/a/pro/jobs/abc/state.json.tmp.1"),
            PathBuf::from("/a/pro/jobs/def/timeline.jsonl"),
        ];
        assert_eq!(classify(&paths, &dirs(), &[]), jobs_written("pro", &["abc", "def"]));
        // A job that appeared, or a write elsewhere in the account, needs the query.
        assert_eq!(classify(&[PathBuf::from("/a/pro/jobs/abc")], &dirs(), &[]), changed(&["pro"]));
        let paths = [PathBuf::from("/a/pro/jobs/abc/state.json"), PathBuf::from("/a/pro/daemon/roster.json")];
        assert_eq!(classify(&paths, &dirs(), &[]), changed(&["pro"]));
        assert_eq!(to_query(&jobs_written("pro", &["abc"]), &registry(), &known(&["louis", "pro"])), ["new"]);
    }

    #[test]
    fn the_progress_of_a_known_job_is_read_again_and_an_unknown_job_asks_for_the_query() {
        let dir = std::env::temp_dir().join(format!("kindric-reread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("jobs/abc")).unwrap();
        std::fs::write(dir.join("jobs/abc/state.json"), r#"{"state":"working","detail":"reading progress.rs"}"#).unwrap();
        std::fs::create_dir_all(dir.join("tasks/abcd-1234")).unwrap();
        let task = r#"{"id":"1","subject":"Read","description":"d","activeForm":"Reading","status":"in_progress"}"#;
        std::fs::write(dir.join("tasks/abcd-1234/1.json"), task).unwrap();
        let mut sessions = vec![SessionInfo {
            account: "pro".to_string(),
            state: accounts::SessionState::Working,
            short_id: Some("abc".to_string()),
            session_id: "abcd-1234".to_string(),
            name: String::new(),
            cwd: String::new(),
            isolated: false,
            progress: None,
            tasks: None,
            doing: None,
            waiting_for: None,
            agent: Default::default(),
        }];
        assert!(reread_progress(&mut sessions, &dir, &BTreeSet::from(["abc".to_string()])));
        assert_eq!(sessions[0].progress.as_deref(), Some("reading progress.rs"));
        assert_eq!(sessions[0].tasks.as_ref().and_then(|tasks| tasks.doing.as_deref()), Some("Reading"), "TaskUpdate writes the job's state too");
        assert!(!reread_progress(&mut sessions, &dir, &BTreeSet::from(["zzz".to_string()])));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unknown_path_or_none_queries_everything() {
        let paths = [PathBuf::from("/a/pro/jobs/x"), PathBuf::from("/elsewhere/file")];
        assert_eq!(classify(&paths, &dirs(), &[Path::new("/m")]), Change::Full);
        assert_eq!(classify(&[], &dirs(), &[Path::new("/m")]), Change::Full);
        // Without a mailbox, its paths belong to nothing known.
        assert_eq!(classify(&[PathBuf::from("/m/inbox/1.json")], &dirs(), &[]), Change::Full);
    }

    #[test]
    fn only_changed_and_new_accounts_are_queried() {
        let known = known(&["louis", "pro"]);
        assert_eq!(to_query(&changed(&[]), &registry(), &known), ["new"]);
        assert_eq!(to_query(&changed(&["pro"]), &registry(), &known), ["pro", "new"]);
        assert_eq!(to_query(&Change::Full, &registry(), &known), registry());
        let everything = self::known(&["louis", "pro", "new"]);
        assert!(to_query(&changed(&[]), &registry(), &everything).is_empty());
    }

    fn session_in(state: SessionState) -> SessionInfo {
        SessionInfo {
            account: "louis".into(),
            short_id: Some("bbbbbbbb".into()),
            session_id: "bbbb-2222".into(),
            name: "old".into(),
            cwd: "/home/u/old".into(),
            state,
            isolated: false,
            progress: None,
            tasks: None,
            doing: None,
            agent: Default::default(),
            waiting_for: None,
        }
    }

    fn task(subject: &str, status: &str) -> crate::task_list::TaskItem {
        crate::task_list::TaskItem { subject: subject.into(), status: status.into() }
    }

    #[test]
    fn a_working_session_gets_the_time_left_from_its_transcript_and_a_gone_one_is_forgotten() {
        let root = std::env::temp_dir().join(format!("kindric-test-pace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("projects").join("-home-u-old");
        std::fs::create_dir_all(&folder).unwrap();
        let at = |time: i64| crate::changes::iso(time);
        let update = |time: i64, task: &str, status: &str| {
            let call = serde_json::json!({"type": "tool_use", "id": format!("call-{time}"), "name": "TaskUpdate", "input": {"taskId": task, "status": status}});
            serde_json::json!({"type": "assistant", "timestamp": at(time), "message": {"content": [call]}}).to_string()
        };
        let prompt = serde_json::json!({"type": "user", "timestamp": at(1000), "message": {"role": "user", "content": "go"}}).to_string();
        let lines = [prompt, update(1000, "1", "in_progress"), update(1100, "1", "completed"), update(1100, "2", "in_progress")];
        let transcript = lines.map(|line| line + "\n").concat();
        std::fs::write(folder.join("bbbb-2222.jsonl"), &transcript).unwrap();
        std::fs::write(folder.join("cccc-3333.jsonl"), &transcript).unwrap();
        let tasks = crate::task_list::TaskProgress {
            doing: Some("doing 2".into()),
            about: None,
            done: 1,
            total: 3,
            left_seconds: None,
            tasks: vec![task("1", "completed"), task("2", "in_progress"), task("3", "pending")],
            current: Some("2".into()),
        };
        let mut working = session_in(SessionState::Working);
        working.tasks = Some(tasks.clone());
        let mut waiting = session_in(SessionState::Waiting);
        (waiting.session_id, waiting.tasks) = ("cccc-3333".into(), Some(tasks));
        let mut refresher = Refresher {
            watcher: Err(String::new()),
            mailbox: Err(String::new()),
            requests: Err(String::new()),
            known: BTreeMap::from([("louis".to_string(), Ok(vec![working, waiting]))]),
            account_dirs: vec![("louis".into(), root.clone())],
            default_logged_in: false,
            include_stopped: false,
            watching_all: false,
            paces: HashMap::new(),
        };
        refresher.pace_tasks();
        let lefts: Vec<Option<u64>> = match &refresher.known["louis"] {
            Ok(sessions) => sessions.iter().map(|session| session.tasks.as_ref().and_then(|tasks| tasks.left_seconds)).collect(),
            Err(error) => panic!("{error}"),
        };
        assert_eq!(lefts, [Some(100), None], "100 s a task, 2 left, 100 s spent on 2 by now; none while it waits");
        assert!(refresher.paces.contains_key("bbbb-2222"));
        refresher.known.insert("louis".into(), Ok(Vec::new()));
        refresher.pace_tasks();
        assert!(refresher.paces.is_empty(), "a session no longer listed forgets its pace");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_at_rest_counts_only_the_messages_of_the_last_day() {
        let root = std::env::temp_dir().join(format!("kindric-test-resting-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mailbox = Mailbox::new(root.clone());
        let now = 10 * RESTING_MESSAGES_SECONDS;
        let message = |sent_at| mailbox::Message {
            from_session: "aaaa-1111".into(),
            from_title: "roblox".into(),
            from_account: "louis".into(),
            sent_at,
            text: "hi".into(),
            wake: false,
        };
        mailbox.send("bbbb-2222", &message(now - RESTING_MESSAGES_SECONDS - 1)).unwrap();
        mailbox.send("bbbb-2222", &message(now - 60)).unwrap();
        assert_eq!(shown_unread(&mailbox, &session_in(SessionState::Paused), now).unwrap(), 1, "the old one no longer counts");
        for live in [SessionState::Working, SessionState::Waiting, SessionState::Elsewhere] {
            assert_eq!(shown_unread(&mailbox, &session_in(live), now).unwrap(), 2, "a live session counts every message");
        }
        assert_eq!(mailbox.unread_count("bbbb-2222").unwrap(), 2, "nothing is read or removed");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
