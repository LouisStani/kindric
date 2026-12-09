//! What sessions ask the user, answered from kindric's overview without opening the session.
//! A request is `overview/<session id>/<request id>.json` in kindric's data; its answer, written by
//! the page, is `<request id>.answer` next to it. One answer file per request: a hook left waiting
//! after the user answered in the terminal must never read the answer meant for the next request.
//!
//! A permission or a question of AskUserQuestion has a hook waiting for its answer, which touches
//! the request every second (`beat`). Claude Code may end that hook without a word (with its
//! session, or killed): a request left untouched for `GONE_SECONDS` has nobody waiting, and goes
//! (decision 356, case of 2026-11-18). A `kindric ask` has no hook: it goes once unanswered for
//! `ASK_LIFETIME_SECONDS`, or with every other request of its session when the user hides it.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde::{Deserialize, Serialize};

use crate::away;
use crate::changes::unix_seconds;
use crate::images::{is_prompt, tail, transcript_of};
use crate::mailbox::{data_dir, is_valid_session_id};

const REQUEST: &str = "json";
const ANSWER: &str = "answer";

/// `overview` in the data directory.
pub fn default_root() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("overview"))
}

/// What is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    /// Claude Code asks whether a tool may run: the user sees the command alone.
    Permission { tool: String, input: serde_json::Value },
    /// The session asked with Claude Code's own question tool, AskUserQuestion: `questions` as
    /// the tool got them. The session waits for the answer.
    Question { questions: serde_json::Value },
    /// The session asked with `kindric ask` and keeps working on what does not depend on it; or,
    /// `from_reply`, its reply asked and its turn ended (`kindric question-check`, decision 366).
    /// Answered alike, by typing into the session.
    Ask {
        question: String,
        context: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        from_reply: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub session_id: String,
    /// The folder of the session, as Claude Code gave it.
    pub cwd: String,
    /// When it was asked, in Unix seconds.
    pub asked_at: i64,
    #[serde(flatten)]
    pub body: Body,
}

/// What the user answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer {
    Allow,
    Deny,
    /// For a question of AskUserQuestion: the text of each question, and the label chosen or
    /// the words typed.
    Choices { answers: BTreeMap<String, String> },
    /// For `kindric ask`.
    Text { text: String },
}

/// A request id: digits and dashes, as `new_id` makes them.
fn is_valid_request_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// An id no other request of the session has: the time in milliseconds, then the asking process.
pub fn new_id(now_millis: u128, pid: u32) -> String {
    format!("{now_millis}-{pid}")
}

fn session_dir(root: &Path, session: &str) -> io::Result<PathBuf> {
    if !is_valid_session_id(session) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid session id: {session:?}")));
    }
    Ok(root.join(session))
}

fn file(root: &Path, session: &str, id: &str, extension: &str) -> io::Result<PathBuf> {
    if !is_valid_request_id(id) {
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

/// A request of a waiting hook untouched for this long has nobody waiting for its answer.
pub const GONE_SECONDS: u64 = 10;

/// A `kindric ask` nobody answered for this long is no longer waited for (decision 356).
pub const ASK_LIFETIME_SECONDS: i64 = 18 * 3600;

/// The requests waiting for the user, oldest first, with their files. A file that cannot be read
/// is left out.
fn pending_files(root: &Path) -> Vec<(PathBuf, Request)> {
    let mut requests: Vec<(PathBuf, Request)> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|session| fs::read_dir(session.path()).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == REQUEST))
        .filter_map(|path| {
            let request = serde_json::from_str(&fs::read_to_string(&path).ok()?).ok()?;
            Some((path, request))
        })
        .collect();
    requests.sort_by(|(_, a), (_, b)| (a.asked_at, &a.id).cmp(&(b.asked_at, &b.id)));
    requests
}

/// The requests waiting for the user, oldest first. A file that cannot be read is left out.
pub fn pending(root: &Path) -> Vec<Request> {
    pending_files(root).into_iter().map(|(_, request)| request).collect()
}

/// Whether the hook that asked `request` is gone: a permission or a question whose file was not
/// touched for `GONE_SECONDS` before `now`. A `kindric ask` has no hook waiting.
fn hook_gone(path: &Path, request: &Request, now: SystemTime) -> bool {
    let waits = matches!(request.body, Body::Permission { .. } | Body::Question { .. });
    let touched = fs::metadata(path).and_then(|meta| meta.modified()).ok();
    waits && touched.and_then(|touched| now.duration_since(touched).ok()).is_some_and(|age| age.as_secs() >= GONE_SECONDS)
}

