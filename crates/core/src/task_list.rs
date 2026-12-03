//! The task list a session keeps with Claude Code's TaskCreate and TaskUpdate (decision 368): what
//! it does concretely, how far it is and the time left, for kindric's page; and
//! `kindric task-check`, the PreToolUse hook that has a long turn make one, since sessions do not
//! on their own. Claude Code writes each task in `<config>/tasks/<session id>/<id>.json`, the
//! file's date being its last change. None of this is documented: whatever is missing or changes
//! gives no progress and refuses nothing.
//!
//! The time left is measured in the transcript, on the session's work time only (decision 632): the
//! files say neither when a task started nor how long the session waited for the user, and a list
//! lasts many turns.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::changes::unix_seconds;
use crate::images::{is_prompt, shell_command, tail, user_text};
use crate::mailbox::is_valid_session_id;

/// How far a session is in its task list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskProgress {
    /// The task in progress, in the words Claude Code shows while it runs ("Writing the tests").
    pub doing: Option<String>,
    /// What that task is about, as the session described it.
    pub about: Option<String>,
    pub done: usize,
    pub total: usize,
    /// Seconds of work left at the pace of the tasks done, as the end of the transcript shows them;
    /// none before one is done there, and none while the session does not work.
    pub left_seconds: Option<u64>,
    /// The whole list, in order.
    pub tasks: Vec<TaskItem>,
}

/// A task of the list, as the page lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskItem {
    pub subject: String,
    /// `pending`, `in_progress` or `completed`, as Claude Code writes it.
    pub status: String,
}

#[derive(Debug, Deserialize)]
struct Task {
    id: String,
    subject: Option<String>,
    description: Option<String>,
    #[serde(rename = "activeForm")]
    active_form: Option<String>,
    status: Option<String>,
}

impl Task {
    fn is(&self, status: &str) -> bool {
        self.status.as_deref() == Some(status)
    }

    fn is_open(&self) -> bool {
        self.is("pending") || self.is("in_progress")
    }

    fn number(&self) -> u64 {
        self.id.parse().unwrap_or(u64::MAX)
    }
}

/// Tools that wait for the user's answer: the time until their result is not work.
const ASKS_THE_USER: [&str; 2] = ["AskUserQuestion", "ExitPlanMode"];

/// The end of the transcript of a session while it works, which gives the time left.
pub struct Work<'a> {
    pub transcript_tail: &'a str,
    /// Unix seconds now.
    pub now: i64,
}

/// The tasks' pace as the end of a transcript shows it, on a clock that runs only while the
/// session works: not while it waits for a prompt, a notification or the user's answer.
#[derive(Debug, Default)]
struct Pace {
    /// The work time each task done took, in seconds.
    took: Vec<u64>,
    /// When each task not done yet was set in progress, on the work clock.
    started: HashMap<String, u64>,
    /// When the last task was done, on the work clock.
    last_done: Option<u64>,
    /// The work clock now.
    now: u64,
}

impl Pace {
    /// A task without its own start, done after another, took the time since that one.
    fn record(&mut self, task: String, status: &str, clock: u64) {
        match status {
            "in_progress" => {
                self.started.insert(task, clock);
            },
            "completed" => {
                let start = self.started.remove(&task).or(self.last_done);
                if let Some(start) = start.filter(|start| clock > *start) {
                    self.took.push(clock - start);
                }
                self.last_done = Some(clock);
            },
            _ => {
                self.started.remove(&task);
            },
        }
    }

    /// The work time left for `open` tasks, `current` being the one in progress: the typical time
    /// of a task done, less what the current one already took (up to that typical time).
    fn left(&self, current: Option<&str>, open: usize) -> Option<u64> {
        let typical = median(&self.took)?;
        let start = current.and_then(|task| self.started.get(task).copied().or(self.last_done));
        let spent = start.map_or(0, |start| self.now.saturating_sub(start)).min(typical);
        Some((typical * open as u64).saturating_sub(spent))
    }
}

/// The middle value, so that one task far longer or shorter than the others does not set the pace.
fn median(values: &[u64]) -> Option<u64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let middle = sorted.len() / 2;
    match sorted.len() {
        0 => None,
        length if length % 2 == 1 => Some(sorted[middle]),
        _ => Some((sorted[middle - 1] + sorted[middle]) / 2),
    }
}

