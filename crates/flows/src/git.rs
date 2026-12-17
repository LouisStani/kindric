//! The Git node: what the run changed, committed on the run's branch, pushed, and offered as a
//! pull request. kindric runs git and gh itself, out of the agents' sandbox, with the user's own
//! configuration and credentials; neither may ask anything: what would need an answer fails, and
//! the node says why in its `error` field.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::blueprint::GIT_GIVES;
use crate::exec::hide_console;
use crate::stop::Stop;

/// What a Git node does, its texts filled.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Work {
    /// The commit's message; none: nothing is committed.
    pub message: Option<String>,
    pub push: bool,
    /// Title and body; the branch is pushed first.
    pub pull_request: Option<(String, String)>,
}

/// Where the run works: its worktree and the branch it is on.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    pub worktree: &'a Path,
    pub branch: &'a str,
    /// The project's own folder: the pull request goes to the branch it is on.
    pub project: &'a Path,
}

/// Does `work` in `place`, each action after the one before it worked. Gives `commit` (empty when
/// there was nothing to commit), `branch`, `pr_url`, and `error` when an action failed.
pub fn run(work: &Work, place: Place, gh: &str, stop: &Stop) -> BTreeMap<String, String> {
    let mut gives = given("", place.branch, "", "");
    if let Err(why) = act(work, place, gh, stop, &mut gives) {
        gives.insert(GIT_GIVES[3].to_owned(), why);
    }
    gives
}

/// What a Git node gives when it could not run at all.
pub fn could_not_run(why: &str) -> BTreeMap<String, String> {
    given("", "", "", why)
}

fn given(commit: &str, branch: &str, pr_url: &str, error: &str) -> BTreeMap<String, String> {
    [commit, branch, pr_url, error]
        .iter()
        .zip(GIT_GIVES)
        .map(|(value, name)| (name.to_owned(), (*value).to_owned()))
        .collect()
}

fn act(
    work: &Work,
    place: Place,
    gh: &str,
    stop: &Stop,
    gives: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let git = |args: &[&str]| run_git(place.worktree, args, stop);
    if let Some(message) = &work.message {
        git(&["add", "-A"])?;
        let staged = output(
            git_command(place.worktree, &["diff", "--cached", "--quiet"]),
            stop,
        )
        .map_err(|error| could_not_start("git", &error))?;
        // 0: nothing changed since the last commit, 1: something did.
        match staged.status.code() {
            Some(0) => {}
            Some(1) => {
                git(&["commit", "-q", "-m", message])?;
                let head = git(&["rev-parse", "HEAD"])?;
                gives.insert(GIT_GIVES[0].to_owned(), head.trim().to_owned());
            }
            _ => return Err(failure("git diff --cached", &staged)),
        }
    }
    if work.push || work.pull_request.is_some() {
        git(&[
            "push",
            "-q",
            "origin",
            &format!("refs/heads/{0}:refs/heads/{0}", place.branch),
        ])?;
    }
    if let Some((title, body)) = &work.pull_request {
        let url = open_pull_request(gh, place, title, body, stop)?;
        gives.insert(GIT_GIVES[2].to_owned(), url);
    }
    Ok(())
}

/// Opens the pull request of the run's branch, to the branch the project is on (to the
/// repository's default branch when it is on none); one already open for it is given as it is.
fn open_pull_request(
    gh: &str,
    place: Place,
    title: &str,
    body: &str,
    stop: &Stop,
) -> Result<String, String> {
    let base = output(
        git_command(place.project, &["symbolic-ref", "-q", "--short", "HEAD"]),
        stop,
    )
    .ok()
    .filter(|output| output.status.success())
    .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    .filter(|base| !base.is_empty() && base != place.branch);
    // Console: hidden by `quiet`.
    let mut command = Command::new(gh);
    command.args([
        "pr",
        "create",
        "--head",
        place.branch,
        "--title",
        title,
        "--body",
        body,
    ]);
    if let Some(base) = &base {
        command.args(["--base", base]);
    }
    command
        .current_dir(place.worktree)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1");
    quiet(&mut command);
    let output = output(command, stop).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!(
            "gh is not installed: install GitHub CLI and sign in with « gh auth login » to open pull requests ({gh} not found)."
        ),
        _ => could_not_start(gh, &error),
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        if let Some(url) = last_url(&stdout) {
            return Ok(url);
        }
    } else if stderr.contains("already exists")
        && let Some(url) = last_url(&stderr)
    {
        return Ok(url);
    }
    Err(format!(
        "gh pr create failed in {}: {}",
        place.worktree.display(),
        last_lines(&format!("{stdout}\n{stderr}"))
    ))
}

