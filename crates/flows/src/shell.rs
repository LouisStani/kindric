//! The shell of an agent that has no sandbox of its own (OpenCode): `kindric flow-shell -c
//! <command>` runs the command in a sandbox where only the run's folder can be written, with
//! the network open and a `/tmp` of its own. bubblewrap under Linux, sandbox-exec under macOS;
//! elsewhere, or when the sandbox cannot be had, no command runs at all.
//!
//! The agent is given the script [`ENVELOPE`] as its shell: it calls `kindric flow-shell`, since
//! OpenCode takes a program's path alone and falls back to its own shell, without a word, on a
//! path that is not there.

use std::ffi::OsString;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use crate::agent::FOLDER_VARIABLE;

/// The name of the script given to the agent as its shell.
pub const ENVELOPE: &str = "flow-shell";

/// The code of a command that did not run: the shell could not be sandboxed.
const NOT_RUN: u8 = 126;

/// Writes in `dir` (a folder of kindric's) the script that starts `kindric flow-shell` with
/// the shell's arguments, and returns its path.
#[cfg(unix)]
pub fn write_envelope(dir: &Path, kindric: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(ENVELOPE);
    let quoted = kindric.to_string_lossy().replace('\'', r"'\''");
    let script = format!("#!/bin/sh\nexec '{quoted}' flow-shell \"$@\"\n");
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&path, script)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
    };
    write().map_err(|error| {
        format!(
            "cannot write the sandboxed shell of workflow agents at {}: {error}",
            path.display()
        )
    })?;
    Ok(path)
}

/// `kindric flow-shell <args>`: runs the shell with `args` in the sandbox of the run named by
/// [`FOLDER_VARIABLE`], and ends with its code.
pub fn run(args: &[String]) -> ExitCode {
    let command = std::env::var_os(FOLDER_VARIABLE)
        .ok_or_else(|| {
            format!(
                "kindric flow-shell runs only for a workflow's agent: {FOLDER_VARIABLE} is not set."
            )
        })
        .and_then(|writable| {
            let here = std::env::current_dir()
                .map_err(|error| format!("kindric flow-shell has no current folder: {error}"))?;
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            sandboxed(Path::new(&writable), &here, &args)
        });
    let mut command = match command {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(NOT_RUN);
        }
    };
    match command.status() {
        Ok(status) => ExitCode::from(code(status)),
        Err(error) => {
            eprintln!(
                "The sandbox of this workflow run could not start ({}): {error}",
                command.get_program().to_string_lossy()
            );
            ExitCode::from(NOT_RUN)
        }
    }
}

/// The exit code of the shell, as a shell gives it: 128 and the signal when one killed it.
fn code(status: std::process::ExitStatus) -> u8 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return u8::try_from(128 + signal).unwrap_or(u8::MAX);
        }
    }
    status
        .code()
        .map_or(1, |code| u8::try_from(code).unwrap_or(1))
}

/// The shell the command runs in: bash if there is one.
#[cfg(unix)]
fn shell() -> &'static str {
    ["/bin/bash", "/usr/bin/bash"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .unwrap_or("/bin/sh")
}

/// The run's folder as the system names it, links resolved, since the sandbox goes by it.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn real(writable: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(writable).map_err(|error| {
        format!(
            "The folder of this workflow run, {}, cannot be reached: {error}",
            writable.display()
        )
    })
}

/// The shell with `args`, in `here`, writing only in `writable`.
#[cfg(target_os = "linux")]
pub fn sandboxed(writable: &Path, here: &Path, args: &[OsString]) -> Result<Command, String> {
    let writable = real(writable)?;
    let bwrap = ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or("Commands of a workflow's agent run in bubblewrap, which is not installed: install the bubblewrap package.")?;
    // Console: Linux only.
    let mut command = Command::new(bwrap);
    command
        .args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"])
        .args(["--tmpfs", "/tmp", "--die-with-parent"])
        .arg("--bind")
        .arg(&writable)
        .arg(&writable)
        .arg("--chdir")
        .arg(here)
        .arg("--")
        .arg(shell())
        .args(args);
    Ok(command)
}

/// The shell with `args`, in `here`, writing only in `writable`: not tried on a Mac yet.
#[cfg(target_os = "macos")]
pub fn sandboxed(writable: &Path, here: &Path, args: &[OsString]) -> Result<Command, String> {
    const PROFILE: &str = r#"(version 1)
(allow default)
(deny file-write*)
(allow file-write*
  (subpath (param "WRITABLE"))
  (literal "/dev/null") (literal "/dev/tty") (literal "/dev/dtracehelper")
  (regex #"^/dev/fd/"))"#;
    let writable = real(writable)?;
    // Console: macOS only.
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command
        .arg("-D")
        .arg(format!("WRITABLE={}", writable.to_string_lossy()))
        .args(["-p", PROFILE, shell()])
        .args(args)
        .current_dir(here);
    Ok(command)
}

/// No sandbox here: no command runs.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn sandboxed(_writable: &Path, _here: &Path, _args: &[OsString]) -> Result<Command, String> {
    Err("Commands of a workflow's agent need a sandbox, which kindric has only under Linux and macOS.".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_envelope_starts_kindric_with_the_shells_arguments() {
        let dir =
            std::env::temp_dir().join(format!("kindric-flows-envelope-{}", std::process::id()));
        let path = write_envelope(&dir, Path::new("/opt/it's kindric")).unwrap();
        assert_eq!(path, dir.join(ENVELOPE));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "#!/bin/sh\nexec '/opt/it'\\''s kindric' flow-shell \"$@\"\n"
        );
        // Run with a stand-in for kindric: the arguments come through whole.
        let echo = dir.join("echo args");
        std::fs::write(&echo, "#!/bin/sh\nprintf '%s|' \"$@\"\n").unwrap();
        let path = write_envelope(&dir, &echo).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&echo, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = Command::new(&path)
            .args(["-c", "echo 'a b' \"$x\""])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "flow-shell|-c|echo 'a b' \"$x\"|"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_folder_that_is_not_there_runs_nothing() {
        let missing = std::env::temp_dir().join("kindric-flows-no-such-run");
        let error = sandboxed(&missing, &missing, &[]).unwrap_err();
        assert!(error.contains("kindric-flows-no-such-run"), "{error}");
    }

    /// Runs commands in bubblewrap: `cargo test -p kindric-flows -- --ignored`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs bubblewrap and user namespaces"]
    fn the_sandbox_writes_only_in_the_run() {
        let root =
            std::env::temp_dir().join(format!("kindric-flows-sandbox-{}", std::process::id()));
        let run = root.join("run");
        let here = run.join("sub");
        std::fs::create_dir_all(&here).unwrap();
        let outside = root.join("outside.txt");
        let script = format!(
            "echo in > ../top.txt; echo out > '{}'; echo t > /tmp/kindric-flows-t && exit 7",
            outside.display()
        );
        let status = sandboxed(&run, &here, &["-c".into(), script.into()])
            .unwrap()
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(7));
        assert!(run.join("top.txt").is_file());
        assert!(!outside.exists());
        assert!(!Path::new("/tmp/kindric-flows-t").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