/// Whether the session waited for the user, or for something outside it, until `entry`: a message
/// that is not a tool's result (a prompt, a notification, a command typed with `!`), or the answer
/// to a tool that asks the user (`asks`, the ids of those calls).
fn waited_until(entry: &Value, asks: &HashSet<String>) -> bool {
    if user_text(entry).is_some() {
        return true;
    }
    let blocks = entry.pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
    entry.get("type").and_then(Value::as_str) == Some("user")
        && blocks
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
            .any(|block| block.get("tool_use_id").and_then(Value::as_str).is_some_and(|id| asks.contains(id)))
}

/// The tool calls of an assistant message of the main conversation.
fn tool_uses(entry: &Value) -> impl Iterator<Item = &Value> {
    let main = entry.get("type").and_then(Value::as_str) == Some("assistant") && entry.get("isSidechain").and_then(Value::as_bool) != Some(true);
    let blocks = entry.pointer("/message/content").and_then(Value::as_array).filter(|_| main).into_iter().flatten();
    blocks.filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))
}

/// Whether `entry` is Claude Code's line at the end of a turn: the session rests from there until
/// its next message.
fn ends_turn(entry: &Value) -> bool {
    entry.get("type").and_then(Value::as_str) == Some("system") && entry.get("subtype").and_then(Value::as_str) == Some("turn_duration")
}

/// Whether `entry` is a message of the conversation, the only lines that move the work clock:
/// Claude Code also writes lines while the session rests (`queue-operation`, `away_summary`,
/// `pr-link`…), some dated out of order.
fn is_message(entry: &Value) -> bool {
    matches!(entry.get("type").and_then(Value::as_str), Some("user" | "assistant"))
}

/// The pace of the tasks in the end of a transcript, `now` being Unix seconds: the session works
/// since its last line, unless that line ended its turn.
fn pace_of(transcript_tail: &str, now: i64) -> Pace {
    let mut pace = Pace::default();
    let mut asks = HashSet::new();
    let (mut clock, mut last, mut resting) = (0, None::<i64>, false);
    for entry in transcript_tail.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
        if ends_turn(&entry) {
            resting = true;
            continue;
        }
        let at = entry.get("timestamp").and_then(Value::as_str).and_then(unix_seconds);
        let Some(at) = at.filter(|_| is_message(&entry)) else {
            continue;
        };
        if let Some(before) = last.filter(|_| !resting && !waited_until(&entry, &asks)) {
            clock += u64::try_from(at - before).unwrap_or(0);
        }
        (last, resting) = (Some(last.map_or(at, |last| last.max(at))), false);
        for call in tool_uses(&entry) {
            let name = call.get("name").and_then(Value::as_str).unwrap_or_default();
            if ASKS_THE_USER.contains(&name) {
                asks.extend(call.get("id").and_then(Value::as_str).map(str::to_string));
            }
            let input = call.get("input");
            let task = input.and_then(|input| input.get("taskId")).and_then(|id| id.as_str().map(str::to_string).or_else(|| id.as_u64().map(|id| id.to_string())));
            let status = input.and_then(|input| input.get("status")).and_then(Value::as_str);
            if let (true, Some(task), Some(status)) = (name == "TaskUpdate", task, status) {
                pace.record(task, status, clock);
            }
        }
    }
    let since_last = last.filter(|_| !resting).map_or(0, |last| u64::try_from(now - last).unwrap_or(0));
    pace.now = clock + since_last;
    pace
}

