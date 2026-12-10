//! What starts a workflow on an event (decision 766): a session of its project that finished a
//! turn, or a pull request opened in its repository. kindric asks `gh` for the open pull requests
//! and keeps, per workflow, those it has seen in `workflows/triggers/<slug>.json`, so that each one
//! starts one pass, and none of those already open the first time it looks.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use kindric_accounts::files::{create_private_dir, write_atomic};
use serde::{Deserialize, Serialize};

use crate::git::hide_console;

/// How often kindric asks for the open pull requests of each workflow started by one.
pub const PR_EVERY_MINUTES: u32 = 5;

/// The most pull requests asked for at once.
const PR_LIMIT: &str = "100";

/// The longest reply of a session given as a pass's input; the rest is cut.
const REPLY_CHARS: usize = 4000;

/// An open pull request, as `gh pr list --json number,title,headRefName,url` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    #[serde(rename = "headRefName")]
    pub branch: String,
    pub url: String,
}

/// What kindric keeps of a workflow started by pull requests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The pull requests already seen, by number.
    #[serde(default)]
    pub pull_requests: Vec<u64>,
    /// When kindric last asked, in milliseconds since the epoch.
    #[serde(default)]
    pub asked_at: u128,
    /// Why the last look failed, for the page; none when it worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

fn file(root: &Path, slug: &str) -> PathBuf {
    root.join("triggers").join(format!("{slug}.json"))
}

/// What kindric keeps of the workflow `slug`; nothing yet when it never looked.
pub fn seen(root: &Path, slug: &str) -> Option<Seen> {
    let text = fs::read_to_string(file(root, slug)).ok()?;
    serde_json::from_str(&text).ok()
}

fn keep(root: &Path, slug: &str, seen: &Seen) -> io::Result<()> {
    let text = serde_json::to_string_pretty(seen).map_err(io::Error::other)?;
    create_private_dir(&root.join("triggers"))?;
    write_atomic(&file(root, slug), &text)
}

/// Whether the workflow `slug` is due a look at `now`: never looked, or PR_EVERY_MINUTES ago.
pub fn pr_look_due(root: &Path, slug: &str, now: u128) -> bool {
    seen(root, slug).is_none_or(|seen| now.saturating_sub(seen.asked_at) >= u128::from(PR_EVERY_MINUTES) * 60_000)
}

/// The pull requests of `looked` (the open ones, or why they could not be listed) not seen yet by
/// the workflow `slug`, which kindric now keeps as seen. The first look starts nothing: what is
/// open then was there before the workflow listened.
pub fn new_pull_requests(root: &Path, slug: &str, looked: Result<Vec<PullRequest>, String>, now: u128) -> io::Result<Vec<PullRequest>> {
    let before = seen(root, slug);
    let mut kept = before.clone().unwrap_or_default();
    kept.asked_at = now;
    let open = match looked {
        Ok(open) => open,
        Err(problem) => {
            kept.problem = Some(problem);
            keep(root, slug, &kept)?;
            return Ok(Vec::new());
        }
    };
    kept.problem = None;
    let fresh: Vec<PullRequest> = open.into_iter().filter(|pr| !kept.pull_requests.contains(&pr.number)).collect();
    kept.pull_requests.extend(fresh.iter().map(|pr| pr.number));
    kept.pull_requests.sort_unstable();
    keep(root, slug, &kept)?;
    Ok(if before.is_some() { fresh } else { Vec::new() })
}

/// The open pull requests of the repository in `folder`, asked of `gh`. Err: why not, in a
/// sentence the user can act on.
pub fn open_pull_requests(gh: &str, folder: &Path) -> Result<Vec<PullRequest>, String> {
    let mut command = Command::new(gh);
    command
        .args(["pr", "list", "--state", "open", "--json", "number,title,headRefName,url", "--limit", PR_LIMIT])
        .current_dir(folder)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1");
    hide_console(&mut command);
    let output = command.output().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "gh, GitHub's command, is not installed: install it (https://cli.github.com) and run `gh auth login`.".to_string(),
        _ => format!("cannot run gh in {}: {error}", folder.display()),
    })?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.lines().find(|line| !line.trim().is_empty()).unwrap_or("no reason given").trim();
        return Err(format!("gh cannot list the pull requests of {}: {said}", folder.display()));
    }
    serde_json::from_slice(&output.stdout).map_err(|error| format!("gh gave pull requests kindric cannot read: {error}"))
}

/// A pass's input for the pull request `pr`.
pub fn pr_input(pr: &PullRequest) -> String {
    format!("Pull request #{} opened: {}\nbranch: {}\n{}", pr.number, pr.title, pr.branch, pr.url)
}