/// Whether `request` is a `kindric ask` asked `ASK_LIFETIME_SECONDS` or more before `now`. A
/// permission or a question is left to its hook, which would write it again.
fn ask_expired(request: &Request, now: SystemTime) -> bool {
    let now = now.duration_since(UNIX_EPOCH).ok().and_then(|since| i64::try_from(since.as_secs()).ok());
    matches!(request.body, Body::Ask { .. }) && now.is_some_and(|now| now.saturating_sub(request.asked_at) >= ASK_LIFETIME_SECONDS)
}

/// The requests still waiting, once those whose hook is gone and the expired ones are settled.
/// One that cannot be removed stays.
pub fn live_pending(root: &Path, now: SystemTime) -> Vec<Request> {
    pending_files(root)
        .into_iter()
        .filter(|(path, request)| {
            let dead = hook_gone(path, request, now) || ask_expired(request, now);
            !(dead && settle(root, &request.session_id, &request.id).is_ok())
        })
        .map(|(_, request)| request)
        .collect()
}

/// The hook waiting for `request` is still there: it touches the file, or writes it again if it
/// was taken for gone meanwhile (the computer slept longer than `GONE_SECONDS`).
pub fn beat(root: &Path, request: &Request) -> io::Result<()> {
    match fs::File::options().write(true).open(file(root, &request.session_id, &request.id, REQUEST)?) {
        Ok(opened) => opened.set_modified(SystemTime::now()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => ask(root, request),
        Err(error) => Err(error),
    }
}

/// The user answers the request `id` of `session`. A request already settled (answered in the
/// terminal, or the session moved on) has no file any more: that is an error the page shows.
pub fn answer(root: &Path, session: &str, id: &str, answer: &Answer) -> io::Result<()> {
    if !file(root, session, id, REQUEST)?.exists() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "this request is already settled"));
    }
    write_atomic(&file(root, session, id, ANSWER)?, &serde_json::to_string(answer).map_err(io::Error::other)?)
}

/// The answer to the request `id` of `session`, once the user gave one.
pub fn answer_of(root: &Path, session: &str, id: &str) -> Option<Answer> {
    serde_json::from_str(&fs::read_to_string(file(root, session, id, ANSWER).ok()?).ok()?).ok()
}

/// Whether the user typed a message into the session after `request`, a `kindric ask`: the answer
/// reached it without kindric (decision 363). `transcript_tail` is the end of the session's
/// transcript; a message of the same second as the question does not count.
pub fn answered_in_session(request: &Request, transcript_tail: &str) -> bool {
    if !matches!(request.body, Body::Ask { .. }) {
        return false;
    }
    transcript_tail
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(is_prompt)
        .filter_map(|entry| entry.get("timestamp")?.as_str().and_then(unix_seconds))
        .any(|typed_at| typed_at > request.asked_at)
}

/// Whether the session went on after `request`, a question kindric took from its reply: any entry
/// of the user's side of its main conversation after it (a message, a shell command typed with
/// `!`, a background task that ended, a tool's result) means another turn began, so the question
/// is out of date whether answered or not (decision 734). `transcript_tail` is the end of the
/// session's transcript; an entry of the same second as the question does not count.
pub fn moved_on(request: &Request, transcript_tail: &str) -> bool {
    if !matches!(request.body, Body::Ask { from_reply: true, .. }) {
        return false;
    }
    transcript_tail
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|entry| entry.get("type").and_then(serde_json::Value::as_str) == Some("user"))
        .filter(|entry| entry.get("isSidechain").and_then(serde_json::Value::as_bool) != Some(true))
        .filter_map(|entry| entry.get("timestamp")?.as_str().and_then(unix_seconds))
        .any(|at| at > request.asked_at)
}

fn written_after(path: &Path, at: i64) -> bool {
    let written = fs::metadata(path).and_then(|meta| meta.modified()).ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    written.is_some_and(|written| i64::try_from(written.as_secs()).unwrap_or(i64::MAX) > at)
}

