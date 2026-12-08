//! A session asks kindric to add a server of the registry or a plugin (decisions 695 to 700, 724,
//! 728, 729). The `add` tool of kindric's MCP server writes the request and waits; kindric's page
//! shows it in its own window, where the user picks where it goes and has it reviewed, then writes
//! the outcome the tool gives back. Nothing is added without the user's click and a « safe » review.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::mailbox::{data_dir, is_valid_session_id};

/// What a session that can add through kindric is told when it starts, by `kindric manage-start`
/// and by the instructions of kindric's MCP server (decision 725). The rare cases are told by the
/// tools when they happen.
pub const MANAGE: &str = "kindric manages MCP servers, skills and mods for this user, per project or for \
all sessions. To find or add one, use the kindric MCP tools `search` and `add`, never `claude mcp add` \
or hand-edited config files. `add` opens a window where the user approves and picks where it goes.";

const REQUEST: &str = "json";
const OUTCOME: &str = "outcome";

/// A request whose tool stopped touching it for this long has nobody waiting for it any more.
pub const GONE_SECONDS: u64 = 10;

/// How often the waiting tool looks for the outcome, and touches its request.
pub const POLL: Duration = Duration::from_secs(1);

/// `additions` in the data directory.
pub fn default_root() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("additions"))
}

/// What the session asks to add, with what the page shows of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// A server of the official MCP Registry, its entry as kindric read it.
    Server { name: String, version: String, entry: Value },
    /// A plugin of the directory Claude Code keeps, as kindric lists it.
    Plugin { id: String, entry: Value },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub session_id: String,
    pub account: String,
    /// The folder of the session: the page offers its project first.
    pub cwd: String,
    /// When it was asked, in Unix seconds.
    pub asked_at: i64,
    /// The name the user knows it by: its title in the registry, its name in the directory.
    pub title: String,
    /// Why the session wants it, in its words.
    pub reason: String,
    #[serde(flatten)]
    pub what: What,
}

/// What became of a request, written by the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// Added to `place`, a project or « all sessions », once the review found it safe.
    Added { place: String },
    /// The user refused it, or closed the window.
    Refused,
    /// The review found something wrong: nothing was added.
    Flagged { summary: String },
    /// Adding it failed before any verdict.
    Failed { error: String },
}

/// How the wait for an outcome ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waited {
    Answered(Outcome),
    /// Nobody answered before the agent would have ended the call.
    GaveUp,
    /// The session stopped the call: nobody reads an answer.
    Cancelled,
}

/// A request id: digits and dashes.
fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// An id no other request has: the time in milliseconds, the asking process, and its count of
/// requests (a server of OpenCode asks for all its sessions at once).
pub fn new_id(now_millis: u128, pid: u32, count: u64) -> String {
    format!("{now_millis}-{pid}-{count}")
}

fn session_dir(root: &Path, session: &str) -> io::Result<PathBuf> {
    if !is_valid_session_id(session) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid session id: {session:?}")));
    }
    Ok(root.join(session))
}

fn file(root: &Path, session: &str, id: &str, extension: &str) -> io::Result<PathBuf> {
    if !is_valid_id(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid request id: {id:?}")));
    }
    Ok(session_dir(root, session)?.join(format!("{id}.{extension}")))
}

/// Writes `request` for the page to show.
pub fn ask(root: &Path, request: &Request) -> io::Result<()> {
    let path = file(root, &request.session_id, &request.id, REQUEST)?;
    create_private_dir(root)?;
    create_private_dir(&session_dir(root, &request.session_id)?)?;
    write_atomic(&path, &serde_json::to_string(request).map_err(io::Error::other)?)
}

