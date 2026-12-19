//! The pull requests of a session, read with `gh`, GitHub's own program: the one of the branch
//! checked out where it works, and those Claude Code noted for it (`jobs/<short id>/state.json`),
//! since a session often goes back to the main branch once its pull request is open.
//! Nothing is written on GitHub, and kindric never sees the user's token.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use kindric_accounts::console::hide_console;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::copy_files;

/// Everything the page shows, in one question to GitHub.
const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    number title state isDraft url headRefName baseRefName mergeable body createdAt
    additions deletions changedFiles
    commits(last: 100) { totalCount nodes { commit { oid messageHeadline } } }
    head: commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 100) { nodes {
      ... on CheckRun { name status conclusion startedAt completedAt detailsUrl
        checkSuite { workflowRun { event workflow { name } } } }
      ... on StatusContext { context state targetUrl createdAt }
    } } } } } }
    latestReviews(first: 50) { nodes { author { login } state body submittedAt url } }
    reviewThreads(first: 100) { nodes { isResolved path line originalLine
      comments(first: 1) { totalCount nodes { author { login } body createdAt url } } } }
  } }
}";

/// What is known of the pull request of a session, or why none is shown.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Found { pull: Box<Pull>, others: Vec<Link> },
    /// No pull request: `branch` is the one checked out, None outside a repository or on no branch.
    NoPull { branch: Option<String> },
    /// `gh` is not installed; `install` is how to, on this system.
    Missing { install: &'static str },
    /// `gh` is there, with no GitHub account.
    SignedOut,
    Failed { message: String },
}

/// A pull request of the session, to choose it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub number: u64,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open,
    Draft,
    Merged,
    Closed,
}

/// Dates are those of GitHub, ISO 8601 in UTC.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub body: String,
    pub state: State,
    pub branch: String,
    pub base: String,
    /// GitHub cannot merge it as it is.
    pub conflicts: bool,
    pub opened: String,
    pub added: u64,
    pub removed: u64,
    pub files: u64,
    /// The last hundred, the oldest first, among `commit_count`.
    pub commits: Vec<Commit>,
    pub commit_count: u64,
    pub checks: Vec<Check>,
    pub reviews: Vec<Review>,
    /// The comments on lines nobody resolved.
    pub threads: Vec<Thread>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Failed,
    Running,
    Waiting,
    Passed,
    Skipped,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    /// The workflow of GitHub Actions it is part of.
    pub workflow: Option<String>,
    pub state: CheckState,
    pub started: Option<String>,
    pub ended: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Review {
    pub author: String,
    /// "approved", "changes_requested", "commented" or "dismissed".
    pub state: String,
    pub body: String,
    pub at: Option<String>,
    pub url: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Thread {
    pub path: String,
    pub line: Option<u64>,
    pub author: String,
    pub body: String,
    pub at: String,
    pub url: String,
    /// The answers under its first comment.
    pub replies: u64,
}

/// A pull request the link names, as GitHub's own questions want it.
struct Place<'a> {
    host: &'a str,
    owner: &'a str,
    name: &'a str,
    number: u64,
}

/// `https://<host>/<owner>/<name>/pull/<number>`, and nothing else.
fn place_of(url: &str) -> Option<Place<'_>> {
    let mut parts = url.strip_prefix("https://")?.split('/');
    let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
    let named = [host, owner, name].iter().all(|part| !part.is_empty());
    if !named || parts.next() != Some("pull") {
        return None;
    }
    let number = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some(Place { host, owner, name, number })
}

/// The links of the pull requests Claude Code noted for the background session `short_id` of the
/// account in `account_dir`, the oldest first. The file is not documented: whatever it lacks
/// gives none.
pub fn noted(account_dir: &Path, short_id: &str) -> Vec<String> {
    let state = account_dir.join("jobs").join(short_id).join("state.json");
    std::fs::read_to_string(state).map(|text| noted_in(&text)).unwrap_or_default()
}

fn noted_in(state_json: &str) -> Vec<String> {
    let state: Value = serde_json::from_str(state_json).unwrap_or_default();
    let children = state["children"].as_array().into_iter().flatten();
    let mut links: Vec<String> = Vec::new();
    for child in children.filter(|child| child["kind"] == "pr") {
        if let Some(href) = child["href"].as_str().filter(|href| place_of(href).is_some() && !links.iter().any(|link| link == href)) {
            links.push(href.to_string());
        }
    }
    links
}

