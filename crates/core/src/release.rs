//! Updating a kindric installed from a release (decision 853): the newer releases are read from
//! GitHub, and the update runs the installer of the newest one, the same script the user ran to
//! install it. It replaces the programs (Windows lets a running one be renamed, not replaced),
//! checks the download against its SHA256SUMS and starts the workflows' service again.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use kindric_accounts::console::hide_console;
use serde_json::Value;

use crate::update::Change;

/// Where kindric is released.
pub const REPO: &str = "lystriq/kindric";

const TIMEOUT: Duration = Duration::from_secs(30);
const BODY_LIMIT: u64 = 4 * 1024 * 1024;
/// How many lines of the installer's errors are kept: the end, where the error is.
const ERROR_LINES: usize = 15;

/// The installer of this system, as the release's repository holds it.
#[cfg(windows)]
pub const INSTALLER: &str = "install.ps1";
#[cfg(not(windows))]
pub const INSTALLER: &str = "install.sh";

/// The releases newer than `current`, the newest first.
pub fn newer(current: &str) -> Result<Vec<Change>, String> {
    let body = get(&format!("https://api.github.com/repos/{REPO}/releases?per_page=100"), "the list of releases")?;
    newer_in(&body, current)
}

/// The releases of GitHub's answer `json` newer than `current`, the newest first. Pre-releases
/// and drafts are left out, as the installers leave them out of "latest".
pub fn newer_in(json: &str, current: &str) -> Result<Vec<Change>, String> {
    let current = version_of(current).ok_or_else(|| format!("{current} is not a version kindric knows"))?;
    let releases: Value = serde_json::from_str(json).map_err(|error| format!("GitHub sent something that is not JSON ({error}): try again later"))?;
    let releases = releases.as_array().ok_or("GitHub's list of releases is not a list: try again later")?;
    let mut found: Vec<((u64, u64, u64), Change)> = releases
        .iter()
        .filter(|release| !flag(release, "prerelease") && !flag(release, "draft"))
        .filter_map(|release| {
            let tag = release.get("tag_name")?.as_str()?;
            let version = version_of(tag).filter(|version| *version > current)?;
            let shown = tag.trim_start_matches('v');
            let name = release.get("name").and_then(Value::as_str).map(str::trim).unwrap_or_default();
            let title = if name.is_empty() || name == tag || name == shown { format!("kindric {shown}") } else { format!("kindric {shown}: {name}") };
            Some((version, Change { pull: None, title, version: Some(shown.to_string()) }))
        })
        .collect();
    found.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    Ok(found.into_iter().map(|(_, change)| change).collect())
}

fn flag(release: &Value, name: &str) -> bool {
    release.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// `v1.2.3` or `1.2.3`; a version with a suffix (`1.2.3-rc.1`) is a pre-release: none.
fn version_of(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().trim_start_matches('v').split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Downloads the installer of release `version` into `folder`, and returns where it is.
pub fn download_installer(version: &str, folder: &Path) -> Result<PathBuf, String> {
    let url = format!("https://raw.githubusercontent.com/{REPO}/v{version}/packaging/{INSTALLER}");
    let script = get(&url, &format!("the installer of kindric {version}"))?;
    fs::create_dir_all(folder).map_err(|error| format!("cannot create {}: {error}", folder.display()))?;
    let file = folder.join(INSTALLER);
    fs::write(&file, script).map_err(|error| format!("cannot write {}: {error}", file.display()))?;
    Ok(file)
}

fn get(url: &str, what: &str) -> Result<String, String> {
    let config = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).user_agent("kindric").build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent.get(url).call().map_err(|error| match error {
        ureq::Error::StatusCode(code) => format!("GitHub answered {code} for {what}: try again later"),
        other => format!("cannot reach GitHub for {what} ({other}): check the connection"),
    })?;
    response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT)
        .read_to_string()
        .map_err(|error| format!("cannot read {what} from GitHub ({error}): try again later"))
}