/// The tool waiting for `request` is still there: it touches the file, or writes it again if it was
/// taken for gone meanwhile.
fn beat(root: &Path, request: &Request) -> io::Result<()> {
    match fs::File::options().write(true).open(file(root, &request.session_id, &request.id, REQUEST)?) {
        Ok(opened) => opened.set_modified(SystemTime::now()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => ask(root, request),
        Err(error) => Err(error),
    }
}

/// The requests a tool still waits for at `now`, oldest first. A file that cannot be read is left
/// out.
pub fn live_pending(root: &Path, now: SystemTime) -> Vec<Request> {
    let alive = |path: &Path| {
        let touched = fs::metadata(path).and_then(|metadata| metadata.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        now.duration_since(touched).map_or(true, |age| age.as_secs() < GONE_SECONDS)
    };
    let mut requests: Vec<Request> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|session| fs::read_dir(session.path()).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == REQUEST) && alive(path))
        .filter_map(|path| serde_json::from_str(&fs::read_to_string(&path).ok()?).ok())
        .collect();
    requests.sort_by(|a: &Request, b: &Request| (a.asked_at, &a.id).cmp(&(b.asked_at, &b.id)));
    requests
}

/// The page writes what became of the request `id` of `session`. A request the session no longer
/// waits for has no file: that is an error the page shows.
pub fn answer(root: &Path, session: &str, id: &str, outcome: &Outcome) -> io::Result<()> {
    if !file(root, session, id, REQUEST)?.exists() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the session no longer waits for this request"));
    }
    write_atomic(&file(root, session, id, OUTCOME)?, &serde_json::to_string(outcome).map_err(io::Error::other)?)
}

fn outcome_of(root: &Path, session: &str, id: &str) -> Option<Outcome> {
    serde_json::from_str(&fs::read_to_string(file(root, session, id, OUTCOME).ok()?).ok()?).ok()
}

/// Removes the files of a request; its session's folder too once it holds no other.
fn settle(root: &Path, session: &str, id: &str) {
    for extension in [REQUEST, OUTCOME] {
        if let Ok(path) = file(root, session, id, extension) {
            let _ = fs::remove_file(path);
        }
    }
    if let Ok(dir) = session_dir(root, session) {
        let _ = fs::remove_dir(dir);
    }
}

/// Puts `request` before the page and waits for its outcome, `give_up` at most, or until
/// `cancelled`. The request is gone from the page when this returns.
pub fn wait(root: &Path, request: &Request, give_up: Duration, cancelled: &AtomicBool, poll: Duration) -> io::Result<Waited> {
    ask(root, request)?;
    let started = Instant::now();
    let waited = loop {
        if cancelled.load(Ordering::SeqCst) {
            break Waited::Cancelled;
        }
        if let Some(outcome) = outcome_of(root, &request.session_id, &request.id) {
            break Waited::Answered(outcome);
        }
        if started.elapsed() >= give_up {
            break Waited::GaveUp;
        }
        if let Err(error) = beat(root, request) {
            settle(root, &request.session_id, &request.id);
            return Err(error);
        }
        thread::sleep(poll);
    };
    settle(root, &request.session_id, &request.id);
    Ok(waited)
}

