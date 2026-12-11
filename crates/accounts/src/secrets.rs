//! What kindric keeps out of its files: the sign-ins to MCP servers (`mcp_oauth::Grant`), in the
//! keychain of the system (Keychain on macOS, Credential Manager on Windows, the Secret Service of
//! the desktop on Linux). A Claude Code session gets the access token from `kindric-accounts
//! mcp-token`, its `headersHelper`, each time it connects to the server: the token is in no file.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use crate::mcp_oauth::Grant;

/// The service the entries of kindric go under in the keychain.
const SERVICE: &str = "kindric";

fn other(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

/// Where secrets are kept: the keychain of the system, or memory in the tests.
pub trait Vault {
    fn get(&self, key: &str) -> io::Result<Option<String>>;
    fn set(&self, key: &str, value: &str) -> io::Result<()>;
    /// Forgets `key`; nothing to forget is not an error.
    fn delete(&self, key: &str) -> io::Result<()>;
}

/// The keychain of the system.
pub struct SystemVault;

fn keychain(error: keyring::Error) -> io::Error {
    other(format!("the keychain of the system refused ({error}): check that it is unlocked, or on Linux that a Secret Service (GNOME Keyring, KWallet) runs"))
}

impl Vault for SystemVault {
    fn get(&self, key: &str) -> io::Result<Option<String>> {
        match keyring::Entry::new(SERVICE, key).and_then(|entry| entry.get_password()) {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(keychain(error)),
        }
    }

    fn set(&self, key: &str, value: &str) -> io::Result<()> {
        keyring::Entry::new(SERVICE, key).and_then(|entry| entry.set_password(value)).map_err(keychain)
    }

    fn delete(&self, key: &str) -> io::Result<()> {
        match keyring::Entry::new(SERVICE, key).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keychain(error)),
        }
    }
}

/// A vault in memory, for tests.
#[derive(Default)]
pub struct MemoryVault(Mutex<HashMap<String, String>>);

impl MemoryVault {
    fn entries(&self) -> io::Result<std::sync::MutexGuard<'_, HashMap<String, String>>> {
        self.0.lock().map_err(|_| other("the vault in memory was left broken by a panic"))
    }
}