/// Runs the installer `script` for release `version`. `folder`: where the programs are, given to
/// it as `KINDRIC_INSTALL_DIR`; none on macOS, where kindric-desktop runs from its app and the
/// other programs are in the installer's own folder. On a failure, the end of what it said.
pub fn run_installer(script: &Path, version: &str, folder: Option<&Path>) -> Result<(), String> {
    let mut command = installer_command(script, version);
    if let Some(folder) = folder {
        command.env("KINDRIC_INSTALL_DIR", folder);
    }
    command.stdin(Stdio::null());
    hide_console(&mut command);
    let output = command.output().map_err(|error| format!("the installer could not be run: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = if output.stderr.iter().any(|byte| !byte.is_ascii_whitespace()) { &output.stderr } else { &output.stdout };
    Err(format!("the installer of kindric {version} failed:\n{}", last_lines(&String::from_utf8_lossy(said))))
}

#[cfg(windows)]
fn installer_command(script: &Path, version: &str) -> Command {
    // Console: hidden by run_installer, the only one to run it.
    let mut command = Command::new("powershell");
    // Bypass: a downloaded script is refused under the default policy of a Windows client.
    command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).args(["-Version", version]);
    command
}

#[cfg(not(windows))]
fn installer_command(script: &Path, version: &str) -> Command {
    // Console: hidden by run_installer, the only one to run it.
    let mut command = Command::new("sh");
    command.arg(script).args(["--version", version]);
    command
}

fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(ERROR_LINES)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, name: &str, prerelease: bool) -> String {
        format!(r#"{{"tag_name": "{tag}", "name": "{name}", "prerelease": {prerelease}, "draft": false}}"#)
    }

    #[test]
    fn only_newer_releases_are_listed_the_newest_first() {
        let json = format!(
            "[{}, {}, {}, {}, {}]",
            release("v1.1.0", "v1.1.0", false),
            release("v1.2.0", "Workflows everywhere", false),
            release("v1.1.1", "v1.1.1", false),
            release("v1.10.0", "", false),
            release("v1.1.2", "1.1.2", false),
        );
        let found = newer_in(&json, "1.1.1").unwrap();
        let titles: Vec<&str> = found.iter().map(|change| change.title.as_str()).collect();
        assert_eq!(titles, ["kindric 1.10.0", "kindric 1.2.0: Workflows everywhere", "kindric 1.1.2"]);
        assert_eq!(found[0].version.as_deref(), Some("1.10.0"));
        assert!(found.iter().all(|change| change.pull.is_none()));
    }

    #[test]
    fn pre_releases_and_drafts_are_left_out() {
        let draft = r#"{"tag_name": "v1.4.0", "name": "", "prerelease": false, "draft": true}"#;
        let json = format!("[{}, {}, {draft}]", release("v1.3.0-rc.1", "", false), release("v1.3.0", "", true));
        assert!(newer_in(&json, "1.1.1").unwrap().is_empty());
    }

    #[test]
    fn an_answer_that_is_not_a_list_is_an_error() {
        assert!(newer_in(r#"{"message": "API rate limit exceeded"}"#, "1.1.1").unwrap_err().contains("not a list"));
        assert!(newer_in("<html>", "1.1.1").unwrap_err().contains("not JSON"));
        assert!(newer_in("[]", "dev").unwrap_err().contains("dev"));
    }

    #[test]
    fn versions_are_read_with_or_without_v() {
        assert_eq!(version_of("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(version_of("10.0.1"), Some((10, 0, 1)));
        assert_eq!(version_of("1.2"), None);
        assert_eq!(version_of("1.2.3.4"), None);
        assert_eq!(version_of("1.2.3-rc.1"), None);
    }

    #[cfg(unix)]
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kindric-release-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A fake installer that writes down its arguments and the folder it was given.
    #[cfg(unix)]
    fn fake_installer(dir: &Path, end: &str) -> PathBuf {
        let script = dir.join("install.sh");
        let log = dir.join("log");
        fs::write(&script, format!("echo \"$@ in ${{KINDRIC_INSTALL_DIR:-none}}\" > '{}'\n{end}\n", log.display())).unwrap();
        script
    }

    #[cfg(unix)]
    #[test]
    fn the_installer_gets_the_version_and_the_programs_folder() {
        let dir = folder("run");
        let script = fake_installer(&dir, "exit 0");
        run_installer(&script, "1.2.0", Some(Path::new("/opt/kindric bin"))).unwrap();
        assert_eq!(fs::read_to_string(dir.join("log")).unwrap().trim_end(), "--version 1.2.0 in /opt/kindric bin");
        run_installer(&script, "1.2.0", None).unwrap();
        assert_eq!(fs::read_to_string(dir.join("log")).unwrap().trim_end(), "--version 1.2.0 in none");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_installer_says_its_error() {
        let dir = folder("fail");
        let script = fake_installer(&dir, "echo 'downloading'; echo 'kindric install: no release 9.9.9' >&2; exit 1");
        let error = run_installer(&script, "9.9.9", None).unwrap_err();
        assert!(error.contains("kindric 9.9.9 failed") && error.contains("no release 9.9.9") && !error.contains("downloading"), "{error}");
        let quiet = fake_installer(&dir, "echo 'kindric install: said on stdout'; exit 1");
        assert!(run_installer(&quiet, "9.9.9", None).unwrap_err().contains("said on stdout"));
    }
}
