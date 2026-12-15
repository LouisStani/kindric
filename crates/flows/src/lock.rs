//! The lock of the service, `<root>/service.lock`: the service holds it while it runs, so that a
//! second one stops at once, and the tools can tell whether a run they ask for will start.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// How many times the service tries the lock: a tool that looks whether the service runs holds it
/// for an instant.
const TRIES: u32 = 5;
const BETWEEN_TRIES: Duration = Duration::from_millis(100);

fn file(root: &Path) -> PathBuf {
    root.join("service.lock")
}

/// Holds the lock for as long as the returned file lives; fails when a service runs already.
pub fn hold(root: &Path) -> io::Result<File> {
    let path = file(root);
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| io::Error::other(format!("cannot open {}: {error}", path.display())))?;
    for attempt in 1..=TRIES {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if attempt < TRIES => thread::sleep(BETWEEN_TRIES),
            Err(TryLockError::WouldBlock) => break,
            Err(TryLockError::Error(error)) => {
                return Err(io::Error::other(format!(
                    "cannot lock {}: {error}",
                    path.display()
                )));
            }
        }
    }
    Err(io::Error::other(
        "the service of the workflows runs already: stop it before starting another",
    ))
}

/// Whether a service of `root` runs: one holds the lock. A lock that cannot be looked at counts as
/// held, so that no tool says the service is missing when it is not.
pub fn service_runs(root: &Path) -> bool {
    let file = match File::open(file(root)) {
        Ok(file) => file,
        Err(error) => return error.kind() != io::ErrorKind::NotFound,
    };
    match file.try_lock() {
        // Let go when the file closes.
        Ok(()) => false,
        Err(TryLockError::WouldBlock) | Err(TryLockError::Error(_)) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kindric-lock-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("folder");
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_service_is_seen_while_it_holds_the_lock_and_only_one_holds_it() {
        let folder = Folder::new("held");
        assert!(!service_runs(&folder.0), "no lock file yet");
        let held = hold(&folder.0).expect("held");
        assert!(service_runs(&folder.0));
        let second = hold(&folder.0).expect_err("a second service");
        assert_eq!(
            second.to_string(),
            "the service of the workflows runs already: stop it before starting another"
        );
        drop(held);
        // A child that another test starts at this moment holds a copy of the file until its exec
        // (seen on macOS): the lock goes when that copy closes.
        let gone = (0..50).any(|_| {
            let runs = service_runs(&folder.0);
            if runs {
                thread::sleep(Duration::from_millis(100));
            }
            !runs
        });
        assert!(gone, "the lock file stays, unheld");
        let again = hold(&folder.0).expect("held again");
        assert!(service_runs(&folder.0), "looking did not take the lock away");
        drop(again);
    }
}