/// The requests still waiting at `now`, once settled: those of `kindric ask` the user answered by
/// typing into their session (decision 363), the questions taken from a reply whose session went
/// on (`moved_on`) or no longer runs under that id, `gone` (stopped, cleared, removed: decision
/// 734), and the dead ones (see `live_pending`). `account_dir(session id)` is the folder of the
/// session's account, `None` for a session kindric does not know. A transcript is read only when
/// it was written after the question.
pub fn pending_after_typed_answers(
    root: &Path,
    now: SystemTime,
    account_dir: impl Fn(&str) -> Option<PathBuf>,
    gone: impl Fn(&str) -> bool,
) -> Vec<Request> {
    let mut waiting = Vec::new();
    for request in live_pending(root, now) {
        let from_reply = matches!(request.body, Body::Ask { from_reply: true, .. });
        let transcript = || {
            account_dir(&request.session_id)
                .and_then(|dir| transcript_of(&dir, &request.session_id))
                .filter(|path| written_after(path, request.asked_at))
                .and_then(|path| tail(&path))
        };
        let answered = match request.body {
            Body::Ask { .. } if from_reply => {
                gone(&request.session_id) || transcript().is_some_and(|transcript| moved_on(&request, &transcript))
            },
            Body::Ask { .. } => transcript().is_some_and(|transcript| answered_in_session(&request, &transcript)),
            _ => false,
        };
        if !(answered && settle(root, &request.session_id, &request.id).is_ok()) {
            waiting.push(request);
        }
    }
    waiting
}

/// Removes the request and its answer, then the folder of the session once empty. Nothing to
/// remove is no error.
pub fn settle(root: &Path, session: &str, id: &str) -> io::Result<()> {
    for extension in [REQUEST, ANSWER] {
        match fs::remove_file(file(root, session, id, extension)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {},
        }
    }
    // Fails while another request of the session waits: that one keeps the folder.
    let _ = fs::remove_dir(session_dir(root, session)?);
    Ok(())
}

/// Removes every request of `session`, the user hid it: nobody answers them any more. A session
/// with none is no error.
pub fn settle_session(root: &Path, session: &str) -> io::Result<()> {
    for (_, request) in pending_files(root).into_iter().filter(|(_, request)| request.session_id == session) {
        settle(root, session, &request.id)?;
    }
    Ok(())
}

/// What `kindric overview-start`, the SessionStart hook of the sessions kindric-accounts starts,
/// tells a session.
pub const START: &str = "kindric shows the user an overview of their sessions, where they answer \
questions without opening the session. When you need the user to decide something, prefer the shell \
command `kindric ask \"<question>\" \"<context>\"` to AskUserQuestion: it does not stop you. Write a \
single question that stands alone, and the context in 2 or 3 sentences for someone who has not seen \
this session: what you are doing, what you found, why you need them. Their answer comes later as a \
message from them. A question you write in a reply instead goes at its end, with those sentences just \
before it: the overview shows the last lines of the reply.";

/// What `kindric ask` tells the session once the question is sent.
pub const SENT: &str = "Question sent to the user through kindric's overview. Their answer will come \
later as a message from them. Until then, do only the work that does not depend on it; if none is \
left, end your turn now. Do not guess the answer.";

const HOW: &str = "usage: kindric ask \"<question>\" \"<context: what you are doing, what you found, \
why you need the user>\"";

/// `kindric ask`, run by the session `session` (from `CLAUDE_CODE_SESSION_ID`) in `cwd`: puts its
/// question in the overview. Refused without a question and its context, and while the user is
/// away from the session: it then decides alone, as it was told.
pub fn ask_from_session(
    root: &Path,
    away_root: &Path,
    session: Option<&str>,
    cwd: &Path,
    question: &str,
    context: &str,
    now_millis: u128,
) -> Result<Request, String> {
    let session = session.filter(|id| !id.is_empty()).ok_or_else(|| {
        format!("kindric ask is run by a session of Claude Code, Codex or OpenCode: none of {} is set", SESSION_VARIABLES.join(", "))
    })?;
    let (question, context) = (question.trim(), context.trim());
    if question.is_empty() || context.is_empty() {
        return Err(format!("a question and its context are both needed. {HOW}"));
    }
    if away::until(away_root, session).is_some_and(|until| until > away::now()) {
        return Err("the user is away from this session: make the choice yourself, write it down \
where the project keeps its decisions, and go on"
            .to_string());
    }
    let request = Request {
        id: new_id(now_millis, std::process::id()),
        session_id: session.to_string(),
        cwd: cwd.display().to_string(),
        asked_at: i64::try_from(now_millis / 1000).unwrap_or(i64::MAX),
        body: Body::Ask { question: question.to_string(), context: context.to_string(), from_reply: false },
    };
    ask(root, &request).map_err(|error| format!("cannot write the question in {}: {error}", root.display()))?;
    Ok(request)
}

/// What is typed into the session for the user's answer to its `kindric ask`: the question
/// comes back with it, so that a session that asked twice knows which one this answers.
pub fn answer_words(question: &str, answer: &str) -> String {
    format!("Answer to your question \"{question}\": {}", answer.trim())
}