fn last_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .rev()
        .find(|word| word.starts_with("https://") || word.starts_with("http://"))
        .map(str::to_owned)
}

fn run_git(dir: &Path, args: &[&str], stop: &Stop) -> Result<String, String> {
    let output = output(git_command(dir, args), stop).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "git is not installed: install git.".to_owned(),
        _ => could_not_start("git", &error),
    })?;
    if !output.status.success() {
        return Err(failure(&format!("git {}", args.join(" ")), &output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `git args` in `dir`, that never asks for a password: no terminal, and no program that would
/// ask for one in a window. Credential helpers that answer alone still answer.
fn git_command(dir: &Path, args: &[&str]) -> Command {
    // Console: hidden by `quiet`.
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.askPass="])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env_remove("SSH_ASKPASS")
        .env("GCM_INTERACTIVE", "never");
    quiet(&mut command);
    command
}

fn quiet(command: &mut Command) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(command);
}

/// Runs `command` to its end; a stop of the run kills it.
fn output(mut command: Command, stop: &Stop) -> io::Result<Output> {
    let (child, _watched) = stop.spawn(&mut command)?;
    child.wait_with_output()
}

fn could_not_start(program: &str, error: &io::Error) -> String {
    format!("{program} could not start: {error}")
}

fn failure(what: &str, output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    format!(
        "{what} failed: {}",
        last_lines(&format!("{stdout}\n{stderr}"))
    )
}

/// The last lines of what a program said: where it says why it stopped.
fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(6)..].join(" / ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// Git for setting up the test repositories.
    pub(crate) fn setup(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    pub(crate) struct Repo {
        pub(crate) root: PathBuf,
        pub(crate) project: PathBuf,
        pub(crate) worktree: PathBuf,
        pub(crate) remote: PathBuf,
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// A project on main with one commit, its bare origin, and a run's worktree on flow/run.
    /// The repository's own configuration keeps the user's identity, signing and hooks out.
    pub(crate) fn repo(name: &str) -> Repo {
        let root =
            std::env::temp_dir().join(format!("kindric-flows-git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("project");
        let remote = root.join("origin.git");
        fs::create_dir_all(&project).expect("dir");
        setup(&root, &["init", "-q", "--bare", "origin.git"]);
        setup(&project, &["init", "-q", "-b", "main"]);
        let hooks = root.join("no-hooks");
        fs::create_dir_all(&hooks).expect("dir");
        for (key, value) in [
            ("user.name", "test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", hooks.to_str().expect("utf-8")),
        ] {
            setup(&project, &["config", key, value]);
        }
        setup(
            &project,
            &["remote", "add", "origin", remote.to_str().expect("utf-8")],
        );
        fs::write(project.join("a.txt"), "one\n").expect("write");
        setup(&project, &["add", "-A"]);
        setup(&project, &["commit", "-q", "-m", "first"]);
        let worktree = root.join("run");
        setup(
            &project,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "flow/run",
                worktree.to_str().expect("utf-8"),
            ],
        );
        Repo {
            root,
            project,
            worktree,
            remote,
        }
    }

    fn place(repo: &Repo) -> Place<'_> {
        Place {
            worktree: &repo.worktree,
            branch: "flow/run",
            project: &repo.project,
        }
    }

    fn work(message: Option<&str>, push: bool) -> Work {
        Work {
            message: message.map(str::to_owned),
            push,
            pull_request: None,
        }
    }

    #[test]
    fn what_the_run_changed_is_committed_on_its_branch_and_pushed() {
        let repo = repo("commit");
        fs::write(repo.worktree.join("a.txt"), "two\n").expect("write");
        fs::write(repo.worktree.join("new.txt"), "new\n").expect("write");
        let gives = run(
            &work(Some("Fix it"), true),
            place(&repo),
            "kindric-no-such-gh",
            &Stop::default(),
        );
        assert_eq!(gives["error"], "", "{gives:?}");
        assert_eq!(gives["branch"], "flow/run");
        assert_eq!(
            gives["commit"],
            setup(&repo.worktree, &["rev-parse", "HEAD"])
        );
        assert_eq!(
            setup(&repo.worktree, &["log", "-1", "--format=%s"]),
            "Fix it"
        );
        assert_eq!(setup(&repo.worktree, &["status", "--porcelain"]), "");
        assert_eq!(
            setup(&repo.remote, &["rev-parse", "flow/run"]),
            gives["commit"]
        );
        // The project's own checkout is left as it was.
        assert_eq!(setup(&repo.project, &["log", "-1", "--format=%s"]), "first");
    }

    #[test]
    fn nothing_changed_makes_no_commit() {
        let repo = repo("nothing");
        let before = setup(&repo.worktree, &["rev-parse", "HEAD"]);
        let gives = run(
            &work(Some("Fix it"), false),
            place(&repo),
            "gh",
            &Stop::default(),
        );
        assert_eq!(
            (gives["commit"].as_str(), gives["error"].as_str()),
            ("", "")
        );
        assert_eq!(setup(&repo.worktree, &["rev-parse", "HEAD"]), before);
    }

    #[test]
    fn a_push_that_fails_says_why_and_nothing_after_it_runs() {
        let repo = repo("push");
        setup(
            &repo.project,
            &[
                "remote",
                "set-url",
                "origin",
                repo.root.join("gone.git").to_str().expect("utf-8"),
            ],
        );
        fs::write(repo.worktree.join("a.txt"), "two\n").expect("write");
        let mut asked = work(Some("Fix it"), true);
        asked.pull_request = Some(("Title".into(), "Body".into()));
        let gives = run(&asked, place(&repo), "kindric-no-such-gh", &Stop::default());
        assert!(
            !gives["commit"].is_empty(),
            "the commit before it stays: {gives:?}"
        );
        assert!(gives["error"].starts_with("git push"), "{gives:?}");
        assert_eq!(gives["pr_url"], "");
    }

    #[test]
    fn a_missing_gh_is_said_with_what_to_do() {
        let repo = repo("no-gh");
        let asked = Work {
            message: None,
            push: false,
            pull_request: Some(("Title".into(), "Body".into())),
        };
        let gives = run(&asked, place(&repo), "kindric-no-such-gh", &Stop::default());
        assert!(gives["error"].contains("gh auth login"), "{gives:?}");
        // The pull request pushed the branch first.
        assert_eq!(
            setup(&repo.remote, &["rev-parse", "flow/run"]),
            setup(&repo.worktree, &["rev-parse", "HEAD"])
        );
    }

    /// A gh that writes its arguments next to itself, then answers with `answer` on stdout or,
    /// failing, on stderr.
    #[cfg(unix)]
    fn fake_gh(repo: &Repo, answer: &str, fails: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = repo.root.join("gh");
        let args = repo.root.join("gh-args");
        let script = if fails {
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho '{answer}' >&2\nexit 1\n",
                args.display()
            )
        } else {
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho '{answer}'\n",
                args.display()
            )
        };
        fs::write(&path, script).expect("write");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    #[cfg(unix)]
    #[test]
    fn the_pull_request_goes_from_the_run_s_branch_to_the_project_s() {
        let repo = repo("pr");
        let gh = fake_gh(&repo, "https://github.com/me/app/pull/12", false);
        let asked = Work {
            message: None,
            push: false,
            pull_request: Some(("Fix the login".into(), "It works now.".into())),
        };
        let gives = run(
            &asked,
            place(&repo),
            gh.to_str().expect("utf-8"),
            &Stop::default(),
        );
        assert_eq!(gives["error"], "", "{gives:?}");
        assert_eq!(gives["pr_url"], "https://github.com/me/app/pull/12");
        let args = fs::read_to_string(repo.root.join("gh-args")).expect("args");
        assert_eq!(
            args.lines().collect::<Vec<_>>(),
            [
                "pr",
                "create",
                "--head",
                "flow/run",
                "--title",
                "Fix the login",
                "--body",
                "It works now.",
                "--base",
                "main"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_pull_request_already_open_for_the_branch_is_given() {
        let repo = repo("pr-again");
        let gh = fake_gh(
            &repo,
            "a pull request for branch \"flow/run\" into branch \"main\" already exists:\nhttps://github.com/me/app/pull/12",
            true,
        );
        let asked = Work {
            message: None,
            push: false,
            pull_request: Some(("T".into(), String::new())),
        };
        let gives = run(
            &asked,
            place(&repo),
            gh.to_str().expect("utf-8"),
            &Stop::default(),
        );
        assert_eq!(
            (gives["pr_url"].as_str(), gives["error"].as_str()),
            ("https://github.com/me/app/pull/12", "")
        );
    }
}