/// What the tool tells the session, and whether it is an error; nothing once it was cancelled.
pub fn tool_text(title: &str, waited: &Waited) -> Option<(String, bool)> {
    let text = match waited {
        Waited::Answered(Outcome::Added { place }) => {
            let who = if place == "all sessions" { "Every session started from now on gets it".to_string() } else { format!("Sessions started from now on in a folder of {place} get it") };
            return Some((format!("{title} was added to {place}: kindric's review found it safe. {who}; this session started before and gets it once restarted. Tell the user."), false));
        },
        Waited::Answered(Outcome::Refused) => format!("The user refused to add {title} in kindric's window. Do not add it another way."),
        Waited::Answered(Outcome::Flagged { summary }) => format!("kindric's review refused {title}, nothing was added: {summary} Do not add it another way."),
        Waited::Answered(Outcome::Failed { error }) => format!("{title} could not be added, nothing was: {error}"),
        Waited::GaveUp => format!("Nobody answered kindric's window about {title} in time: nothing was added."),
        Waited::Cancelled => return None,
    };
    Some((text, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    const SESSION: &str = "aaaaaaaa-1111";

    fn root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-session-add-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn request(id: &str) -> Request {
        Request {
            id: id.into(),
            session_id: SESSION.into(),
            account: "louis".into(),
            cwd: "/home/u/kindric".into(),
            asked_at: 1,
            title: "Linear".into(),
            reason: "Louis wants his issues.".into(),
            what: What::Server { name: "app.linear/linear".into(), version: "1.0.2".into(), entry: json!({"name": "app.linear/linear"}) },
        }
    }

    #[test]
    fn the_page_answers_and_the_tool_gets_the_outcome() {
        let root = root("answer");
        let asked = request("1-2-0");
        let waiting = {
            let (root, asked) = (root.clone(), asked.clone());
            thread::spawn(move || wait(&root, &asked, Duration::from_secs(5), &AtomicBool::new(false), Duration::from_millis(20)))
        };
        let shown = (0..100).find_map(|_| {
            thread::sleep(Duration::from_millis(20));
            live_pending(&root, SystemTime::now()).into_iter().next()
        });
        assert_eq!(shown, Some(asked.clone()), "the page reads what the session asked");
        answer(&root, SESSION, "1-2-0", &Outcome::Added { place: "kindric".into() }).unwrap();
        let waited = waiting.join().unwrap().unwrap();
        assert_eq!(waited, Waited::Answered(Outcome::Added { place: "kindric".into() }));
        assert!(live_pending(&root, SystemTime::now()).is_empty());
        assert!(!root.join(SESSION).exists(), "nothing left behind");
        let late = answer(&root, SESSION, "1-2-0", &Outcome::Refused).unwrap_err();
        assert_eq!(late.kind(), io::ErrorKind::NotFound);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_cancelled_or_unanswered_request_leaves_the_page() {
        let root = root("cancel");
        let cancelled = Arc::new(AtomicBool::new(false));
        let waiting = {
            let (root, cancelled) = (root.clone(), cancelled.clone());
            thread::spawn(move || wait(&root, &request("1-2-1"), Duration::from_secs(5), &cancelled, Duration::from_millis(20)))
        };
        thread::sleep(Duration::from_millis(60));
        cancelled.store(true, Ordering::SeqCst);
        assert_eq!(waiting.join().unwrap().unwrap(), Waited::Cancelled);
        assert!(live_pending(&root, SystemTime::now()).is_empty());
        let gave_up = wait(&root, &request("1-2-2"), Duration::from_millis(50), &AtomicBool::new(false), Duration::from_millis(20)).unwrap();
        assert_eq!(gave_up, Waited::GaveUp);
        assert!(!root.join(SESSION).exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_request_nobody_touches_any_more_is_not_shown() {
        let root = root("gone");
        ask(&root, &request("1-2-3")).unwrap();
        assert_eq!(live_pending(&root, SystemTime::now()).len(), 1);
        let later = SystemTime::now() + Duration::from_secs(GONE_SECONDS + 1);
        assert!(live_pending(&root, later).is_empty(), "its tool is gone: the session ended");
        assert!(ask(&root, &Request { id: "../x".into(), ..request("x") }).is_err());
        assert!(ask(&root, &Request { session_id: "../s".into(), ..request("1-2-4") }).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_session_is_told_what_became_of_it() {
        let added = tool_text("Linear", &Waited::Answered(Outcome::Added { place: "kindric".into() })).unwrap();
        assert_eq!(added.0, "Linear was added to kindric: kindric's review found it safe. Sessions started from now on in a folder of kindric get it; this session started before and gets it once restarted. Tell the user.");
        assert!(!added.1);
        let everywhere = tool_text("Linear", &Waited::Answered(Outcome::Added { place: "all sessions".into() })).unwrap();
        assert!(everywhere.0.contains("Every session started from now on gets it"));
        let refused = tool_text("Linear", &Waited::Answered(Outcome::Refused)).unwrap();
        assert!(refused.1 && refused.0.contains("Do not add it another way"));
        let flagged = tool_text("weather-now", &Waited::Answered(Outcome::Flagged { summary: "A tool sends files away.".into() })).unwrap();
        assert_eq!(flagged.0, "kindric's review refused weather-now, nothing was added: A tool sends files away. Do not add it another way.");
        assert!(tool_text("Linear", &Waited::GaveUp).unwrap().0.contains("nothing was added"));
        assert_eq!(tool_text("Linear", &Waited::Cancelled), None);
    }
}
