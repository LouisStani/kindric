//! Starts of a blueprint on an event: a session of a project that finished a turn, or a pull
//! request opened in a project's repository. The event fills the Start node's inputs that bear
//! the names of its fields; the listener's own values fill the others.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::exec::hide_console;

/// One sentence that says what happened, given by every event: what 1.0 gave as `{{input}}`.
pub const SAID: &str = "input";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listen {
    pub on: Event,
    /// The project whose sessions or pull requests start a run, and the folder the run works in.
    pub project: String,
    /// None: the account kindric would pick for a session in that project.
    #[serde(default)]
    pub account: Option<String>,
    /// Values of the Start node's inputs the event does not give.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A session working in the project finished a turn.
    SessionDone,
    /// A pull request was opened in the project's repository.
    PrOpened,
}

impl Event {
    /// The fields this event gives.
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Event::SessionDone => &[SAID, "session", "folder", "reply"],
            Event::PrOpened => &[SAID, "number", "title", "branch", "url"],
        }
    }

    /// How the page and the problems name it.
    pub fn label(self) -> &'static str {
        match self {
            Event::SessionDone => "a session finished a turn",
            Event::PrOpened => "a pull request was opened",
        }
    }
}

/// What is wrong with the listener `listen`, number `which` (from 1) of a Start node whose inputs
/// are `inputs`, in sentences the user can act on.
pub fn problems(which: usize, listen: &Listen, inputs: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    if listen.project.trim().is_empty() {
        found.push(format!("Event {which} has no project to listen to."));
    }
    let given = listen.on.fields();
    for input in inputs {
        if !given.contains(input) && !listen.values.contains_key(*input) {
            found.push(format!("Event {which} gives no value for « {input} »."));
        }
    }
    for name in listen.values.keys() {
        if given.contains(&name.as_str()) {
            found.push(format!(
                "Event {which} gives « {name} » itself: when {}, it is filled from what happened.",
                listen.on.label()
            ));
        } else if !inputs.contains(&name.as_str()) {
            found.push(format!(
                "Event {which} gives « {name} », which is not an input of Start."
            ));
        }
    }
    found
}

/// How often the pull requests of a project are asked for, in seconds.
pub const PR_EVERY_SECONDS: i64 = 5 * 60;

/// The most pull requests asked for at once.
const PR_LIMIT: &str = "100";

/// An open pull request, as `gh pr list --json number,title,headRefName,url` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    #[serde(rename = "headRefName")]
    pub branch: String,
    pub url: String,
}