/// The pull request of a session that works in `folder`: `wanted` when it is one of its own, else
/// the open one of the branch, else the last of those `noted`, else the one of the branch.
pub fn read(folder: &Path, noted: &[String], wanted: Option<&str>) -> Answer {
    // A folder that is gone fails like a program that is missing.
    if !folder.is_dir() {
        return Answer::Failed { message: format!("{} is gone", folder.display()) };
    }
    read_with(&|args| gh(folder, args), copy_files::branch(folder), noted, wanted)
}

/// Why `gh` gave nothing.
enum Refusal {
    Missing,
    SignedOut,
    Failed(String),
}

type Gh<'a> = dyn Fn(&[&str]) -> io::Result<Output> + 'a;

fn gh(folder: &Path, args: &[&str]) -> io::Result<Output> {
    let mut command = Command::new("gh");
    command.args(args).current_dir(folder).stdin(Stdio::null());
    // Never a question nobody would see, and nothing but the answer in the output.
    command.env("GH_PROMPT_DISABLED", "1").env("GH_NO_UPDATE_NOTIFIER", "1").env("NO_COLOR", "1").env_remove("GH_FORCE_TTY");
    hide_console(&mut command);
    command.output()
}

fn asked(gh: &Gh, args: &[&str]) -> Result<Output, Refusal> {
    let output = gh(args).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Refusal::Missing,
        _ => Refusal::Failed(format!("gh could not be run: {error}")),
    })?;
    // The exit code gh keeps for "not signed in" (gh help exit-codes).
    if output.status.code() == Some(4) {
        return Err(Refusal::SignedOut);
    }
    Ok(output)
}

fn said(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let first = stderr.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with("hint:"));
    first.unwrap_or("gh failed without saying why").to_string()
}

fn read_with(gh: &Gh, branch: Option<String>, noted: &[String], wanted: Option<&str>) -> Answer {
    match answer(gh, branch, noted, wanted) {
        Ok(answer) => answer,
        Err(Refusal::Missing) => Answer::Missing { install: INSTALL },
        Err(Refusal::SignedOut) => Answer::SignedOut,
        Err(Refusal::Failed(message)) => Answer::Failed { message },
    }
}

#[cfg(target_os = "macos")]
const INSTALL: &str = "brew install gh";
#[cfg(windows)]
const INSTALL: &str = "winget install --id GitHub.cli";
/// The name of the package changes from one distribution to the other: the page that lists them.
#[cfg(all(unix, not(target_os = "macos")))]
const INSTALL: &str = "https://github.com/cli/cli/blob/trunk/docs/install_linux.md";

#[derive(Deserialize)]
struct OfBranch {
    url: String,
    state: String,
}

/// The pull request of the branch checked out, if any.
fn of_branch(gh: &Gh) -> Result<Option<OfBranch>, Refusal> {
    let output = asked(gh, &["pr", "view", "--json", "url,state"])?;
    if output.status.success() {
        return serde_json::from_slice(&output.stdout)
            .map(Some)
            .map_err(|error| Refusal::Failed(format!("gh pr view gave an answer kindric cannot read: {error}")));
    }
    let message = said(&output);
    // Said in English whatever the system speaks. Without a repository of GitHub there is none.
    let none = ["no pull requests found", "no git remotes found", "none of the git remotes"];
    if none.iter().any(|known| message.contains(known)) { Ok(None) } else { Err(Refusal::Failed(message)) }
}

fn answer(gh: &Gh, branch: Option<String>, noted: &[String], wanted: Option<&str>) -> Result<Answer, Refusal> {
    let here = match &branch {
        Some(_) => of_branch(gh)?.filter(|found| place_of(&found.url).is_some()),
        None => None,
    };
    let mut links: Vec<&str> = noted.iter().map(String::as_str).filter(|link| place_of(link).is_some()).collect();
    if let Some(found) = &here
        && !links.contains(&found.url.as_str())
    {
        links.push(&found.url);
    }
    let open_here = here.as_ref().filter(|found| found.state == "OPEN").map(|found| found.url.as_str());
    let chosen = wanted.filter(|url| links.contains(url)).or(open_here).or(links.last().copied());
    let Some(url) = chosen else {
        return Ok(Answer::NoPull { branch });
    };
    let others = links.iter().filter_map(|link| Some(Link { number: place_of(link)?.number, url: link.to_string() })).collect();
    Ok(Answer::Found { pull: Box::new(pull_at(gh, url)?), others })
}

