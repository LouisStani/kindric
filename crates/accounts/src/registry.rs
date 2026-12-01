//! The account list, one name per line, and the accounts kept apart by a closed group.

use crate::error::{Result, fail};
use crate::files;
use crate::groups;
use crate::paths::Paths;

/// Claude Code's own configuration, `~/.claude`: kindric shows it as an account
/// of this name, so no account may take it.
pub const DEFAULT_ACCOUNT: &str = "default";

pub fn is_valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len()) && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// `is_valid_name` for an account to create, which no command may take for an option.
/// Accounts made before may start with a dash, so the other commands still accept them.
pub fn is_valid_new_name(name: &str) -> bool {
    is_valid_name(name) && !name.starts_with('-')
}

pub fn validate_new_name(name: &str) -> Result<()> {
    validate_name(name)?;
    if is_valid_new_name(name) {
        return Ok(());
    }
    fail(format!("invalid name '{name}': it cannot start with a dash"))
}

pub fn validate_name(name: &str) -> Result<()> {
    if is_valid_name(name) {
        return Ok(());
    }
    fail(format!("invalid name '{name}': use 1 to 32 characters among a-z 0-9 _ -"))
}

pub fn list_accounts(paths: &Paths) -> Result<Vec<String>> {
    Ok(files::read_lines(&paths.registry_file())?)
}

pub fn account_exists(paths: &Paths, name: &str) -> Result<bool> {
    Ok(list_accounts(paths)?.iter().any(|account| account == name))
}

pub fn require_existing_account(paths: &Paths, name: &str) -> Result<()> {
    validate_name(name)?;
    if account_exists(paths, name)? {
        return Ok(());
    }
    fail(format!("no such account: {name} (see: kindric-accounts list)"))
}

/// The members of closed groups (since 3.0.0): they give their MCP servers to no other account,
/// receive none, and stay out of kindric's messages, as the isolated accounts of 2.x did.
pub fn list_isolated(paths: &Paths) -> Result<Vec<String>> {
    Ok(groups::load(paths)?.closed_members())
}

pub fn is_isolated(paths: &Paths, name: &str) -> Result<bool> {
    Ok(groups::load(paths)?.is_closed_member(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_1x_rule() {
        for good in ["a", "pro1", "work_2", "x-y", &"a".repeat(32)] {
            assert!(is_valid_name(good), "{good}");
        }
        for bad in ["", "Pro", "../x", "a b", "é", &"a".repeat(33)] {
            assert!(!is_valid_name(bad), "{bad}");
        }
        assert_eq!(
            validate_name("Bad").unwrap_err().0,
            "invalid name 'Bad': use 1 to 32 characters among a-z 0-9 _ -"
        );
    }

    #[test]
    fn the_members_of_closed_groups_are_the_isolated_accounts() {
        let root = crate::files::test_dir::fresh("registry-closed");
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        files::append_line(&paths.isolated_file(), "old").unwrap();
        assert_eq!(list_isolated(&paths).unwrap(), ["old"]);
        std::fs::write(paths.groups_file(), r#"{"groups":[{"name":"work","closed":true,"members":["pro","pro2"]}]}"#).unwrap();
        assert_eq!(list_isolated(&paths).unwrap(), ["pro", "pro2"]);
        assert!(is_isolated(&paths, "pro2").unwrap() && !is_isolated(&paths, "old").unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_name_does_not_start_with_a_dash() {
        assert!(is_valid_new_name("x-y") && is_valid_name("--help"));
        assert!(!is_valid_new_name("--help") && !is_valid_new_name("Bad"));
        assert_eq!(validate_new_name("-a").unwrap_err().0, "invalid name '-a': it cannot start with a dash");
        assert!(validate_new_name("Bad").unwrap_err().0.contains("1 to 32 characters"));
    }
}
