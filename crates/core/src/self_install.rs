//! Installing kindric again from the copy it was built from (decisions 691, 721): its three
//! programs built by cargo into a folder of their own, then put in place of the installed ones
//! only once all three are built. Then the window starts again on the new program, which waits
//! for the old one to be gone: it holds the locks of the sessions it shows until it ends.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use crate::git::hide_console;

/// The crate folder and the program of each, in the order they are built: kindric-desktop refuses
/// a kindric-accounts older than it needs, so that one comes first.
pub const PROGRAMS: [(&str, &str); 3] = [("accounts", "kindric-accounts"), ("tui", "kindric"), ("desktop", "kindric-desktop")];

/// How many lines of cargo's errors are kept: the end, where the error is.
const ERROR_LINES: usize = 15;

/// The cargo to build with: the one on PATH, else in `$CARGO_HOME/bin`, else in `~/.cargo/bin`,
/// where rustup puts it (an application started from the desktop may not have it on its PATH).
pub fn cargo_program() -> Result<PathBuf, String> {
    let name = format!("cargo{}", std::env::consts::EXE_SUFFIX);
    let mut places: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    places.extend(std::env::var_os("CARGO_HOME").map(|home| PathBuf::from(home).join("bin")));
    places.extend(std::env::home_dir().map(|home| home.join(".cargo").join("bin")));
    places
        .into_iter()
        .map(|dir| dir.join(&name))
        .find(|program| program.is_file())
        .ok_or_else(|| "cargo not found: install Rust (rustup.rs) to update kindric from its copy".to_string())
}

/// Builds the three programs of `copy` into `root/bin`, in order, with the copy's own target
/// folder so that what was built before is used again. `step(index, program)` is told before
/// each. Stops at the first that fails, with the end of cargo's errors.
pub fn build(cargo: &Path, copy: &Path, root: &Path, mut step: impl FnMut(usize, &str)) -> Result<(), String> {
    for (index, (folder, program)) in PROGRAMS.into_iter().enumerate() {
        step(index, program);
        let crate_dir = copy.join("crates").join(folder);
        if folder == "desktop" {
            // The page is built into the program, and tauri does not see a file added to it.
            touch(&crate_dir.join("src").join("main.rs"))?;
        }
        let mut command = Command::new(cargo);
        command
            .args(["install", "--locked", "--force", "--path"])
            .arg(&crate_dir)
            .arg("--root")
            .arg(root)
            .arg("--target-dir")
            .arg(copy.join("target"))
            .stdin(Stdio::null());
        hide_console(&mut command);
        let output = command.output().map_err(|error| format!("{} could not be run: {error}", cargo.display()))?;
        if !output.status.success() {
            return Err(format!("building {program} failed, nothing was replaced:\n{}", last_lines(&String::from_utf8_lossy(&output.stderr))));
        }
    }
    Ok(())
}

fn touch(file: &Path) -> Result<(), String> {
    fs::File::options()
        .write(true)
        .open(file)
        .and_then(|opened| opened.set_modified(SystemTime::now()))
        .map_err(|error| format!("cannot touch {}: {error}", file.display()))
}

fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(ERROR_LINES)..].join("\n")
}

/// Puts the programs built in `built` in place of those in `bin`. Each is copied beside its
/// target first, then renamed over it: a session that starts `kindric` meanwhile gets the old
/// program or the new one, never half of one. All three must be there before any is replaced.
pub fn put_in_place(built: &Path, bin: &Path) -> Result<(), String> {
    let names: Vec<String> = PROGRAMS.iter().map(|(_, program)| format!("{program}{}", std::env::consts::EXE_SUFFIX)).collect();
    if let Some(missing) = names.iter().find(|name| !built.join(name).is_file()) {
        return Err(format!("{missing} was not built in {}: nothing was replaced", built.display()));
    }
    for name in &names {
        let target = bin.join(name);
        let next = bin.join(format!(".{name}.new"));
        fs::copy(built.join(name), &next)
            .and_then(|_| move_aside(&target))
            .and_then(|()| fs::rename(&next, &target))
            .map_err(|error| format!("cannot put {name} in {}: {error}", bin.display()))?;
    }
    Ok(())
}

/// Windows does not let a running program be replaced, but lets it be renamed.
#[cfg(windows)]
fn move_aside(target: &Path) -> io::Result<()> {
    if !target.exists() {
        return Ok(());
    }
    let old = target.with_extension("old.exe");
    match fs::remove_file(&old) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {},
    }
    fs::rename(target, old)
}

#[cfg(not(windows))]
fn move_aside(_target: &Path) -> io::Result<()> {
    Ok(())
}

/// How often the new window tries the lock the old one holds.
const RESTART_POLL: Duration = Duration::from_millis(100);

fn open_lock(file: &Path) -> Result<File, String> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("cannot create {}: {error}", folder.display()))?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file)
        .map_err(|error| format!("cannot open {}: {error}", file.display()))
}

/// Taken by the old window just before it starts the new one; the system lets it go when the old
/// window ends, even by a crash.
pub fn hold_restart(file: &Path) -> Result<File, String> {
    let lock = open_lock(file)?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err("kindric is already starting again".to_string()),
        Err(TryLockError::Error(error)) => Err(format!("cannot lock {}: {error}", file.display())),
    }
}

/// The new window waits for the old one to be gone, at most `limit`: an old window that does not
/// end does not keep the new one from starting. Returns whether the old one was seen gone.
pub fn wait_restart(file: &Path, limit: Duration) -> bool {
    let Ok(lock) = open_lock(file) else {
        return false;
    };
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return true,
            Err(TryLockError::WouldBlock) if start.elapsed() < limit => std::thread::sleep(RESTART_POLL),
            Err(_) => return false,
        }
    }
}

