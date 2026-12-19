//! The user's own shell, for the terminal of a session.

use std::path::{Path, PathBuf};

use crate::attach::{AttachCommand, colours};

/// The shell the user works in, started in `directory`.
pub fn command(directory: &Path) -> Result<AttachCommand, String> {
    if !directory.is_dir() {
        return Err(format!("{} is gone: a terminal cannot start there", directory.display()));
    }
    let (program, args) = if cfg!(windows) { windows_shell() } else { unix_shell(std::env::var("SHELL").ok()) };
    Ok(AttachCommand { program, args, env: colours(), env_remove: Vec::new(), directory: Some(PathBuf::from(directory)) })
}

/// `shell` is what `SHELL` holds. macOS gives an app started from the Finder a bare `PATH`: the
/// shell starts there as a login shell, as in the system's own terminal.
fn unix_shell(shell: Option<String>) -> (String, Vec<String>) {
    let usual = if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/sh" };
    let program = shell.filter(|shell| !shell.trim().is_empty()).unwrap_or_else(|| usual.to_string());
    let args = if cfg!(target_os = "macos") { vec!["-l".to_string()] } else { Vec::new() };
    (program, args)
}

/// Windows keeps no choice of a shell; PowerShell comes with every supported version.
fn windows_shell() -> (String, Vec<String>) {
    ("powershell.exe".to_string(), vec!["-NoLogo".to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_starts_in_the_folder_given_with_colours() {
        let directory = std::env::temp_dir();
        let command = command(&directory).unwrap();
        assert_eq!(command.directory, Some(directory));
        assert!(command.env.iter().any(|(name, value)| name == "TERM" && value == "xterm-256color"));
        assert!(!command.program.is_empty());
    }

    #[test]
    fn a_folder_that_is_gone_is_told() {
        let gone = std::env::temp_dir().join(format!("kindric-shell-gone-{}", std::process::id()));
        let error = command(&gone).err().unwrap();
        assert!(error.contains("is gone"), "{error}");
    }

    #[test]
    fn the_shell_of_the_user_comes_first_and_an_empty_one_does_not_count() {
        assert_eq!(unix_shell(Some("/usr/bin/fish".into())).0, "/usr/bin/fish");
        assert!(unix_shell(Some(String::new())).0.starts_with("/bin/"));
        assert!(unix_shell(None).0.starts_with("/bin/"));
    }
}
