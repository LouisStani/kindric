//! Stopping a run: the processes its steps started are killed, with all they started in turn.

use std::io;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Shared by the steps of a run and the service. Once asked, the processes the steps started are
/// killed with theirs, and those they would start after do not start.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    asked: bool,
    /// The processes going, each the first of its group (Unix) or of its tree (Windows).
    pids: Vec<u32>,
}

impl Stop {
    /// Kills what the steps started, and keeps them from starting more.
    pub fn ask(&self) {
        let mut state = self.state();
        state.asked = true;
        for pid in &state.pids {
            kill_tree(*pid);
        }
    }

    pub fn is_asked(&self) -> bool {
        self.state().asked
    }

    /// Starts `command`, to be killed with all it starts when the run is stopped until the
    /// [`Watched`] given with it is dropped: drop it once the process is waited for.
    pub(crate) fn spawn(&self, command: &mut Command) -> io::Result<(Child, Watched<'_>)> {
        own_group(command);
        // Under the lock: no process starts unseen between the stop and its kills.
        let mut state = self.state();
        if state.asked {
            return Err(io::Error::other("the run was stopped"));
        }
        let child = command.spawn()?;
        let pid = child.id();
        state.pids.push(pid);
        Ok((child, Watched { pid, stop: self }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The same stop, shared.
impl PartialEq for Stop {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Stop {}

/// A process started by [`Stop::spawn`], that a stop kills until this is dropped.
pub(crate) struct Watched<'a> {
    pid: u32,
    stop: &'a Stop,
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.stop.state().pids.retain(|pid| *pid != self.pid);
    }
}

/// A process group of its own, that a stop kills whole: the agent's tools and servers with it.
#[cfg(unix)]
pub(crate) fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
pub(crate) fn own_group(_command: &mut Command) {}

#[cfg(unix)]
fn kill_tree(pid: u32) {
    let Ok(group) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: kill takes no pointer; a negative pid names the process group the child leads.
    // A group already gone gives ESRCH, which changes nothing.
    unsafe {
        libc::kill(-group, libc::SIGKILL);
    }
}

#[cfg(windows)]
fn kill_tree(pid: u32) {
    let mut command = Command::new("taskkill");
    command
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::exec::hide_console(&mut command);
    // A tree already gone makes taskkill fail, which changes nothing.
    let _ = command.status();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[test]
    fn a_stop_kills_the_process_and_all_it_started_and_starts_nothing_more() {
        let stop = Stop::default();
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 30 & echo $!; wait"])
            .stdout(Stdio::piped());
        let (mut child, watched) = stop.spawn(&mut command).expect("sh starts");
        let mut line = String::new();
        let stdout = child.stdout.take().expect("stdout");
        BufReader::new(stdout).read_line(&mut line).expect("pid");
        let sleep: i32 = line.trim().parse().expect("a pid");
        assert!(alive(sleep));
        stop.ask();
        let status = child.wait().expect("sh ends");
        assert!(!status.success());
        drop(watched);
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(sleep) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(sleep), "what the process started is killed too");
        assert!(stop.is_asked());
        assert!(stop.spawn(&mut Command::new("true")).is_err());
    }

    #[test]
    fn a_process_that_ended_is_no_longer_killed() {
        let stop = Stop::default();
        let (mut child, watched) = stop.spawn(&mut Command::new("true")).expect("starts");
        child.wait().expect("ends");
        drop(watched);
        assert!(stop.state().pids.is_empty());
    }
}
