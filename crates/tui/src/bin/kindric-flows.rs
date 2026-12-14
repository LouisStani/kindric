//! `kindric-flows`: runs `kindric flow-service` with no window, from the start at login on Windows,
//! where kindric is a console program and would open a terminal. What the service writes goes to
//! `<kindric's data>/flows/service.log`. A service that stops on an error starts again 10 seconds
//! later, as systemd and launchd do it on Linux and macOS. On Windows, when this program ends, or is
//! ended, the service and every program it started end with it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

/// How long it waits before it starts a service that stopped on an error.
const AGAIN: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    let log = match open_log() {
        Ok(log) => log,
        Err(error) => {
            eprintln!("kindric-flows: {error}");
            return ExitCode::FAILURE;
        },
    };
    match run(&log) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(&log, &error);
            ExitCode::FAILURE
        },
    }
}

/// Writes `line` into the log: nothing else would show it.
fn say(mut log: &File, line: &str) {
    let _ = writeln!(log, "kindric-flows: {line}");
}

/// `<kindric's data>/flows/service.log`, emptied: it holds what the service said since this start.
fn open_log() -> Result<File, String> {
    let data_dir = kindric_core::mailbox::data_dir().map_err(|error| error.to_string())?;
    let dir = data_dir.join("flows");
    fs::create_dir_all(&dir).map_err(|error| format!("cannot make {}: {error}", dir.display()))?;
    let path = dir.join("service.log");
    File::create(&path).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn run(log: &File) -> Result<(), String> {
    #[cfg(windows)]
    windows::end_with_this_program()?;
    let here = std::env::current_exe().map_err(|error| format!("cannot tell where kindric-flows is: {error}"))?;
    keep_running(&kindric_next_to(&here)?, log, AGAIN)
}

/// Runs the service until it ends well, starting it again `again` after each error.
fn keep_running(kindric: &Path, log: &File, again: Duration) -> Result<(), String> {
    loop {
        let mut command = service_command(kindric, log)?;
        let status = command
            .status()
            .map_err(|error| format!("cannot start {}: {error}", kindric.display()))?;
        if status.success() {
            return Ok(());
        }
        say(log, &format!("the service stopped ({status}): it starts again in {} seconds", again.as_secs()));
        thread::sleep(again);
    }
}

/// The kindric program in the folder of `program`, as the installers put them.
fn kindric_next_to(program: &Path) -> Result<PathBuf, String> {
    let name = format!("kindric{}", std::env::consts::EXE_SUFFIX);
    let kindric = program.with_file_name(name);
    if kindric.is_file() {
        Ok(kindric)
    } else {
        Err(format!("{} is missing: install kindric again", kindric.display()))
    }
}

fn service_command(kindric: &Path, log: &File) -> Result<Command, String> {
    let copy = || log.try_clone().map_err(|error| format!("cannot write the log of the service: {error}"));
    let mut command = Command::new(kindric);
    command.arg("flow-service").stdin(Stdio::null()).stdout(copy()?).stderr(copy()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::io;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Puts this program in a job that ends all its processes when its last handle closes: the one
    /// this program holds, until it ends. The programs it starts are in the job too.
    pub fn end_with_this_program() -> Result<(), String> {
        let failed = |what: &str| format!("cannot {what}: {}", io::Error::last_os_error());
        // SAFETY: plain calls with no pointer kept past them; `info` lives across the call that reads it.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(failed("make a job for the service"));
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(u32::MAX);
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast::<c_void>(),
                size,
            ) == 0
            {
                return Err(failed("set up the job of the service"));
            }
            if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
                return Err(failed("put kindric-flows in its job"));
            }
        }
        // The handle of the job is left open on purpose: Windows closes it when this program ends.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kindric_is_found_next_to_it() {
        let dir = std::env::temp_dir().join(format!("kindric-flows-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let name = format!("kindric{}", std::env::consts::EXE_SUFFIX);
        let missing = kindric_next_to(&dir.join("kindric-flows")).unwrap_err();
        assert!(missing.contains("install kindric again"), "{missing}");
        fs::write(dir.join(&name), "").unwrap();
        assert_eq!(kindric_next_to(&dir.join("kindric-flows")).unwrap(), dir.join(&name));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_service_writes_into_the_log_and_starts_again_after_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("kindric-flows-again-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // A kindric that fails the first time and ends well the second.
        let kindric = dir.join("kindric");
        let count = dir.join("count");
        fs::write(
            &kindric,
            format!(
                "#!/bin/sh\necho \"$1 $(cat {0} 2>/dev/null)\"\nif [ -e {0} ]; then exit 0; fi\necho once > {0}\nexit 3\n",
                count.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&kindric, fs::Permissions::from_mode(0o755)).unwrap();
        let log_path = dir.join("service.log");
        let log = File::create(&log_path).unwrap();
        keep_running(&kindric, &log, Duration::ZERO).unwrap();
        assert_eq!(
            fs::read_to_string(&log_path).unwrap(),
            "flow-service \nkindric-flows: the service stopped (exit status: 3): it starts again in 0 seconds\nflow-service once\n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