fn seconds(path: &Path) -> Option<u64> {
    Some(fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn list_dir(config_dir: &Path, session_id: &str) -> Option<PathBuf> {
    is_valid_session_id(session_id).then(|| config_dir.join("tasks").join(session_id))
}

/// The tasks of the list in `dir`, each with when it last changed, in id order.
fn tasks_in(dir: &Path) -> Vec<(Task, u64)> {
    let mut tasks: Vec<(Task, u64)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .filter_map(|path| Some((serde_json::from_str(&fs::read_to_string(&path).ok()?).ok()?, seconds(&path)?)))
        .collect();
    tasks.sort_by_key(|(task, _)| task.number());
    tasks
}

/// The progress of `tasks` while one is left to do, at `pace` when the session works; none once all
/// are done.
fn progress_of(tasks: &[(Task, u64)], pace: Option<&Pace>) -> Option<TaskProgress> {
    let open = tasks.iter().filter(|(task, _)| task.is_open()).count();
    if open == 0 {
        return None;
    }
    let done = tasks.iter().filter(|(task, _)| task.is("completed")).count();
    let current = tasks.iter().map(|(task, _)| task).find(|task| task.is("in_progress"));
    let left_seconds = pace.and_then(|pace| pace.left(current.map(|task| task.id.as_str()), open));
    let text = |value: &Option<String>| value.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    Some(TaskProgress {
        doing: current.and_then(|task| text(&task.active_form).or_else(|| text(&task.subject))),
        about: current.and_then(|task| text(&task.description)),
        done,
        total: tasks.len(),
        left_seconds,
        tasks: tasks
            .iter()
            .map(|(task, _)| TaskItem {
                subject: text(&task.subject).unwrap_or_else(|| format!("task {}", task.id)),
                status: task.status.clone().unwrap_or_default(),
            })
            .collect(),
    })
}

/// How far the session `session_id` of the account in `config_dir` is in its task list; none
/// without a list, or once all its tasks are done. A list none of whose tasks changed since
/// `turn_started` (Unix seconds), when the start of the turn is known, is an old one the session
/// left: none either (decision 499). The time left comes with `work`, while the session works.
pub fn progress(config_dir: &Path, session_id: &str, turn_started: Option<i64>, work: Option<Work>) -> Option<TaskProgress> {
    let dir = list_dir(config_dir, session_id)?;
    let tasks = tasks_in(&dir);
    let changed_in_turn = |start: i64| tasks.iter().any(|(_, at)| i64::try_from(*at).is_ok_and(|at| at >= start));
    if turn_started.is_some_and(|start| !changed_in_turn(start)) {
        return None;
    }
    let pace = work.map(|work| pace_of(work.transcript_tail, work.now));
    progress_of(&tasks, pace.as_ref())
}

/// From this many tools in one turn without a task list, the next one is refused.
pub const LONG_TURN: usize = 8;

/// What the session reads when a tool is refused.
pub const REASON: &str = "This turn is long: before going on, create your task list with TaskCreate (one task \
per step of this work, with a subject, a description and an activeForm), then keep each task's status up \
to date with TaskUpdate as you go. The user follows what you do, how far you are and the time left on \
kindric's page.";

/// The tools of the last turn of a transcript's end (since the user's last prompt, or the last
/// command typed with `!`, which Claude answers too), and whether one of them made a task.
fn turn_tools(transcript_tail: &str) -> (usize, bool) {
    let mut count = 0;
    let mut created = false;
    for entry in transcript_tail.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
        if is_prompt(&entry) || shell_command(&entry).is_some() {
            (count, created) = (0, false);
            continue;
        }
        if entry.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let parts = entry.pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
        for part in parts.filter(|part| part.get("type").and_then(Value::as_str) == Some("tool_use")) {
            count += 1;
            created |= part.get("name").and_then(Value::as_str) == Some("TaskCreate");
        }
    }
    (count, created)
}

/// What `kindric task-check` prints for `input`, the JSON Claude Code gives a PreToolUse hook: a
/// refusal once the turn ran `LONG_TURN` tools with no task made in it and none left to do.
/// ToolSearch, which loads TaskCreate, and the Task tools always pass, as do the tools of a
/// subagent.
pub fn hook_answer(input: &str, config_dir: &Path) -> Option<String> {
    let input: Value = serde_json::from_str(input).ok()?;
    if input.get("hook_event_name").and_then(Value::as_str) != Some("PreToolUse") || input.get("agent_id").is_some() {
        return None;
    }
    let tool = input.get("tool_name").and_then(Value::as_str)?;
    if tool == "ToolSearch" || tool.starts_with("Task") {
        return None;
    }
    let session = input.get("session_id").and_then(Value::as_str)?;
    if tasks_in(&list_dir(config_dir, session)?).iter().any(|(task, _)| task.is_open()) {
        return None;
    }
    let (count, created) = turn_tools(&tail(Path::new(input.get("transcript_path")?.as_str()?))?);
    if created || count < LONG_TURN {
        return None;
    }
    let refusal = serde_json::json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": REASON } });
    Some(refusal.to_string())
}

/// `kindric task-check`. Nothing that goes wrong may disturb the session: it prints nothing then,
/// and the tool runs.
pub fn run_hook() {
    let mut input = String::new();
    if io::Read::read_to_string(&mut io::stdin(), &mut input).is_err() {
        return;
    }
    let Some(config_dir) = crate::permission::config_dir() else {
        return;
    };
    if let Some(answer) = hook_answer(&input, &config_dir) {
        println!("{answer}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, SystemTime};

    const SESSION: &str = "aaaa-1111";

    fn task(id: &str, status: &str) -> Task {
        Task {
            id: id.into(),
            subject: Some(format!("subject {id}")),
            description: Some(format!("about {id}")),
            active_form: Some(format!("doing {id}")),
            status: Some(status.into()),
        }
    }

    /// A line of a transcript written at `at` (Unix seconds).
    fn line(at: i64, mut entry: Value) -> String {
        entry["timestamp"] = json!(crate::changes::iso(at));
        entry.to_string()
    }

    fn update(at: i64, task: &str, status: &str) -> String {
        let call = json!({"type": "tool_use", "id": format!("call-{at}-{task}"), "name": "TaskUpdate", "input": {"taskId": task, "status": status}});
        line(at, json!({"type": "assistant", "message": {"content": [call]}}))
    }

    fn typed(at: i64, text: &str) -> String {
        line(at, json!({"type": "user", "message": {"role": "user", "content": text}}))
    }

    fn worked(at: i64) -> String {
        line(at, json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Reading the tests."}]}}))
    }

    fn pace(lines: &[String], now: i64) -> Pace {
        pace_of(&lines.join("\n"), now)
    }

    fn list(statuses: &[&str]) -> Vec<(Task, u64)> {
        statuses.iter().enumerate().map(|(at, status)| (task(&(at + 1).to_string(), status), 0)).collect()
    }

    #[test]
    fn the_task_in_progress_how_many_are_done_and_the_time_left_at_their_pace() {
        let lines = [
            typed(1000, "go"),
            update(1000, "1", "in_progress"),
            update(1100, "1", "completed"),
            update(1100, "2", "in_progress"),
            update(1200, "2", "completed"),
            update(1200, "3", "in_progress"),
            update(1500, "3", "completed"),
            update(1500, "4", "in_progress"),
        ];
        let tasks = list(&["completed", "completed", "completed", "in_progress", "pending"]);
        let progress = progress_of(&tasks, Some(&pace(&lines, 1540))).unwrap();
        assert_eq!(progress.doing.as_deref(), Some("doing 4"));
        assert_eq!(progress.about.as_deref(), Some("about 4"));
        assert_eq!((progress.done, progress.total), (3, 5));
        assert_eq!(progress.left_seconds, Some(160), "100 s a task (the 300 s one does not set it), 2 left, 40 s spent on 4");
        let listed: Vec<(&str, &str)> = progress.tasks.iter().map(|item| (item.subject.as_str(), item.status.as_str())).collect();
        assert_eq!(listed[3], ("subject 4", "in_progress"));
        assert_eq!(listed.len(), 5);
    }

    #[test]
    fn the_time_the_session_waits_for_the_user_is_not_work() {
        let question = json!({"type": "tool_use", "id": "ask-1", "name": "AskUserQuestion", "input": {}});
        let answer = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "ask-1", "content": "yes"}]}});
        let lines = [
            typed(1000, "go"),
            update(1000, "1", "in_progress"),
            update(1100, "1", "completed"),
            typed(40_000, "carry on"),
            update(40_010, "2", "in_progress"),
            line(40_060, json!({"type": "assistant", "message": {"content": [question]}})),
            line(50_000, answer),
            update(50_050, "2", "completed"),
            update(50_050, "3", "in_progress"),
            line(50_055, json!({"type": "user", "message": {"content": "<task-notification>done</task-notification>"}})),
        ];
        let pace = pace(&lines, 50_070);
        assert_eq!(pace.took, [100, 100], "the night before the prompt and the time to answer are left out");
        let tasks = list(&["completed", "completed", "in_progress", "pending"]);
        assert_eq!(progress_of(&tasks, Some(&pace)).unwrap().left_seconds, Some(185), "2 tasks of 100 s, 15 s spent on 3 (not the 5 s until the notification)");
    }

    /// Lines of Claude Code 2.1.335 between two turns (transcript of 2026-12-03), shortened.
    #[test]
    fn the_lines_written_while_the_session_rests_do_not_move_the_clock() {
        let rests = |at: i64| line(at, json!({"type": "system", "subtype": "turn_duration", "durationMs": 51_000}));
        let lines = [
            typed(1000, "go"),
            update(1000, "1", "in_progress"),
            worked(1050),
            rests(1051),
            line(1300, json!({"type": "system", "subtype": "away_summary", "content": "…"})),
            line(1500, json!({"type": "queue-operation", "operation": "enqueue"})),
            line(1600, json!({"type": "pr-link", "url": "https://github.com/example/pull/1"})),
            // Relaunched by a hook, with no message: the work starts again here.
            worked(1700),
            update(1750, "1", "completed"),
            update(1750, "2", "in_progress"),
            worked(1755),
            rests(1756),
        ];
        let pace = pace(&lines, 9000);
        assert_eq!(pace.took, [100], "50 s before the rest, 50 s after the relaunch");
        let tasks = list(&["completed", "in_progress"]);
        assert_eq!(progress_of(&tasks, Some(&pace)).unwrap().left_seconds, Some(95), "5 s spent on 2: the rest since 1756 is not");
    }

    // 95 messages of 63 251 were dated before the one above them, by up to 120 s (2026-12-03).
    #[test]
    fn a_message_dated_before_the_one_above_counts_no_time_twice() {
        let lines = [typed(1000, "go"), update(1000, "1", "in_progress"), worked(1100), worked(1040), update(1120, "1", "completed")];
        assert_eq!(pace(&lines, 1120).took, [120]);
    }

    #[test]
    fn the_work_before_the_list_does_not_set_the_pace() {
        let mut lines = vec![typed(0, "go")];
        lines.extend((1..=30).map(|step| worked(step * 1000)));
        lines.extend([update(30_000, "1", "in_progress"), update(30_060, "1", "completed"), update(30_060, "2", "in_progress")]);
        let tasks = list(&["completed", "in_progress"]);
        assert_eq!(progress_of(&tasks, Some(&pace(&lines, 30_070))).unwrap().left_seconds, Some(50));
    }

    #[test]
    fn a_task_done_without_being_started_took_the_time_since_the_one_before() {
        let lines = [
            typed(1000, "go"),
            update(1000, "1", "in_progress"),
            update(1060, "1", "completed"),
            update(1180, "2", "completed"),
            update(1180, "3", "completed"),
        ];
        let pace = pace(&lines, 1200);
        assert_eq!(pace.took, [60, 120], "3, done along with 2, took no time of its own");
        assert_eq!(progress_of(&list(&["completed", "completed", "completed", "pending"]), Some(&pace)).unwrap().left_seconds, Some(90));
    }

    #[test]
    fn a_task_longer_than_the_others_leaves_its_own_time_spent() {
        let lines = [typed(1000, "go"), update(1000, "1", "in_progress"), update(1100, "1", "completed"), update(1100, "2", "in_progress")];
        let pace = pace(&lines, 1600);
        assert_eq!(progress_of(&list(&["completed", "in_progress"]), Some(&pace)).unwrap().left_seconds, Some(0));
        let tasks = list(&["completed", "in_progress", "pending"]);
        assert_eq!(progress_of(&tasks, Some(&pace)).unwrap().left_seconds, Some(100), "the next task still takes its 100 s");
    }

    #[test]
    fn no_time_left_before_a_task_is_done_nor_while_the_session_does_not_work() {
        let lines = [typed(1000, "go"), update(1000, "1", "in_progress")];
        let tasks = list(&["in_progress", "pending"]);
        assert_eq!(progress_of(&tasks, Some(&pace(&lines, 1100))).unwrap().left_seconds, None, "none done yet");
        let tasks = list(&["completed", "pending"]);
        assert_eq!(progress_of(&tasks, None).unwrap().left_seconds, None);
        assert_eq!(progress_of(&tasks, None).unwrap().doing, None, "nothing in progress");
    }

    #[test]
    fn the_typical_time_is_the_middle_one() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[300, 100, 100]), Some(100));
        assert_eq!(median(&[100, 60, 120, 3000]), Some(110));
    }

    #[test]
    fn a_list_all_done_or_empty_shows_nothing() {
        assert_eq!(progress_of(&[(task("1", "completed"), 1100)], Some(&Pace::default())), None);
        assert_eq!(progress_of(&[], None), None);
    }

    #[test]
    fn without_an_active_form_the_subject_says_what_it_does() {
        let mut current = task("1", "in_progress");
        current.active_form = Some("  ".into());
        assert_eq!(progress_of(&[(current, 1)], None).unwrap().doing.as_deref(), Some("subject 1"));
    }

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-tasks-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn write_task(dir: &Path, id: &str, status: &str, at: SystemTime) {
        let path = dir.join(format!("{id}.json"));
        let body = json!({"id": id, "subject": format!("subject {id}"), "description": "d", "activeForm": format!("doing {id}"), "status": status, "blocks": [], "blockedBy": []});
        fs::write(&path, body.to_string()).unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
    }

    /// The files of the trial of 2026-11-18 (Claude Code 2.1.327), shortened.
    #[test]
    fn the_progress_is_read_from_claude_codes_task_files() {
        let root = scratch("read");
        let dir = root.join("tasks").join(SESSION);
        fs::create_dir_all(&dir).unwrap();
        let start = SystemTime::now() - Duration::from_secs(600);
        fs::write(dir.join(".lock"), "").unwrap();
        fs::write(dir.join(".highwatermark"), "3").unwrap();
        write_task(&dir, "1", "completed", start + Duration::from_secs(120));
        write_task(&dir, "2", "in_progress", start + Duration::from_secs(121));
        write_task(&dir, "10", "pending", start);
        let transcript = [typed(1000, "go"), update(1000, "1", "in_progress"), update(1120, "1", "completed"), update(1121, "2", "in_progress")].join("\n");
        let work = Work { transcript_tail: &transcript, now: 1131 };
        let progress = progress(&root, SESSION, None, Some(work)).unwrap();
        assert_eq!((progress.doing.as_deref(), progress.done, progress.total), (Some("doing 2"), 1, 3));
        let order: Vec<&str> = progress.tasks.iter().map(|item| item.subject.as_str()).collect();
        assert_eq!(order, ["subject 1", "subject 2", "subject 10"], "by number, not by name");
        assert_eq!(progress.left_seconds, Some(230), "120 s a task, 2 left, 10 s spent on 2");
        assert_eq!(super::progress(&root, SESSION, None, None).unwrap().left_seconds, None, "the session does not work");
        assert_eq!(super::progress(&root, "../x", None, None), None);
        assert_eq!(super::progress(&root, "bbbb-2222", None, None), None, "no list");
        fs::remove_dir_all(&root).unwrap();
    }

    // Decision 499: a list the turn did not touch is an old one, left behind.
    #[test]
    fn a_list_no_task_of_which_changed_in_the_turn_is_left_out() {
        let root = scratch("turn");
        let dir = root.join("tasks").join(SESSION);
        fs::create_dir_all(&dir).unwrap();
        let start = SystemTime::now() - Duration::from_secs(600);
        write_task(&dir, "1", "completed", start + Duration::from_secs(100));
        write_task(&dir, "2", "in_progress", start + Duration::from_secs(200));
        let at = |offset: u64| i64::try_from((start + Duration::from_secs(offset)).duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap();
        assert!(progress(&root, SESSION, Some(at(200)), None).is_some(), "the last change in the turn's first second counts");
        assert!(progress(&root, SESSION, Some(at(150)), None).is_some());
        assert_eq!(progress(&root, SESSION, Some(at(201)), None), None, "nothing changed since the prompt");
        fs::remove_dir_all(&root).unwrap();
    }

    fn prompt(text: &str) -> String {
        json!({"type": "user", "message": {"role": "user", "content": text}}).to_string()
    }

    fn tools(names: &[&str]) -> String {
        let parts: Vec<Value> = names.iter().map(|name| json!({"type": "tool_use", "name": name, "input": {}})).collect();
        json!({"type": "assistant", "message": {"content": parts}}).to_string()
    }

    fn result() -> String {
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "ok"}]}}).to_string()
    }

    #[test]
    fn the_tools_are_counted_since_the_last_prompt() {
        let tail = [prompt("first"), tools(&["Bash"; 9]), prompt("second"), tools(&["Read", "Bash"]), result(), tools(&["Edit"])].join("\n");
        assert_eq!(turn_tools(&tail), (3, false));
        let made = [prompt("go"), tools(&["Bash", "TaskCreate"]), result()].join("\n");
        assert_eq!(turn_tools(&made), (2, true));
        let notified = [prompt("go"), tools(&["Bash"]), prompt("<task-notification>done</task-notification>"), tools(&["Bash"])].join("\n");
        assert_eq!(turn_tools(&notified).0, 2, "a notification is not the user's prompt");
        // A command typed with `!` starts a turn too: Claude answers it.
        let shell = [prompt("go"), tools(&["Bash"; 9]), prompt("<bash-input>git push</bash-input>"), tools(&["Bash"])].join("\n");
        assert_eq!(turn_tools(&shell).0, 1, "a command typed with ! starts a turn");
    }

    fn pre_tool(tool: &str, transcript: &Path) -> String {
        json!({"session_id": SESSION, "hook_event_name": "PreToolUse", "tool_name": tool, "transcript_path": transcript, "tool_input": {}}).to_string()
    }

    #[test]
    fn a_long_turn_without_a_list_is_refused_until_it_makes_one() {
        let root = scratch("hook");
        fs::create_dir_all(&root).unwrap();
        let transcript = root.join("t.jsonl");
        fs::write(&transcript, [prompt("go"), tools(&["Bash"; LONG_TURN - 1])].join("\n")).unwrap();
        assert_eq!(hook_answer(&pre_tool("Write", &transcript), &root), None, "short so far");
        fs::write(&transcript, [prompt("go"), tools(&["Bash"; LONG_TURN])].join("\n")).unwrap();
        let refused: Value = serde_json::from_str(&hook_answer(&pre_tool("Write", &transcript), &root).unwrap()).unwrap();
        assert_eq!(refused["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(refused["hookSpecificOutput"]["permissionDecisionReason"], REASON);
        for passes in ["ToolSearch", "TaskCreate", "TaskUpdate"] {
            assert_eq!(hook_answer(&pre_tool(passes, &transcript), &root), None, "{passes}");
        }
        let mut subagent: Value = serde_json::from_str(&pre_tool("Write", &transcript)).unwrap();
        subagent["agent_id"] = json!("a1");
        assert_eq!(hook_answer(&subagent.to_string(), &root), None, "a subagent's tool");

        let dir = root.join("tasks").join(SESSION);
        fs::create_dir_all(&dir).unwrap();
        write_task(&dir, "1", "pending", SystemTime::now());
        assert_eq!(hook_answer(&pre_tool("Write", &transcript), &root), None, "a task left to do");
        write_task(&dir, "1", "completed", SystemTime::now());
        assert!(hook_answer(&pre_tool("Write", &transcript), &root).is_some(), "an old list, all done");
        fs::write(&transcript, [prompt("go"), tools(&["Bash"; LONG_TURN]), tools(&["TaskCreate"]), tools(&["Bash"; 3])].join("\n")).unwrap();
        assert_eq!(hook_answer(&pre_tool("Write", &transcript), &root), None, "a list made in this turn, now all done");
        assert_eq!(hook_answer("", &root), None, "the probe of kindric-accounts gives no input");
        fs::remove_dir_all(&root).unwrap();
    }
}