impl Vault for MemoryVault {
    fn get(&self, key: &str) -> io::Result<Option<String>> {
        Ok(self.entries()?.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> io::Result<()> {
        self.entries()?.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> io::Result<()> {
        self.entries()?.remove(key);
        Ok(())
    }
}

/// The entry of the sign-in to the server `name` added to the project `zone`, or to all sessions.
pub fn grant_key(zone: Option<&str>, name: &str) -> String {
    format!("mcp/{}/{name}", zone.map_or_else(|| "all".to_string(), |zone| format!("project/{zone}")))
}

pub fn load_grant(vault: &dyn Vault, zone: Option<&str>, name: &str) -> io::Result<Option<Grant>> {
    let Some(text) = vault.get(&grant_key(zone, name))? else { return Ok(None) };
    serde_json::from_str(&text).map(Some).map_err(|_| other(format!("the sign-in to {name} kept in the keychain cannot be read: sign in again")))
}

pub fn save_grant(vault: &dyn Vault, zone: Option<&str>, name: &str, grant: &Grant) -> io::Result<()> {
    let text = serde_json::to_string(grant).map_err(|error| other(error.to_string()))?;
    vault.set(&grant_key(zone, name), &text)
}

/// The sign-in to the server `name` of `zone`, renewed first when its token is about to end (and
/// kept renewed); none when kindric has none.
pub fn kept_grant(vault: &dyn Vault, zone: Option<&str>, name: &str, timeout: Duration) -> io::Result<Option<Grant>> {
    let Some(mut grant) = load_grant(vault, zone, name)? else { return Ok(None) };
    if grant.fresh(timeout).map_err(|error| other(format!("{name}: {error}")))? {
        save_grant(vault, zone, name, &grant)?;
    }
    Ok(Some(grant))
}

/// What `kindric-accounts mcp-token` prints for Claude Code: the header that carries the token of
/// the server `name` of `zone`, as a JSON object.
pub fn token_header(vault: &dyn Vault, zone: Option<&str>, name: &str, timeout: Duration) -> io::Result<String> {
    let Some(grant) = kept_grant(vault, zone, name, timeout)? else {
        return Err(other(format!("kindric has no sign-in to {name}: sign in to it from kindric's window")));
    };
    Ok(json!({ "Authorization": format!("Bearer {}", grant.access_token) }).to_string())
}

/// The configuration Claude Code gets for the server `name` of `zone` kindric signed in to: its
/// address, and `program` (kindric-accounts) as the command that gives its header.
pub fn helper_config(url: &str, zone: Option<&str>, name: &str, program: &Path) -> Value {
    let place = zone.map_or_else(String::new, |zone| format!(" --project \"{zone}\""));
    json!({ "type": "http", "url": url, "headersHelper": format!("\"{}\" mcp-token \"{name}\"{place}", program.display()) })
}

pub fn forget_grant(vault: &dyn Vault, zone: Option<&str>, name: &str) -> io::Result<()> {
    vault.delete(&grant_key(zone, name))
}

/// The environment variable a session gets the access token of the server `name` in:
/// `KINDRIC_MCP_TOKEN_` and its name in upper case, `_` for anything but letters and digits.
pub fn token_variable(name: &str) -> String {
    let tail: String = name.chars().map(|letter| if letter.is_ascii_alphanumeric() { letter.to_ascii_uppercase() } else { '_' }).collect();
    format!("KINDRIC_MCP_TOKEN_{tail}")
}

/// The configuration of a server kindric signed in to: its address, and the token taken from the
/// environment of the session (Claude Code replaces `${…}` in the headers).
pub fn signed_in_config(url: &str, name: &str) -> Value {
    json!({ "type": "http", "url": url, "headers": { "Authorization": format!("Bearer ${{{}}}", token_variable(name)) } })
}

/// Whether `config` is one `signed_in_config` wrote for `name`: the session needs its token.
pub fn is_signed_in(config: &Value, name: &str) -> bool {
    config.pointer("/headers/Authorization").and_then(Value::as_str) == Some(format!("Bearer ${{{}}}", token_variable(name)).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant() -> Grant {
        Grant {
            client_id: "c-1".into(),
            client_secret: None,
            token_endpoint: "https://a.example/token".into(),
            resource: "https://a.example/mcp".into(),
            access_token: "a-1".into(),
            refresh_token: Some("r-1".into()),
            expires_at: Some(100),
        }
    }

    #[test]
    fn a_sign_in_is_kept_per_place_and_forgotten() {
        let vault = MemoryVault::default();
        assert_eq!(load_grant(&vault, Some("game"), "buffer").unwrap(), None);
        save_grant(&vault, Some("game"), "buffer", &grant()).unwrap();
        assert_eq!(load_grant(&vault, Some("game"), "buffer").unwrap(), Some(grant()));
        assert_eq!(load_grant(&vault, None, "buffer").unwrap(), None, "all sessions is another place");
        forget_grant(&vault, Some("game"), "buffer").unwrap();
        forget_grant(&vault, Some("game"), "buffer").unwrap();
        assert_eq!(load_grant(&vault, Some("game"), "buffer").unwrap(), None);
        assert_eq!(grant_key(None, "buffer"), "mcp/all/buffer");
        assert_eq!(grant_key(Some("all"), "buffer"), "mcp/project/all/buffer", "a project named all is not all sessions");
        vault.set(&grant_key(None, "x"), "not json").unwrap();
        assert!(load_grant(&vault, None, "x").unwrap_err().to_string().contains("sign in again"));
    }

    #[test]
    fn the_config_names_the_variable_and_holds_no_token() {
        assert_eq!(token_variable("weather-now.v2"), "KINDRIC_MCP_TOKEN_WEATHER_NOW_V2");
        let config = signed_in_config("https://a.example/mcp", "buffer");
        assert_eq!(config, json!({ "type": "http", "url": "https://a.example/mcp", "headers": { "Authorization": "Bearer ${KINDRIC_MCP_TOKEN_BUFFER}" } }));
        assert!(is_signed_in(&config, "buffer"));
        assert!(!is_signed_in(&config, "other"));
        assert!(!is_signed_in(&json!({ "type": "http", "url": "https://a.example/mcp" }), "buffer"));
    }

    #[test]
    fn the_header_comes_from_the_kept_sign_in() {
        let vault = MemoryVault::default();
        let timeout = Duration::from_secs(1);
        assert!(token_header(&vault, None, "buffer", timeout).unwrap_err().to_string().contains("sign in to it"));
        let lasting = Grant { expires_at: None, ..grant() };
        save_grant(&vault, None, "buffer", &lasting).unwrap();
        assert_eq!(token_header(&vault, None, "buffer", timeout).unwrap(), r#"{"Authorization":"Bearer a-1"}"#);
        assert_eq!(kept_grant(&vault, None, "buffer", timeout).unwrap(), Some(lasting));
        assert_eq!(kept_grant(&vault, Some("game"), "buffer", timeout).unwrap(), None);
    }

    #[test]
    fn claude_code_asks_kindric_for_the_header() {
        let program = Path::new("/bin/kindric-accounts");
        assert_eq!(helper_config("https://a.example/mcp", None, "buffer", program)["headersHelper"], r#""/bin/kindric-accounts" mcp-token "buffer""#);
        let config = helper_config("https://a.example/mcp", Some("game"), "buffer", program);
        assert_eq!(config, json!({ "type": "http", "url": "https://a.example/mcp", "headersHelper": r#""/bin/kindric-accounts" mcp-token "buffer" --project "game""# }));
    }

    /// `cargo test -p kindric-accounts system_vault -- --ignored`: writes, reads and forgets an
    /// entry of its own in the real keychain.
    #[test]
    #[ignore = "uses the keychain of the system"]
    fn system_vault_keeps_and_forgets() {
        let key = format!("test/{}", std::process::id());
        SystemVault.set(&key, "v").unwrap();
        assert_eq!(SystemVault.get(&key).unwrap().as_deref(), Some("v"));
        SystemVault.delete(&key).unwrap();
        assert_eq!(SystemVault.get(&key).unwrap(), None);
    }
}