/// A pass's input for a session named `name` (`account/short id` as `key`) that finished a turn
/// in `folder`, its last reply `reply`, cut past REPLY_CHARS characters.
pub fn session_input(name: &str, key: &str, folder: &str, reply: &str) -> String {
    let reply = reply.trim();
    let mut cut: String = reply.chars().take(REPLY_CHARS).collect();
    if cut.len() < reply.len() {
        cut.push_str(" […]");
    }
    let said = if cut.is_empty() { "(no text)".to_string() } else { cut };
    format!("Session « {name} » ({key}) finished a turn in {folder}. Its last reply:\n\n{said}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-workflow-triggers-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn pr(number: u64) -> PullRequest {
        PullRequest { number, title: format!("Fix {number}"), branch: format!("fix-{number}"), url: format!("https://github.com/o/r/pull/{number}") }
    }

    #[test]
    fn a_pull_request_starts_one_pass_and_those_open_at_the_first_look_none() {
        let root = temp_root("seen");
        assert!(pr_look_due(&root, "review", 1_000), "never looked");
        assert_eq!(new_pull_requests(&root, "review", Ok(vec![pr(1), pr(2)]), 1_000).unwrap(), Vec::new(), "the first look starts nothing");
        assert!(!pr_look_due(&root, "review", 1_000 + 60_000));
        assert!(pr_look_due(&root, "review", 1_000 + 5 * 60_000));
        assert_eq!(new_pull_requests(&root, "review", Ok(vec![pr(1), pr(2), pr(3)]), 2_000).unwrap(), vec![pr(3)]);
        assert_eq!(new_pull_requests(&root, "review", Ok(vec![pr(3)]), 3_000).unwrap(), Vec::new(), "seen once is enough");
        assert_eq!(seen(&root, "review").unwrap().pull_requests, vec![1, 2, 3]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_look_is_kept_for_the_page_and_starts_nothing() {
        let root = temp_root("failed");
        new_pull_requests(&root, "review", Ok(vec![pr(1)]), 1_000).unwrap();
        assert_eq!(new_pull_requests(&root, "review", Err("gh is not logged in".into()), 2_000).unwrap(), Vec::new());
        let kept = seen(&root, "review").unwrap();
        assert_eq!((kept.problem.as_deref(), kept.pull_requests, kept.asked_at), (Some("gh is not logged in"), vec![1], 2_000));
        assert_eq!(new_pull_requests(&root, "review", Ok(vec![pr(1), pr(2)]), 3_000).unwrap(), vec![pr(2)], "the next look works again");
        assert_eq!(seen(&root, "review").unwrap().problem, None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gh_missing_says_how_to_get_it() {
        let error = open_pull_requests("kindric-no-such-gh", &std::env::temp_dir()).unwrap_err();
        assert!(error.contains("https://cli.github.com"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn the_open_pull_requests_come_from_gh_in_the_workflow_folder() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("gh");
        fs::create_dir_all(&root).unwrap();
        let gh = root.join("gh");
        let reply = r#"[{"number":7,"title":"Add x","headRefName":"add-x","url":"https://github.com/o/r/pull/7"}]"#;
        fs::write(&gh, format!("#!/bin/sh\n[ \"$1 $2\" = 'pr list' ] && [ \"$(pwd -P)\" = '{}' ] && echo '{reply}' && exit 0\necho 'no repo here' >&2\nexit 1\n", root.canonicalize().unwrap().display())).unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let gh = gh.to_string_lossy().into_owned();
        let open = open_pull_requests(&gh, &root).unwrap();
        assert_eq!(open, vec![PullRequest { number: 7, title: "Add x".into(), branch: "add-x".into(), url: "https://github.com/o/r/pull/7".into() }]);
        let error = open_pull_requests(&gh, &std::env::temp_dir()).unwrap_err();
        assert!(error.ends_with(": no repo here"), "{error}");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_inputs_say_what_happened() {
        assert_eq!(pr_input(&pr(4)), "Pull request #4 opened: Fix 4\nbranch: fix-4\nhttps://github.com/o/r/pull/4");
        let text = session_input("api", "louis/ab12", "~/api", "  Done: tests pass.  ");
        assert_eq!(text, "Session « api » (louis/ab12) finished a turn in ~/api. Its last reply:\n\nDone: tests pass.");
        let long = session_input("api", "louis/ab12", "~/api", &"é".repeat(REPLY_CHARS + 10));
        assert!(long.ends_with(" […]") && long.matches('é').count() == REPLY_CHARS);
        assert!(session_input("api", "k", "~", "").ends_with("(no text)"));
    }
}