fn pull_at(gh: &Gh, url: &str) -> Result<Pull, Refusal> {
    let Some(Place { host, owner, name, number }) = place_of(url) else {
        return Err(Refusal::Failed(format!("not the link of a pull request: {url}")));
    };
    let (query, owner, name, number) = (format!("query={QUERY}"), format!("owner={owner}"), format!("name={name}"), format!("number={number}"));
    // `-f` keeps a name made of digits a text.
    let output = asked(gh, &["api", "graphql", "--hostname", host, "-f", &query, "-f", &owner, "-f", &name, "-F", &number])?;
    // A part the account may not read comes empty, with an error beside it: the rest is shown.
    let pull = serde_json::from_slice::<Value>(&output.stdout).ok().map(|answer| answer["data"]["repository"]["pullRequest"].clone());
    match pull {
        Some(pull) if pull.is_object() => Ok(pull_of(&pull)),
        _ => Err(Refusal::Failed(said(&output))),
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn some_text(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty()).map(str::to_string)
}

fn nodes(value: &Value) -> impl Iterator<Item = &Value> {
    value["nodes"].as_array().into_iter().flatten()
}

/// An account deleted since is "ghost", as on GitHub.
fn author(value: &Value) -> String {
    some_text(&value["author"]["login"]).unwrap_or_else(|| "ghost".to_string())
}

fn pull_of(pull: &Value) -> Pull {
    let state = match (pull["state"].as_str(), pull["isDraft"].as_bool()) {
        (Some("MERGED"), _) => State::Merged,
        (Some("CLOSED"), _) => State::Closed,
        (_, Some(true)) => State::Draft,
        _ => State::Open,
    };
    let commit = |node: &Value| Commit { id: text(&node["commit"]["oid"]), title: text(&node["commit"]["messageHeadline"]) };
    let rollup = nodes(&pull["head"]).next().map(|head| &head["commit"]["statusCheckRollup"]["contexts"]);
    Pull {
        number: pull["number"].as_u64().unwrap_or_default(),
        url: text(&pull["url"]),
        title: text(&pull["title"]),
        body: text(&pull["body"]),
        state,
        branch: text(&pull["headRefName"]),
        base: text(&pull["baseRefName"]),
        conflicts: pull["mergeable"] == "CONFLICTING",
        opened: text(&pull["createdAt"]),
        added: pull["additions"].as_u64().unwrap_or_default(),
        removed: pull["deletions"].as_u64().unwrap_or_default(),
        files: pull["changedFiles"].as_u64().unwrap_or_default(),
        commits: nodes(&pull["commits"]).map(commit).collect(),
        commit_count: pull["commits"]["totalCount"].as_u64().unwrap_or_default(),
        checks: rollup.map(checks_of).unwrap_or_default(),
        reviews: nodes(&pull["latestReviews"]).filter_map(review_of).collect(),
        threads: nodes(&pull["reviewThreads"]).filter_map(thread_of).collect(),
    }
}

/// The checks of the last commit, what needs a look first. One run again counts once, the last time.
fn checks_of(contexts: &Value) -> Vec<Check> {
    let mut places: HashMap<(String, String, String), usize> = HashMap::new();
    let mut checks: Vec<Check> = Vec::new();
    for node in nodes(contexts) {
        let check = check_of(node);
        // The same job for a push and for the pull request is two checks.
        let event = text(&node["checkSuite"]["workflowRun"]["event"]);
        let key = (check.workflow.clone().unwrap_or_default(), check.name.clone(), event);
        match places.get(&key) {
            // ISO dates in UTC compare as text.
            Some(&place) if checks[place].started <= check.started => checks[place] = check,
            Some(_) => {}
            None => {
                places.insert(key, checks.len());
                checks.push(check);
            }
        }
    }
    checks.sort_by_key(|check| check.state as u8);
    checks
}

fn check_of(node: &Value) -> Check {
    if node["context"].is_string() {
        // A status, set by a service that is no GitHub app.
        let state = match node["state"].as_str() {
            Some("SUCCESS") => CheckState::Passed,
            Some("FAILURE" | "ERROR") => CheckState::Failed,
            _ => CheckState::Waiting,
        };
        return Check { name: text(&node["context"]), workflow: None, state, started: some_text(&node["createdAt"]), ended: None, url: some_text(&node["targetUrl"]) };
    }
    let state = match (node["status"].as_str(), node["conclusion"].as_str()) {
        (Some("IN_PROGRESS"), _) => CheckState::Running,
        (Some("COMPLETED"), Some("SUCCESS")) => CheckState::Passed,
        (Some("COMPLETED"), Some("NEUTRAL" | "SKIPPED" | "STALE")) => CheckState::Skipped,
        (Some("COMPLETED"), _) => CheckState::Failed,
        _ => CheckState::Waiting,
    };
    Check {
        name: text(&node["name"]),
        workflow: some_text(&node["checkSuite"]["workflowRun"]["workflow"]["name"]),
        state,
        started: some_text(&node["startedAt"]),
        ended: some_text(&node["completedAt"]),
        url: some_text(&node["detailsUrl"]),
    }
}

/// A review that says something: one left only to hold its comments on lines is in `threads`.
fn review_of(node: &Value) -> Option<Review> {
    let state = text(&node["state"]).to_lowercase();
    let body = text(&node["body"]);
    if state == "pending" || (state == "commented" && body.trim().is_empty()) {
        return None;
    }
    Some(Review { author: author(node), state, body, at: some_text(&node["submittedAt"]), url: text(&node["url"]) })
}

fn thread_of(node: &Value) -> Option<Thread> {
    if node["isResolved"] == true {
        return None;
    }
    let first = nodes(&node["comments"]).next()?;
    Some(Thread {
        path: text(&node["path"]),
        // The line moved out of the changes since: the one it was written on.
        line: node["line"].as_u64().or(node["originalLine"].as_u64()),
        author: author(first),
        body: text(&first["body"]),
        at: text(&first["createdAt"]),
        url: text(&first["url"]),
        replies: node["comments"]["totalCount"].as_u64().unwrap_or(1).saturating_sub(1),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;

    const ONE: &str = "https://github.com/acme/web/pull/41";
    const TWO: &str = "https://github.com/acme/web/pull/42";

    fn output(code: i32, stdout: &str, stderr: &str) -> Output {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(code as u32);
        Output { status, stdout: stdout.into(), stderr: stderr.into() }
    }

    fn graphql(number: u64) -> Output {
        let pull = json!({ "number": number, "url": format!("https://github.com/acme/web/pull/{number}"), "state": "OPEN" });
        output(0, &json!({ "data": { "repository": { "pullRequest": pull } } }).to_string(), "")
    }

    /// `gh` as it answers `pr view`, then GitHub for the number asked; gives the answer and the
    /// number it was asked for.
    fn read_where(view: impl Fn() -> Output, branch: Option<&str>, noted: &[&str], wanted: Option<&str>) -> (Answer, Option<u64>) {
        let asked = RefCell::new(None);
        let noted: Vec<String> = noted.iter().map(|link| link.to_string()).collect();
        let gh = |args: &[&str]| {
            if args[0] == "pr" {
                return Ok(view());
            }
            let number = args.iter().find_map(|arg| arg.strip_prefix("number=")).unwrap().parse().unwrap();
            *asked.borrow_mut() = Some(number);
            Ok(graphql(number))
        };
        let answer = read_with(&gh, branch.map(str::to_string), &noted, wanted);
        (answer, asked.into_inner())
    }

    fn none() -> Output {
        output(1, "", "no pull requests found for branch \"main\"\n")
    }

    #[test]
    fn a_link_names_a_pull_request_or_nothing() {
        let place = place_of(TWO).unwrap();
        assert_eq!((place.host, place.owner, place.name, place.number), ("github.com", "acme", "web", 42));
        for other in ["http://github.com/a/b/pull/1", "https://github.com/a/b/pull/1/files", "https://github.com/a/b/issues/1", "https://github.com/a/b/pull/x", "https:///a/b/pull/1", "--repo"] {
            assert!(place_of(other).is_none(), "{other}");
        }
    }

    #[test]
    fn the_pull_requests_claude_code_noted_are_read_once_each() {
        let children = json!([
            { "id": "41", "href": ONE, "kind": "pr" },
            { "id": "x", "href": "https://example.com/x", "kind": "pr" },
            { "id": "7", "href": "https://github.com/acme/web/issues/7", "kind": "issue" },
            { "id": "42", "href": TWO, "kind": "pr" },
            { "id": "41", "href": ONE, "kind": "pr" },
        ]);
        assert_eq!(noted_in(&json!({ "state": "done", "children": children }).to_string()), [ONE, TWO]);
        for other in ["", "{broken", "{}", r#"{"children":null}"#, r#"{"children":[1,{"kind":"pr"}]}"#] {
            assert!(noted_in(other).is_empty(), "{other}");
        }
    }

    #[test]
    fn the_open_one_of_the_branch_comes_first_then_the_last_noted() {
        let here = |state: &'static str| move || output(0, &json!({ "url": ONE, "state": state }).to_string(), "hint: wait\n");
        assert_eq!(read_where(here("OPEN"), Some("cart"), &[TWO], None).1, Some(41));
        assert_eq!(read_where(here("MERGED"), Some("cart"), &[ONE, TWO], None).1, Some(42));
        assert_eq!(read_where(here("MERGED"), Some("cart"), &[], None).1, Some(41), "its branch is all there is");
        assert_eq!(read_where(none, Some("main"), &[ONE, TWO], None).1, Some(42), "back on the main branch");
        assert_eq!(read_where(none, None, &[ONE], None).1, Some(41), "on no branch, gh is not asked for it");
    }

    #[test]
    fn the_one_wanted_is_shown_when_it_is_of_the_session() {
        let (answer, asked) = read_where(none, Some("main"), &[ONE, TWO], Some(ONE));
        assert_eq!(asked, Some(41));
        let Answer::Found { pull, others } = answer else { panic!("{answer:?}") };
        assert_eq!(pull.number, 41);
        assert_eq!(others.iter().map(|link| link.number).collect::<Vec<_>>(), [41, 42]);
        assert_eq!(read_where(none, Some("main"), &[TWO], Some(ONE)).1, Some(42));
    }

    #[test]
    fn no_pull_request_says_the_branch() {
        for stderr in ["no pull requests found for branch \"cart\"", "no git remotes found", "none of the git remotes configured for this repository point to a known GitHub host."] {
            let (answer, asked) = read_where(|| output(1, "", stderr), Some("cart"), &[], None);
            assert_eq!((answer, asked), (Answer::NoPull { branch: Some("cart".to_string()) }, None), "{stderr}");
        }
        assert_eq!(read_where(none, None, &[], None).0, Answer::NoPull { branch: None });
    }

    #[test]
    fn what_keeps_gh_from_answering_is_told_apart() {
        let missing = |_: &[&str]| Err(io::Error::from(io::ErrorKind::NotFound));
        assert!(matches!(read_with(&missing, Some("cart".into()), &[], None), Answer::Missing { .. }));
        assert_eq!(read_where(|| output(4, "", "To get started with GitHub CLI, please run:  gh auth login"), Some("cart"), &[TWO], None).0, Answer::SignedOut);
        let offline = "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com";
        assert_eq!(read_where(|| output(1, "", offline), Some("cart"), &[], None).0, Answer::Failed { message: "error connecting to api.github.com".to_string() });
    }

    #[test]
    fn a_folder_that_is_gone_is_said() {
        let gone = std::env::temp_dir().join(format!("kindric-pull-gone-{}", std::process::id()));
        assert_eq!(read(&gone, &[TWO.to_string()], None), Answer::Failed { message: format!("{} is gone", gone.display()) });
    }

    #[test]
    fn a_pull_request_github_does_not_give_says_why() {
        let gh = |_: &[&str]| Ok(output(1, r#"{"data":{"repository":{"pullRequest":null}}}"#, "gh: Could not resolve to a PullRequest with the number of 42.\n"));
        let answer = read_with(&gh, None, &[TWO.to_string()], None);
        assert_eq!(answer, Answer::Failed { message: "gh: Could not resolve to a PullRequest with the number of 42.".to_string() });
    }

    #[test]
    fn the_state_of_a_pull_request_is_one_word() {
        let state = |state: &str, draft: bool| pull_of(&json!({ "state": state, "isDraft": draft })).state;
        assert_eq!(state("OPEN", false), State::Open);
        assert_eq!(state("OPEN", true), State::Draft);
        assert_eq!(state("MERGED", false), State::Merged);
        assert_eq!(state("CLOSED", true), State::Closed);
    }

    #[test]
    fn checks_run_again_count_once_and_failures_come_first() {
        let run = |name: &str, event: &str, status: &str, conclusion: Option<&str>, started: &str| {
            let suite = json!({ "workflowRun": { "event": event, "workflow": { "name": "CI" } } });
            json!({ "name": name, "status": status, "conclusion": conclusion, "startedAt": started, "checkSuite": suite })
        };
        let contexts = json!({ "nodes": [
            run("lint", "push", "COMPLETED", Some("SUCCESS"), "2026-12-19T10:00:00Z"),
            run("test", "push", "COMPLETED", Some("SUCCESS"), "2026-12-19T11:00:00Z"),
            run("test", "push", "COMPLETED", Some("FAILURE"), "2026-12-19T10:00:00Z"),
            run("test", "pull_request", "COMPLETED", Some("TIMED_OUT"), "2026-12-19T10:00:00Z"),
            run("docs", "push", "COMPLETED", Some("SKIPPED"), "2026-12-19T10:00:00Z"),
            run("build", "push", "IN_PROGRESS", None, "2026-12-19T10:00:00Z"),
            run("deploy", "push", "QUEUED", None, "2026-12-19T10:00:00Z"),
            { "context": "preview", "state": "ERROR", "targetUrl": "https://example.com/p", "createdAt": "2026-12-19T10:00:00Z" },
        ] });
        let seen: Vec<(String, CheckState)> = checks_of(&contexts).into_iter().map(|check| (check.name, check.state)).collect();
        let expected = [
            ("test", CheckState::Failed),
            ("preview", CheckState::Failed),
            ("build", CheckState::Running),
            ("deploy", CheckState::Waiting),
            ("lint", CheckState::Passed),
            ("test", CheckState::Passed),
            ("docs", CheckState::Skipped),
        ];
        assert_eq!(seen, expected.map(|(name, state)| (name.to_string(), state)));
    }

    #[test]
    fn what_is_left_to_answer_is_kept() {
        let comment = |total: u64| json!({ "totalCount": total, "nodes": [{ "author": null, "body": "why?", "createdAt": "2026-12-19T10:00:00Z", "url": "u" }] });
        let pull = pull_of(&json!({
            "latestReviews": { "nodes": [
                { "author": { "login": "ada" }, "state": "APPROVED", "body": "", "submittedAt": "2026-12-19T10:00:00Z" },
                { "author": { "login": "bob" }, "state": "COMMENTED", "body": " " },
                { "author": { "login": "eve" }, "state": "CHANGES_REQUESTED", "body": "no" },
            ] },
            "reviewThreads": { "nodes": [
                { "isResolved": true, "path": "a.rs", "line": 1, "comments": comment(1) },
                { "isResolved": false, "path": "b.rs", "line": null, "originalLine": 8, "comments": comment(3) },
                { "isResolved": false, "path": "c.rs", "comments": { "nodes": [] } },
            ] },
        }));
        let reviews: Vec<(&str, &str)> = pull.reviews.iter().map(|review| (review.author.as_str(), review.state.as_str())).collect();
        assert_eq!(reviews, [("ada", "approved"), ("eve", "changes_requested")]);
        assert_eq!(pull.threads.len(), 1);
        let thread = &pull.threads[0];
        assert_eq!((thread.path.as_str(), thread.line, thread.author.as_str(), thread.replies), ("b.rs", Some(8), "ghost", 2));
    }
}