/// The programs Windows kept aside when they were replaced (`put_in_place`), gone once the
/// window has started again: nothing runs them any more.
#[cfg(windows)]
pub fn remove_old(bin: &Path) {
    for (_, program) in PROGRAMS {
        let _ = fs::remove_file(bin.join(format!("{program}.old.exe")));
    }
}

#[cfg(not(windows))]
pub fn remove_old(_bin: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kindric-self-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn exe(program: &str) -> String {
        format!("{program}{}", std::env::consts::EXE_SUFFIX)
    }

    #[test]
    fn the_three_programs_replace_the_installed_ones() {
        let dir = folder("replace");
        let (built, bin) = (dir.join("built"), dir.join("bin"));
        fs::create_dir_all(&built).unwrap();
        fs::create_dir_all(&bin).unwrap();
        for (_, program) in PROGRAMS {
            fs::write(built.join(exe(program)), format!("new {program}")).unwrap();
            fs::write(bin.join(exe(program)), "old").unwrap();
        }
        put_in_place(&built, &bin).unwrap();
        for (_, program) in PROGRAMS {
            assert_eq!(fs::read_to_string(bin.join(exe(program))).unwrap(), format!("new {program}"));
        }
        let left: Vec<String> = fs::read_dir(&bin).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(left.iter().all(|name| !name.ends_with(".new")), "{left:?}");
    }

    #[test]
    fn nothing_is_replaced_when_one_is_missing() {
        let dir = folder("missing");
        let (built, bin) = (dir.join("built"), dir.join("bin"));
        fs::create_dir_all(&built).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(built.join(exe("kindric-accounts")), "new").unwrap();
        fs::write(bin.join(exe("kindric-accounts")), "old").unwrap();
        let error = put_in_place(&built, &bin).unwrap_err();
        assert!(error.contains(&exe("kindric")) && error.contains("nothing was replaced"), "{error}");
        assert_eq!(fs::read_to_string(bin.join(exe("kindric-accounts"))).unwrap(), "old");
    }

    #[test]
    fn the_new_window_waits_for_the_old_one_to_be_gone() {
        let file = folder("restart-wait").join("restart.lock");
        let held = hold_restart(&file).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let start = Instant::now();
        assert!(wait_restart(&file, Duration::from_secs(5)));
        let waited = start.elapsed();
        release.join().unwrap();
        assert!(waited >= Duration::from_millis(300) && waited < Duration::from_secs(2), "{waited:?}");
    }

    #[test]
    fn nobody_holding_the_lock_is_no_wait() {
        let file = folder("restart-free").join("restart.lock");
        let start = Instant::now();
        assert!(wait_restart(&file, Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_millis(300));
    }

    #[test]
    fn an_old_window_that_stays_does_not_keep_the_new_one_waiting() {
        let file = folder("restart-stuck").join("restart.lock");
        let _held = hold_restart(&file).unwrap();
        let start = Instant::now();
        assert!(!wait_restart(&file, Duration::from_millis(400)));
        let waited = start.elapsed();
        assert!(waited >= Duration::from_millis(400) && waited < Duration::from_secs(2), "{waited:?}");
        assert!(hold_restart(&file).unwrap_err().contains("already starting again"));
    }

    #[test]
    fn the_end_of_cargo_s_errors_is_kept() {
        let text: String = (1..=40).map(|line| format!("line {line}\n")).collect();
        let kept = last_lines(&text);
        assert!(kept.starts_with("line 26\n") && kept.ends_with("line 40"), "{kept}");
    }

    /// A fake cargo that writes its arguments down, and fails for one crate when told to.
    #[cfg(unix)]
    fn fake_cargo(dir: &Path, failing: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let cargo = dir.join("cargo");
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> '{log}'\ncase \"$5\" in */{failing}) echo 'error[E0425]: cannot find value' >&2; exit 101;; esac\nexit 0\n",
            log = dir.join("log").display()
        );
        fs::write(&cargo, script).unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
        cargo
    }

    #[cfg(unix)]
    fn a_copy(dir: &Path) -> PathBuf {
        let copy = dir.join("copy");
        fs::create_dir_all(copy.join("crates/desktop/src")).unwrap();
        fs::write(copy.join("crates/desktop/src/main.rs"), "fn main() {}\n").unwrap();
        copy
    }

    #[cfg(unix)]
    #[test]
    fn the_programs_are_built_in_order_with_the_copy_s_target() {
        let dir = folder("order");
        let copy = a_copy(&dir);
        let cargo = fake_cargo(&dir, "none");
        let mut told = Vec::new();
        build(&cargo, &copy, &dir.join("root"), |index, program| told.push((index, program.to_string()))).unwrap();
        assert_eq!(told, vec![(0, "kindric-accounts".to_string()), (1, "kindric".to_string()), (2, "kindric-desktop".to_string())]);
        let log = fs::read_to_string(dir.join("log")).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            format!(
                "install --locked --force --path {} --root {} --target-dir {}",
                copy.join("crates/accounts").display(),
                dir.join("root").display(),
                copy.join("target").display()
            )
        );
        assert!(lines[1].contains("crates/tui") && lines[2].contains("crates/desktop"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_build_stops_there_with_cargo_s_error() {
        let dir = folder("fail");
        let copy = a_copy(&dir);
        let cargo = fake_cargo(&dir, "tui");
        let error = build(&cargo, &copy, &dir.join("root"), |_, _| {}).unwrap_err();
        assert!(error.contains("building kindric failed") && error.contains("E0425"), "{error}");
        assert_eq!(fs::read_to_string(dir.join("log")).unwrap().lines().count(), 2);
    }
}