/// The words to type for `answer` to the request `id` of `session`, while it waits. Only a
/// `kindric ask` is answered by typing.
pub fn typed_answer(root: &Path, session: &str, id: &str, answer: &str) -> Result<String, String> {
    let request = pending(root)
        .into_iter()
        .find(|request| request.session_id == session && request.id == id)
        .ok_or("this request is already settled")?;
    match request.body {
        Body::Ask { question, .. } => Ok(answer_words(&question, answer)),
        _ => Err("only the answer to kindric ask is typed into the session".to_string()),
    }
}

/// What names the session that runs a command, first found first: Claude Code sets
/// `CLAUDE_CODE_SESSION_ID`, Codex `CODEX_THREAD_ID`, OpenCode `OPENCODE_SESSION_ID`.
const SESSION_VARIABLES: [&str; 3] = ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "OPENCODE_SESSION_ID"];

/// The session that runs `kindric ask`: the first of `ids` (the values of `SESSION_VARIABLES`) set.
/// An empty value names none.
fn session_of_caller(ids: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    ids.into_iter().flatten().find(|id| !id.is_empty())
}

/// `kindric ask <question> <context>` from the environment Claude Code, Codex or OpenCode gives a
/// shell command.
pub fn run_ask(question: &str, context: &str) -> Result<(), String> {
    let root = default_root().map_err(|error| format!("cannot find kindric's data: {error}"))?;
    let away_root = away::default_root().map_err(|error| format!("cannot find kindric's data: {error}"))?;
    let cwd = std::env::current_dir().map_err(|error| format!("cannot read the current folder: {error}"))?;
    let session = session_of_caller(SESSION_VARIABLES.map(|name| std::env::var(name).ok()));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    ask_from_session(&root, &away_root, session.as_deref(), &cwd, question, context, now.as_millis())?;
    println!("{SENT}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-overview-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn ask_knows_a_session_of_claude_code_codex_or_opencode() {
        let some = |id: &str| Some(id.to_string());
        assert_eq!(session_of_caller([some("aaaa"), some("01a1"), None]), some("aaaa"), "Claude Code first");
        assert_eq!(session_of_caller([None, some("01a1"), None]), some("01a1"));
        assert_eq!(session_of_caller([some(""), some("01a1"), None]), some("01a1"));
        assert_eq!(session_of_caller([None, None, some("ses_dfd5")]), some("ses_dfd5"), "OpenCode");
        assert_eq!(session_of_caller([None, some(""), None]), None);
        assert_eq!(session_of_caller([None, None, None]), None);
    }

    fn request(session: &str, id: &str, asked_at: i64, body: Body) -> Request {
        Request { id: id.into(), session_id: session.into(), cwd: "/home/u/arcade".into(), asked_at, body }
    }

    fn permission() -> Body {
        Body::Permission { tool: "Bash".into(), input: serde_json::json!({ "command": "cargo test", "description": "Run tests" }) }
    }

    /// A line of a transcript, as Claude Code writes it.
    fn entry(kind: &str, at: &str, content: serde_json::Value) -> String {
        serde_json::json!({ "type": kind, "timestamp": at, "message": { "role": kind, "content": content } }).to_string()
    }

    #[test]
    fn a_question_is_answered_by_a_message_typed_after_it() {
        // 2026-11-17T21:46:40Z.
        let asked = request("aaaa-1111", "1794952000000-7", 1_794_952_000, Body::Ask { question: "keep them?".into(), context: "c".into(), from_reply: false });
        let before = [
            entry("user", "2026-11-17T21:40:00.000Z", serde_json::json!("look at the titles")),
            entry("assistant", "2026-11-17T21:46:39.000Z", serde_json::json!([{ "type": "text", "text": "I ask" }])),
            entry("user", "2026-11-17T21:46:40.500Z", serde_json::json!("same second as the question")),
        ];
        assert!(!answered_in_session(&asked, &before.join("\n")), "nothing typed after the question");
        let tool_result = entry("user", "2026-11-17T21:47:00.000Z", serde_json::json!([{ "type": "tool_result", "content": "sent" }]));
        let notification = entry("user", "2026-11-17T21:48:00.000Z", serde_json::json!("<task-notification>done</task-notification>"));
        let shell = entry("user", "2026-11-17T21:49:00.000Z", serde_json::json!("<bash-input>git push</bash-input>"));
        let not_typed = [before.join("\n"), tool_result, notification, shell, "{broken".into()].join("\n");
        assert!(!answered_in_session(&asked, &not_typed), "neither a tool result, a notification nor a command typed with ! answers");
        let typed = [not_typed, entry("user", "2026-11-17T21:50:07.760Z", serde_json::json!("oui"))].join("\n");
        assert!(answered_in_session(&asked, &typed));
        assert!(!answered_in_session(&request("aaaa-1111", "1794952000000-7", 1_794_952_000, permission()), &typed), "a hook waits for the others");
    }

    #[test]
    fn a_question_answered_in_the_session_leaves_and_the_others_wait() {
        let root = temp_root("answered-in-session");
        let account = temp_root("answered-in-session-account");
        let ask_body = || Body::Ask { question: "keep them?".into(), context: "c".into(), from_reply: false };
        // Asked long before the transcripts below are written (now), at 2026-11-17T21:46:40Z.
        let answered = request("aaaa-1111", "1794952000000-7", 1_794_952_000, ask_body());
        let unanswered = request("bbbb-2222", "1794952000000-8", 1_794_952_000, ask_body());
        let hook = request("aaaa-1111", "1794952000000-9", 1_794_952_000, permission());
        let unknown = request("cccc-3333", "1794952000000-10", 1_794_952_000, ask_body());
        for request in [&answered, &unanswered, &hook, &unknown] {
            ask(&root, request).unwrap();
        }
        let folder = account.join("projects").join("-home-u-arcade");
        fs::create_dir_all(&folder).unwrap();
        let typed = entry("user", "2026-11-17T21:50:07.760Z", serde_json::json!("oui"));
        fs::write(folder.join("aaaa-1111.jsonl"), &typed).unwrap();
        fs::write(folder.join("bbbb-2222.jsonl"), entry("user", "2026-11-17T21:40:00.000Z", serde_json::json!("before"))).unwrap();
        let known = |session: &str| (session != "cccc-3333").then(|| account.clone());

        // An hour after the question: none has expired.
        let now = UNIX_EPOCH + std::time::Duration::from_secs(1_794_952_000 + 3600);
        let waiting: Vec<String> = pending_after_typed_answers(&root, now, known, |_| false).into_iter().map(|request| request.id).collect();
        assert_eq!(waiting, ["1794952000000-10", "1794952000000-8", "1794952000000-9"]);
        assert_eq!(pending(&root).len(), 3, "the answered one is gone from the folder too");
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(account).unwrap();
    }

    #[test]
    fn a_question_from_a_reply_goes_once_its_session_went_on_or_is_gone() {
        let root = temp_root("from-reply");
        let account = temp_root("from-reply-account");
        let from_reply = || Body::Ask { question: "Je fusionne ?".into(), context: "c".into(), from_reply: true };
        let own = || Body::Ask { question: "keep them?".into(), context: "c".into(), from_reply: false };
        // Asked at 2026-11-17T21:46:40Z, long before the transcripts below are written (now).
        let shell = request("aaaa-1111", "1794952000000-1", 1_794_952_000, from_reply());
        let woken = request("bbbb-2222", "1794952000000-2", 1_794_952_000, from_reply());
        let still = request("cccc-3333", "1794952000000-3", 1_794_952_000, from_reply());
        let cleared = request("dddd-4444", "1794952000000-4", 1_794_952_000, from_reply());
        let own_shell = request("eeee-5555", "1794952000000-5", 1_794_952_000, own());
        let own_gone = request("dddd-4444", "1794952000000-6", 1_794_952_000, own());
        for request in [&shell, &woken, &still, &cleared, &own_shell, &own_gone] {
            ask(&root, request).unwrap();
        }
        let folder = account.join("projects").join("-home-u-arcade");
        fs::create_dir_all(&folder).unwrap();
        let typed_shell = entry("user", "2026-11-17T21:50:00.000Z", serde_json::json!("<bash-input>git push</bash-input>"));
        fs::write(folder.join("aaaa-1111.jsonl"), &typed_shell).unwrap();
        fs::write(folder.join("eeee-5555.jsonl"), &typed_shell).unwrap();
        let task_ended = entry("user", "2026-11-17T21:52:00.000Z", serde_json::json!("<task-notification>CI done</task-notification>"));
        fs::write(folder.join("bbbb-2222.jsonl"), task_ended).unwrap();
        let before = [
            entry("user", "2026-11-17T21:46:40.900Z", serde_json::json!("same second")),
            serde_json::json!({ "type": "user", "isSidechain": true, "timestamp": "2026-11-17T21:50:00.000Z", "message": { "role": "user", "content": "agent" } }).to_string(),
            entry("assistant", "2026-11-17T21:50:00.000Z", serde_json::json!("hook text")),
        ];
        fs::write(folder.join("cccc-3333.jsonl"), before.join("\n")).unwrap();
        let known = |_: &str| Some(account.clone());
        let gone = |session: &str| session == "dddd-4444";

        let now = UNIX_EPOCH + std::time::Duration::from_secs(1_794_952_000 + 3600);
        let waiting: Vec<String> = pending_after_typed_answers(&root, now, known, gone).into_iter().map(|request| request.id).collect();
        assert_eq!(waiting, ["1794952000000-3", "1794952000000-5", "1794952000000-6"], "a shell command or a woken turn moves on; a kindric ask waits for words");
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(account).unwrap();
    }

    #[test]
    fn requests_are_listed_oldest_first_across_sessions() {
        let root = temp_root("list");
        let ask_body = Body::Ask { question: "UTC or local time?".into(), context: "Scores store UTC only.".into(), from_reply: false };
        ask(&root, &request("aaaa-1111", "200-7", 200, ask_body.clone())).unwrap();
        ask(&root, &request("bbbb-2222", "100-8", 100, permission())).unwrap();
        let listed = pending(&root);
        assert_eq!(listed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["100-8", "200-7"]);
        assert_eq!(listed[1].body, ask_body);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_answer_is_read_then_settled_with_its_request() {
        let root = temp_root("answer");
        ask(&root, &request("aaaa-1111", "100-7", 100, permission())).unwrap();
        assert_eq!(answer_of(&root, "aaaa-1111", "100-7"), None, "not answered yet");
        answer(&root, "aaaa-1111", "100-7", &Answer::Allow).unwrap();
        assert_eq!(answer_of(&root, "aaaa-1111", "100-7"), Some(Answer::Allow));
        settle(&root, "aaaa-1111", "100-7").unwrap();
        assert!(pending(&root).is_empty());
        assert!(!root.join("aaaa-1111").exists(), "the empty folder goes");
        settle(&root, "aaaa-1111", "100-7").unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_settled_request_takes_no_answer() {
        let root = temp_root("settled");
        let error = answer(&root, "aaaa-1111", "100-7", &Answer::Deny).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!root.join("aaaa-1111").join("100-7.answer").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn each_request_has_its_own_answer() {
        let root = temp_root("own");
        ask(&root, &request("aaaa-1111", "100-7", 100, permission())).unwrap();
        ask(&root, &request("aaaa-1111", "101-8", 101, permission())).unwrap();
        answer(&root, "aaaa-1111", "101-8", &Answer::Deny).unwrap();
        assert_eq!(answer_of(&root, "aaaa-1111", "100-7"), None);
        settle(&root, "aaaa-1111", "100-7").unwrap();
        assert!(root.join("aaaa-1111").exists(), "kept for the other request");
        assert_eq!(answer_of(&root, "aaaa-1111", "101-8"), Some(Answer::Deny));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        let root = temp_root("ids");
        assert!(ask(&root, &request("../aaaa", "100-7", 100, permission())).is_err());
        assert!(ask(&root, &request("aaaa-1111", "../x", 100, permission())).is_err());
        assert!(answer(&root, "aaaa-1111", "1/2", &Answer::Allow).is_err());
        assert_eq!(new_id(1_794_832_127_865, 4242), "1794832127865-4242");
        assert!(is_valid_request_id(&new_id(1, 2)));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_session_asks_with_its_context() {
        let (root, away_root) = (temp_root("ask"), temp_root("ask-away"));
        let cwd = Path::new("/home/u/arcade");
        let asked = ask_from_session(&root, &away_root, Some("aaaa-1111"), cwd, " UTC or local? ", "Scores store UTC.", 5_000).unwrap();
        assert_eq!(asked.body, Body::Ask { question: "UTC or local?".into(), context: "Scores store UTC.".into(), from_reply: false });
        assert_eq!((asked.asked_at, asked.cwd.as_str()), (5, "/home/u/arcade"));
        assert_eq!(pending(&root), [asked]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_question_without_context_or_session_is_refused() {
        let (root, away_root) = (temp_root("refused"), temp_root("refused-away"));
        let cwd = Path::new("/w");
        let no_context = ask_from_session(&root, &away_root, Some("aaaa-1111"), cwd, "UTC?", "  ", 1).unwrap_err();
        assert!(no_context.contains("context are both needed") && no_context.contains("usage: kindric ask"), "{no_context}");
        assert!(ask_from_session(&root, &away_root, Some("aaaa-1111"), cwd, "", "c", 1).is_err());
        let outside = ask_from_session(&root, &away_root, None, cwd, "q", "c", 1).unwrap_err();
        assert!(outside.contains("CLAUDE_CODE_SESSION_ID"), "{outside}");
        away::set(&away_root, "aaaa-1111", away::now() + 3600).unwrap();
        let away = ask_from_session(&root, &away_root, Some("aaaa-1111"), cwd, "q", "c", 1).unwrap_err();
        assert!(away.contains("make the choice yourself"), "{away}");
        assert!(pending(&root).is_empty());
        let _ = fs::remove_dir_all(root);
        fs::remove_dir_all(away_root).unwrap();
    }

    #[test]
    fn a_typed_answer_says_which_question_it_answers() {
        let root = temp_root("typed");
        let first = Body::Ask { question: "UTC or local time?".into(), context: "Scores store UTC only.".into(), from_reply: false };
        let second = Body::Ask { question: "Keep the old board?".into(), context: "Reset on Monday.".into(), from_reply: false };
        ask(&root, &request("aaaa-1111", "100-7", 100, first)).unwrap();
        ask(&root, &request("aaaa-1111", "101-7", 101, second)).unwrap();
        ask(&root, &request("aaaa-1111", "102-7", 102, permission())).unwrap();
        assert_eq!(typed_answer(&root, "aaaa-1111", "101-7", " no \n").unwrap(), "Answer to your question \"Keep the old board?\": no");
        assert_eq!(typed_answer(&root, "aaaa-1111", "100-7", "UTC").unwrap(), "Answer to your question \"UTC or local time?\": UTC");
        assert!(typed_answer(&root, "aaaa-1111", "102-7", "yes").unwrap_err().contains("only the answer to kindric ask"));
        assert!(typed_answer(&root, "aaaa-1111", "999-7", "yes").unwrap_err().contains("already settled"));
        fs::remove_dir_all(root).unwrap();
    }

    /// The words of the trial of 2026-11-16 (e10), after which the session asked, did the work
    /// that did not depend on the answer, ended its turn, and finished once answered.
    #[test]
    fn the_session_is_told_to_go_on_without_guessing() {
        assert!(SENT.contains("do only the work that does not depend on it"));
        assert!(SENT.contains("end your turn now") && SENT.contains("Do not guess"));
        assert!(START.contains(r#"kindric ask "<question>" "<context>""#) && START.contains("AskUserQuestion"));
        assert!(START.contains("in 2 or 3 sentences") && START.contains("the last lines of the reply"), "{START}");
    }

    #[test]
    fn answers_keep_their_shape_on_disk() {
        let choices = Answer::Choices { answers: BTreeMap::from([("Red or blue?".to_string(), "Blue".to_string())]) };
        let json = serde_json::to_string(&choices).unwrap();
        assert_eq!(json, r#"{"kind":"choices","answers":{"Red or blue?":"Blue"}}"#);
        assert_eq!(serde_json::to_string(&Answer::Allow).unwrap(), r#"{"kind":"allow"}"#);
        let asked = request("aaaa-1111", "1-2", 3, Body::Ask { question: "q".into(), context: "c".into(), from_reply: false });
        let json = serde_json::to_string(&asked).unwrap();
        assert!(json.contains(r#""kind":"ask""#), "{json}");
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), asked);
    }

    fn touched_at(root: &Path, request: &Request, when: SystemTime) {
        let path = file(root, &request.session_id, &request.id, REQUEST).unwrap();
        fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
    }

    /// The case of 2026-11-18: the hook was killed, the answer written, the request stayed.
    #[test]
    fn a_request_whose_hook_stopped_touching_it_goes_with_its_answer() {
        let root = temp_root("gone");
        let now = SystemTime::now();
        let ago = |seconds: u64| now - std::time::Duration::from_secs(seconds);
        let killed = request("aaaa-1111", "1-1", 1, Body::Permission { tool: "Bash".into(), input: serde_json::json!({"command": "ls"}) });
        let waiting = request("aaaa-1111", "1-2", 2, Body::Question { questions: serde_json::json!([]) });
        // From its JSON: the fields of an ask may grow.
        let ask_body: Body = serde_json::from_value(serde_json::json!({"kind": "ask", "question": "q", "context": "c"})).unwrap();
        let asked = request("bbbb-2222", "1-3", unix(ago(3600)), ask_body);
        for each in [&killed, &waiting, &asked] {
            ask(&root, each).unwrap();
        }
        answer(&root, "aaaa-1111", "1-1", &Answer::Allow).unwrap();
        touched_at(&root, &killed, ago(GONE_SECONDS));
        touched_at(&root, &waiting, ago(GONE_SECONDS - 2));
        touched_at(&root, &asked, ago(3600));
        let ids: Vec<String> = live_pending(&root, now).into_iter().map(|each| each.id).collect();
        assert_eq!(ids, ["1-2", "1-3"], "a hook still touching it, and a kindric ask, which no hook waits for");
        assert!(!file(&root, "aaaa-1111", "1-1", ANSWER).unwrap().exists(), "its answer goes too");
        assert_eq!(pending(&root).len(), 2);
        fs::remove_dir_all(&root).unwrap();
    }

    fn unix(time: SystemTime) -> i64 {
        i64::try_from(time.duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap()
    }

    #[test]
    fn a_kindric_ask_unanswered_for_18_hours_goes_and_a_hook_decides_for_its_own() {
        let root = temp_root("expired");
        let now = SystemTime::now();
        let asked_ago = |seconds: i64| unix(now) - seconds;
        let ask_body = || Body::Ask { question: "q".into(), context: "c".into(), from_reply: false };
        let young = request("aaaa-1111", "1-1", asked_ago(ASK_LIFETIME_SECONDS - 1), ask_body());
        let old = request("aaaa-1111", "1-2", asked_ago(ASK_LIFETIME_SECONDS), ask_body());
        let from_reply = request("bbbb-2222", "1-3", asked_ago(ASK_LIFETIME_SECONDS + 60), Body::Ask { question: "q".into(), context: "c".into(), from_reply: true });
        let hooked = request("bbbb-2222", "1-4", asked_ago(2 * ASK_LIFETIME_SECONDS), permission());
        for each in [&young, &old, &from_reply, &hooked] {
            ask(&root, each).unwrap();
        }
        let ids: Vec<String> = live_pending(&root, now).into_iter().map(|each| each.id).collect();
        assert_eq!(ids, ["1-4", "1-1"], "the hook still touches its permission");
        assert!(!file(&root, "aaaa-1111", "1-2", REQUEST).unwrap().exists(), "its file goes too");
        assert_eq!(pending(&root).len(), 2);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn hiding_a_session_settles_its_requests_only() {
        let root = temp_root("hidden");
        let ask_body = || Body::Ask { question: "q".into(), context: "c".into(), from_reply: false };
        ask(&root, &request("aaaa-1111", "1-1", 1, ask_body())).unwrap();
        ask(&root, &request("aaaa-1111", "1-2", 2, permission())).unwrap();
        answer(&root, "aaaa-1111", "1-2", &Answer::Allow).unwrap();
        ask(&root, &request("bbbb-2222", "1-3", 3, ask_body())).unwrap();
        settle_session(&root, "aaaa-1111").unwrap();
        assert_eq!(pending(&root).into_iter().map(|each| each.id).collect::<Vec<_>>(), ["1-3"]);
        assert!(!root.join("aaaa-1111").exists(), "its folder and the answer go");
        settle_session(&root, "cccc-3333").unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_bar_does_not_ask_for_a_request_whose_hook_is_gone() {
        let root = temp_root("gone-bar");
        let killed = request("aaaa-1111", "1-1", 1, Body::Permission { tool: "Bash".into(), input: serde_json::json!({"command": "ls"}) });
        ask(&root, &killed).unwrap();
        touched_at(&root, &killed, SystemTime::now() - std::time::Duration::from_secs(GONE_SECONDS + 1));
        assert_eq!(pending_after_typed_answers(&root, SystemTime::now(), |_| None, |_| false), []);
        assert_eq!(pending(&root), [], "settled");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_beat_of_the_hook_touches_its_request_and_writes_it_again_once_taken_for_gone() {
        let root = temp_root("beat");
        let waiting = request("aaaa-1111", "1-1", 1, Body::Permission { tool: "Bash".into(), input: serde_json::json!({"command": "ls"}) });
        ask(&root, &waiting).unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(3600);
        touched_at(&root, &waiting, old);
        beat(&root, &waiting).unwrap();
        assert_eq!(live_pending(&root, SystemTime::now()), std::slice::from_ref(&waiting), "touched: alive");
        settle(&root, "aaaa-1111", "1-1").unwrap();
        beat(&root, &waiting).unwrap();
        assert_eq!(pending(&root), [waiting], "written again after the computer slept");
        fs::remove_dir_all(&root).unwrap();
    }
}
