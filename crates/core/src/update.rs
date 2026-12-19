//! What kindric can update to: the changes `origin/main` has over the commit it was built from,
//! in the copy it was built from (decisions 691, 721). Git is asked through its command.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use kindric_accounts::console::hide_console;
use serde::Serialize;

use crate::git::{failure, git, run, text};

/// One change since the build: a pull request merged into `main`, or a commit pushed directly,
/// or for a kindric installed from a release, a newer release (`version`, `release.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub pull: Option<u32>,
    pub title: String,
    pub version: Option<String>,
}

const MAIN: &str = "origin/main";

/// Brings `origin/main` of `copy` up to date.
pub fn fetch(copy: &Path) -> Result<(), String> {
    there(copy)?;
    remote_git(copy, &["fetch", "--quiet", "origin", "main"])
}

/// Brings main of `copy` up to `origin/main`, only forward (decision 721). Refused when the copy
/// is on another branch; git's own refusal (a file not committed in the way, main gone another
/// way) is given as git says it.
pub fn pull(copy: &Path) -> Result<(), String> {
    there(copy)?;
    let branch = git(copy, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map(|out| text(&out).trim().to_string()).unwrap_or_default();
    if branch != "main" {
        let on = if branch.is_empty() { "no branch" } else { branch.as_str() };
        return Err(format!("{} is on {on}, not main: switch it to main to update", copy.display()));
    }
    // Not `git pull`: with the user's `pull.rebase` it would rebase instead of moving forward.
    remote_git(copy, &["fetch", "--quiet", "origin", "main"])?;
    git(copy, &["merge", "--ff-only", "--quiet", MAIN]).map(|_| ()).map_err(String::from)
}

/// Git that talks to `origin`: it never asks for a password, an application has no terminal to
/// type it in.
fn remote_git(copy: &Path, args: &[&str]) -> Result<(), String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(copy).args(args).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    hide_console(&mut command);
    let output = command.output().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "git not found: install git".to_string(),
        _ => format!("git could not be run: {error}"),
    })?;
    if !output.status.success() {
        return Err(failure(copy, args, &output).into());
    }
    Ok(())
}

/// The changes `origin/main` has over `built`, as last fetched, the newest first.
pub fn changes(copy: &Path, built: &str) -> Result<Vec<Change>, String> {
    if built.is_empty() {
        return Err("kindric was not built from a git copy: it cannot update itself from one".to_string());
    }
    there(copy)?;
    let known = run(copy, &["cat-file", "-e", &format!("{built}^{{commit}}")])?;
    if !known.status.success() {
        return Err(format!(
            "kindric was built from commit {built}, which {} does not have: install it again from this copy",
            copy.display()
        ));
    }
    let range = format!("{built}..{MAIN}");
    let log = git(copy, &["log", "--first-parent", "--format=%s%x1f%b%x1e", &range]).map_err(String::from)?;
    Ok(text(&log).split('\x1e').filter_map(change).collect())
}

fn there(copy: &Path) -> Result<(), String> {
    if copy.as_os_str().is_empty() {
        return Err("kindric was not built from a git copy: it cannot update itself from one".to_string());
    }
    if !copy.is_dir() {
        return Err(format!("kindric was built from {}, which is no longer there", copy.display()));
    }
    Ok(())
}

/// One record of the log: `subject \x1f body`. GitHub's merge names the pull request in its
/// subject and puts its title on the first line of the body.
fn change(record: &str) -> Option<Change> {
    let (subject, body) = record.trim_start_matches('\n').split_once('\x1f')?;
    let subject = subject.trim();
    if subject.is_empty() {
        return None;
    }
    let title = body.lines().map(str::trim).find(|line| !line.is_empty());
    match pull_number(subject) {
        Some(number) => Some(Change { pull: Some(number), title: title.unwrap_or(subject).to_string(), version: None }),
        None => Some(Change { pull: None, title: subject.to_string(), version: None }),
    }
}