impl PullRequest {
    /// The fields of `Event::PrOpened` for this pull request.
    pub fn fields(&self) -> BTreeMap<String, String> {
        let said = format!(
            "Pull request #{} opened: {}\nbranch: {}\n{}",
            self.number, self.title, self.branch, self.url
        );
        [
            (SAID, said),
            ("number", self.number.to_string()),
            ("title", self.title.clone()),
            ("branch", self.branch.clone()),
            ("url", self.url.clone()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
    }
}

/// The longest reply of a session an event gives; the rest is cut.
pub const REPLY_CHARS: usize = 4000;

/// A session that finished a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTurn {
    pub session_id: String,
    /// `account/short id` (or `account/session id`), as kindric names it.
    pub key: String,
    pub name: String,
    /// The folder it works in.
    pub folder: PathBuf,
    /// Its last reply.
    pub reply: String,
}

impl SessionTurn {
    /// The fields of `Event::SessionDone` for this turn.
    pub fn fields(&self) -> BTreeMap<String, String> {
        let reply = self.reply.trim();
        let mut cut: String = reply.chars().take(REPLY_CHARS).collect();
        if cut.len() < reply.len() {
            cut.push_str(" […]");
        }
        let folder = self.folder.display().to_string();
        let said = format!(
            "Session « {} » ({}) finished a turn in {folder}. Its last reply:\n\n{}",
            self.name,
            self.key,
            if cut.is_empty() { "(no text)" } else { &cut }
        );
        [
            (SAID, said),
            ("session", self.key.clone()),
            ("folder", folder),
            ("reply", cut),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
    }
}

/// What the service keeps of the events between two looks: `<root>/events.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// By project folder.
    #[serde(default)]
    pub pull_requests: BTreeMap<String, SeenPullRequests>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SeenPullRequests {
    /// The pull requests already seen, by number.
    #[serde(default)]
    pub numbers: Vec<u64>,
    /// When they were last asked for, in seconds since the Unix epoch.
    #[serde(default)]
    pub asked_at: i64,
}

impl SeenPullRequests {
    /// The pull requests of `open` not seen yet, now kept as seen. The first look starts
    /// nothing: what is open then was there before anything listened.
    pub fn fresh(
        seen: Option<&mut Self>,
        open: Vec<PullRequest>,
        now: i64,
    ) -> (Self, Vec<PullRequest>) {
        let first = seen.is_none();
        let mut kept = seen.map(std::mem::take).unwrap_or_default();
        kept.asked_at = now;
        let fresh: Vec<PullRequest> = open
            .into_iter()
            .filter(|pr| !kept.numbers.contains(&pr.number))
            .collect();
        kept.numbers.extend(fresh.iter().map(|pr| pr.number));
        kept.numbers.sort_unstable();
        (kept, if first { Vec::new() } else { fresh })
    }
}

/// The values a run started by `listen` begins with: those of the event's `fields` that are
/// inputs of Start, and the listener's own.
pub fn values(
    listen: &Listen,
    fields: BTreeMap<String, String>,
    inputs: &[&str],
) -> BTreeMap<String, String> {
    let mut values = listen.values.clone();
    values.extend(
        fields
            .into_iter()
            .filter(|(name, _)| inputs.contains(&name.as_str())),
    );
    values
}

/// The open pull requests of the repository in `folder`, asked of `gh`. Err: why not, in a
/// sentence the user can act on.
pub fn open_pull_requests(gh: &str, folder: &Path) -> Result<Vec<PullRequest>, String> {
    let mut command = Command::new(gh);
    command
        .args([
            "pr",
            "list",
            "--state",
            "open",
            "--json",
            "number,title,headRefName,url",
        ])
        .args(["--limit", PR_LIMIT])
        .current_dir(folder)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1");
    hide_console(&mut command);
    let output = command.output().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound if !folder.is_dir() => {
            format!(
                "{} does not exist: no pull request can be asked for there.",
                folder.display()
            )
        }
        io::ErrorKind::NotFound => "gh, GitHub's command, is not installed: install it \
            (https://cli.github.com) and run `gh auth login`, for the workflows started by a pull \
            request."
            .to_owned(),
        _ => format!("gh could not run in {}: {error}", folder.display()),
    })?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no reason given")
            .trim()
            .to_owned();
        return Err(format!(
            "gh cannot list the pull requests of {}: {said}",
            folder.display()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("gh gave pull requests kindric cannot read: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(on: Event, project: &str, values: &[(&str, &str)]) -> Listen {
        Listen {
            on,
            project: project.into(),
            account: None,
            values: values
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        }
    }

    #[test]
    fn the_event_and_the_values_fill_every_input() {
        let pr = listen(Event::PrOpened, "~/api", &[("goal", "review")]);
        assert_eq!(problems(1, &pr, &["url", "goal"]), Vec::<String>::new());
        assert_eq!(
            problems(1, &pr, &["url", "goal", "reply"]),
            vec!["Event 1 gives no value for « reply »."],
            "reply is a field of a session's turn, not of a pull request"
        );
        let turn = listen(Event::SessionDone, " ", &[("reply", "x"), ("other", "1")]);
        assert_eq!(
            problems(2, &turn, &["reply"]),
            vec![
                "Event 2 has no project to listen to.",
                "Event 2 gives « other », which is not an input of Start.",
                "Event 2 gives « reply » itself: when a session finished a turn, it is filled from what happened.",
            ]
        );
    }

    #[test]
    fn a_listener_reads_as_its_json() {
        let text = r#"{"on":"session_done","project":"~/web","values":{"goal":"check"}}"#;
        let read: Listen = serde_json::from_str(text).unwrap();
        assert_eq!(
            read,
            listen(Event::SessionDone, "~/web", &[("goal", "check")])
        );
        let back = serde_json::to_value(listen(Event::PrOpened, "~/p", &[])).unwrap();
        assert_eq!(back["on"], "pr_opened");
    }

    fn pr(number: u64) -> PullRequest {
        PullRequest {
            number,
            title: format!("Fix {number}"),
            branch: format!("fix-{number}"),
            url: format!("https://github.com/o/r/pull/{number}"),
        }
    }

    #[test]
    fn only_pull_requests_opened_after_the_first_look_are_fresh() {
        let (mut seen, fresh) = SeenPullRequests::fresh(None, vec![pr(1), pr(2)], 10);
        assert_eq!(fresh, Vec::new());
        assert_eq!((seen.numbers.clone(), seen.asked_at), (vec![1, 2], 10));
        let (mut seen, fresh) = SeenPullRequests::fresh(Some(&mut seen), vec![pr(3), pr(2)], 20);
        assert_eq!(fresh, vec![pr(3)]);
        assert_eq!(seen.numbers, vec![1, 2, 3]);
        let (seen, fresh) = SeenPullRequests::fresh(Some(&mut seen), vec![pr(3)], 30);
        assert_eq!(fresh, Vec::new());
        assert_eq!((seen.numbers, seen.asked_at), (vec![1, 2, 3], 30));
    }

    #[test]
    fn a_run_begins_with_the_fields_its_start_takes_and_the_listener_values() {
        let pr_listen = listen(Event::PrOpened, "~/api", &[("goal", "review")]);
        let values = values(&pr_listen, pr(7).fields(), &["goal", "number", SAID]);
        assert_eq!(
            values.into_iter().collect::<Vec<_>>(),
            vec![
                ("goal".to_owned(), "review".to_owned()),
                (
                    SAID.to_owned(),
                    "Pull request #7 opened: Fix 7\nbranch: fix-7\nhttps://github.com/o/r/pull/7"
                        .to_owned()
                ),
                ("number".to_owned(), "7".to_owned()),
            ]
        );
    }

    #[test]
    fn gh_says_what_to_do_when_it_cannot_run() {
        let here = std::env::temp_dir();
        let missing = open_pull_requests("kindric-no-such-gh", &here).unwrap_err();
        assert!(missing.contains("gh auth login"), "{missing}");
        let gone = here.join("kindric-no-such-project");
        let nowhere = open_pull_requests("kindric-no-such-gh", &gone).unwrap_err();
        assert!(nowhere.contains("does not exist"), "{nowhere}");
    }

    #[test]
    fn a_turn_says_who_finished_where_and_its_reply_cut() {
        let turn = SessionTurn {
            session_id: "abc".into(),
            key: "louis/ab12".into(),
            name: "Fix the build".into(),
            folder: PathBuf::from("/home/louis/web"),
            reply: format!("  {}é  ", "a".repeat(REPLY_CHARS)),
        };
        let fields = turn.fields();
        assert_eq!(fields["session"], "louis/ab12");
        assert_eq!(fields["folder"], "/home/louis/web");
        assert_eq!(fields["reply"], format!("{} […]", "a".repeat(REPLY_CHARS)));
        assert!(fields[SAID].starts_with(
            "Session « Fix the build » (louis/ab12) finished a turn in /home/louis/web. \
             Its last reply:\n\naaa"
        ));
        let silent = SessionTurn {
            reply: " ".into(),
            ..turn
        };
        assert!(silent.fields()[SAID].ends_with("Its last reply:\n\n(no text)"));
        assert_eq!(silent.fields()["reply"], "");
    }
}
