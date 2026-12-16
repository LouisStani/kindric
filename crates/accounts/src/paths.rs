//! Where kindric-accounts keeps its files. Unix paths are the ones of the 1.x Bash
//! script, so existing accounts work without any migration.

use std::path::{Path, PathBuf};

use crate::error::{Result, fail};

/// Names the folder of kindric's memory when it is not the default one.
pub const MEMORY_ROOT_VARIABLE: &str = "KINDRIC_MEMORY_DIR";

/// In kindric's data folder, the artifacts of each closed group: `closed-artifacts/<group>/`, the
/// one place of that folder its members may read.
pub const CLOSED_ARTIFACTS_DIR: &str = "closed-artifacts";

/// `~` or `~/…` read against `home`; any other path as it is.
pub fn expand_home(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(path),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// Account list and groups.
    pub config_dir: PathBuf,
    /// One `CLAUDE_CONFIG_DIR` per account, plus `.shared-mcp/`.
    pub data_root: PathBuf,
    /// `~/.claude`, the configuration every account shares.
    pub shared_root: PathBuf,
}

/// A variable that is set but empty counts as unset, like `${VAR:-default}` in Bash.
#[cfg(unix)]
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

impl Paths {
    #[cfg(unix)]
    pub fn from_env() -> Result<Self> {
        let Some(home) = env_path("HOME") else {
            return fail("HOME is not set");
        };
        let config = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let data = env_path("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        Ok(Self::from_roots(config, data, home))
    }

    #[cfg(windows)]
    pub fn from_env() -> Result<Self> {
        let (Some(home), Some(config), Some(data)) = (dirs::home_dir(), dirs::config_dir(), dirs::data_dir()) else {
            return fail("cannot find the user profile and AppData directories");
        };
        Ok(Self::from_roots(config, data, home))
    }

    pub fn from_roots(config: PathBuf, data: PathBuf, home: PathBuf) -> Self {
        Self {
            config_dir: config.join("kindric-accounts"),
            data_root: data.join("kindric-accounts"),
            shared_root: home.join(".claude"),
        }
    }

    pub fn registry_file(&self) -> PathBuf {
        self.config_dir.join("accounts")
    }

    /// The isolated accounts of 2.x, read only while `groups.json` does not exist.
    pub fn isolated_file(&self) -> PathBuf {
        self.config_dir.join("isolated")
    }

    pub fn groups_file(&self) -> PathBuf {
        self.config_dir.join("groups.json")
    }

    /// One folder per group, each a plugin of Claude Code: what the group shares.
    pub fn groups_dir(&self) -> PathBuf {
        self.config_dir.join("groups")
    }

    /// What each project gives its sessions, one folder per memory zone.
    pub fn projects_dir(&self) -> PathBuf {
        self.config_dir.join("projects")
    }

    pub fn account_dir(&self, name: &str) -> PathBuf {
        self.data_root.join(name)
    }

    pub fn shared_mcp_file(&self, name: &str) -> PathBuf {
        self.data_root.join(".shared-mcp").join(format!("{name}.json"))
    }

    pub fn shared_settings_file(&self, name: &str) -> PathBuf {
        self.data_root.join(".shared-settings").join(format!("{name}.json"))
    }

    /// Paths an isolated account may not read, on top of the built-in ones: one per line.
    pub fn isolated_deny_file(&self) -> PathBuf {
        self.config_dir.join("isolated-deny")
    }

    /// The size, in KB, above which sessions are warned about the memory they open at startup.
    pub fn memory_warning_file(&self) -> PathBuf {
        self.config_dir.join("memory-warning")
    }

    /// The number of tools a turn may run with no task list before `kindric task-check` asks for one.
    pub fn task_check_file(&self) -> PathBuf {
        self.config_dir.join("task-check")
    }

    /// The file that turns `kindric guard-hook` on: without it, the guard refuses nothing.
    pub fn guard_file(&self) -> PathBuf {
        self.config_dir.join("guard")
    }

    pub fn home(&self) -> Option<&Path> {
        self.shared_root.parent()
    }

    /// `~/.codex`, what every Codex account shares; Codex's own configuration, never written.
    pub fn codex_root(&self) -> Option<PathBuf> {
        self.home().map(|home| home.join(".codex"))
    }

    /// The user's own OpenCode configuration (`$XDG_CONFIG_HOME/opencode`, else
    /// `~/.config/opencode`), what every OpenCode account shares; read, never written.
    pub fn opencode_root(&self) -> Option<PathBuf> {
        self.config_dir.parent().map(|config| config.join("opencode"))
    }

    /// `~/.kindric/memory`.
    pub fn default_memory_root(&self) -> Option<PathBuf> {
        self.home().map(|home| home.join(".kindric").join("memory"))
    }

    /// Where the kindric app keeps its files, next to the data of the accounts.
    pub fn kindric_data_dir(&self) -> Option<PathBuf> {
        self.data_root.parent().map(|data| data.join("kindric"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_expanded_only_at_the_start() {
        let home = Path::new("/home/u");
        assert_eq!(expand_home("~/Dev", home), PathBuf::from("/home/u/Dev"));
        assert_eq!(expand_home("~", home), PathBuf::from("/home/u"));
        assert_eq!(expand_home("~other/x", home), PathBuf::from("~other/x"));
        assert_eq!(expand_home("/tmp", home), PathBuf::from("/tmp"));
    }

    #[test]
    fn layout_matches_the_bash_script() {
        let paths = Paths::from_roots("/h/.config".into(), "/h/.local/share".into(), "/h".into());
        assert_eq!(paths.registry_file(), PathBuf::from("/h/.config/kindric-accounts/accounts"));
        assert_eq!(paths.isolated_file(), PathBuf::from("/h/.config/kindric-accounts/isolated"));
        assert_eq!(paths.account_dir("work"), PathBuf::from("/h/.local/share/kindric-accounts/work"));
        assert_eq!(
            paths.shared_mcp_file("work"),
            PathBuf::from("/h/.local/share/kindric-accounts/.shared-mcp/work.json")
        );
        assert_eq!(paths.shared_root, PathBuf::from("/h/.claude"));
    }
}