/// `Merge pull request #102 from owner/branch` → 102.
fn pull_number(subject: &str) -> Option<u32> {
    let rest = subject.strip_prefix("Merge pull request #")?;
    let (number, from) = rest.split_once(' ')?;
    from.starts_with("from ").then(|| number.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::git::setup_git;

    /// An `origin` with one commit on main, and a clone of it, in a fresh folder named after
    /// the test. Returns the folder of the test.
    fn origin_and_clone(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        setup_git(&work, &["init", "-q"]);
        commit(&work, "a.txt", "first");
        setup_git(&root, &["clone", "-q", "--bare", "work", "origin.git"]);
        setup_git(&work, &["remote", "add", "origin", "../origin.git"]);
        setup_git(&root, &["clone", "-q", "origin.git", "copy"]);
        root
    }

    fn commit(dir: &Path, file: &str, message: &str) {
        fs::write(dir.join(file), message).unwrap();
        setup_git(dir, &["add", "-A"]);
        setup_git(dir, &["commit", "-q", "-m", message]);
    }

    /// A branch with one commit, merged into main the way GitHub does it, then pushed.
    fn merge_pull(work: &Path, number: u32, title: &str) {
        let branch = format!("pull-{number}");
        setup_git(work, &["checkout", "-q", "-b", &branch]);
        commit(work, &format!("{branch}.txt"), title);
        setup_git(work, &["checkout", "-q", "main"]);
        let subject = format!("Merge pull request #{number} from owner/{branch}");
        setup_git(work, &["merge", "-q", "--no-ff", &branch, "-m", &subject, "-m", title]);
        setup_git(work, &["push", "-q", "origin", "main"]);
    }

    fn head(dir: &Path) -> String {
        setup_git(dir, &["rev-parse", "HEAD"])
    }

    #[test]
    fn pulls_and_direct_commits_since_the_build_newest_first() {
        let root = origin_and_clone("listed");
        let work = root.join("work");
        let copy = root.join("copy");
        let built = head(&copy);
        merge_pull(&work, 5, "Atlas: a lighter sky");
        commit(&work, "b.txt", "Docs: a typo");
        setup_git(&work, &["push", "-q", "origin", "main"]);
        merge_pull(&work, 7, "MCP: messages after /clear");

        fetch(&copy).unwrap();

        assert_eq!(
            changes(&copy, &built).unwrap(),
            vec![
                Change { pull: Some(7), title: "MCP: messages after /clear".to_string(), version: None },
                Change { pull: None, title: "Docs: a typo".to_string(), version: None },
                Change { pull: Some(5), title: "Atlas: a lighter sky".to_string(), version: None },
            ]
        );
    }

    #[test]
    fn nothing_when_main_has_not_moved() {
        let root = origin_and_clone("same");
        let copy = root.join("copy");
        fetch(&copy).unwrap();
        assert_eq!(changes(&copy, &head(&copy)).unwrap(), Vec::new());
    }

    #[test]
    fn only_what_was_fetched() {
        let root = origin_and_clone("unfetched");
        let copy = root.join("copy");
        let built = head(&copy);
        merge_pull(&root.join("work"), 3, "Not fetched yet");
        assert_eq!(changes(&copy, &built).unwrap(), Vec::new());
    }

    #[test]
    fn a_commit_the_copy_does_not_have_is_named() {
        let root = origin_and_clone("unknown");
        let unknown = "0123456789abcdef0123456789abcdef01234567";
        let error = changes(&root.join("copy"), unknown).unwrap_err();
        assert!(error.contains(unknown), "{error}");
        assert!(error.contains("install it again"), "{error}");
    }

    #[test]
    fn a_copy_that_is_gone_is_named() {
        let gone = std::env::temp_dir().join(format!("kindric-update-gone-{}", std::process::id()));
        let error = changes(&gone, "abc").unwrap_err();
        assert!(error.contains(&gone.display().to_string()), "{error}");
        assert!(fetch(&gone).unwrap_err().contains("no longer there"));
    }

    #[test]
    fn a_build_outside_git_cannot_update() {
        assert!(changes(Path::new(""), "").unwrap_err().contains("not built from a git copy"));
        assert!(fetch(Path::new("")).unwrap_err().contains("not built from a git copy"));
    }

    #[test]
    fn only_github_merges_name_a_pull_request() {
        assert_eq!(pull_number("Merge pull request #102 from LouisStani/x"), Some(102));
        assert_eq!(pull_number("Merge branch 'main' into x"), None);
        assert_eq!(pull_number("Merge pull request #x from y"), None);
        assert_eq!(pull_number("Merge pull request #4 into y"), None);
    }

    #[test]
    fn pull_brings_main_forward() {
        let root = origin_and_clone("pull");
        let copy = root.join("copy");
        merge_pull(&root.join("work"), 9, "New");
        pull(&copy).unwrap();
        assert_eq!(head(&copy), head(&root.join("work")));
    }

    #[test]
    fn pull_refuses_another_branch() {
        let root = origin_and_clone("branch");
        let copy = root.join("copy");
        setup_git(&copy, &["checkout", "-q", "-b", "atlas"]);
        let error = pull(&copy).unwrap_err();
        assert!(error.contains("is on atlas, not main"), "{error}");
    }

    #[test]
    fn pull_gives_git_s_refusal_of_a_file_in_the_way() {
        let root = origin_and_clone("dirty");
        let copy = root.join("copy");
        let before = head(&copy);
        commit(&root.join("work"), "a.txt", "changed on main");
        setup_git(&root.join("work"), &["push", "-q", "origin", "main"]);
        fs::write(copy.join("a.txt"), "changed here, not committed").unwrap();
        let error = pull(&copy).unwrap_err();
        assert!(error.contains("a.txt"), "{error}");
        assert_eq!(head(&copy), before);
    }

    /// The real copy: run by hand, `KINDRIC_COPY=<copy> KINDRIC_BUILT=<commit> cargo test -p
    /// kindric-core real_copy -- --ignored --nocapture`. Does not fetch.
    #[test]
    #[ignore]
    fn real_copy() {
        let copy = PathBuf::from(std::env::var("KINDRIC_COPY").unwrap());
        let built = std::env::var("KINDRIC_BUILT").unwrap();
        for change in changes(&copy, &built).unwrap() {
            println!("{:?} {}", change.pull, change.title);
        }
    }
}
