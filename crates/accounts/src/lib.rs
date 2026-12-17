//! kindric-accounts: several Claude Code, Codex and OpenCode accounts, one shared configuration.
//! Each Claude Code account has its own `CLAUDE_CONFIG_DIR` (credentials, history, sessions);
//! `CLAUDE.md`, skills, agents, commands, plugins and themes are shared with `~/.claude`.
//! A Codex account has its own `CODEX_HOME`, and shares `AGENTS.md`, skills and prompts with
//! `~/.codex`. An OpenCode account has its own XDG directories, and shares `AGENTS.md`, agents
//! and commands with the user's OpenCode configuration. The library never reads the credentials of an account and
//! makes no network requests but to MCP servers kindric adds (`mcp_http`, `mcp_oauth`) and the local
//! daemon of a Codex account. Sign-ins to MCP servers are kept in the keychain of the system (`secrets`).

pub mod account;
pub mod added_servers;
pub mod agent;
pub mod agents;
pub mod codex;
pub mod codex_project;
pub mod console;
pub mod effective;
pub mod error;
pub mod files;
pub mod generate;
pub mod groups;
pub mod injection;
pub mod isolation;
pub mod launch;
pub mod marketplace;
pub mod mcp;
pub mod mcp_http;
pub mod mcp_oauth;
pub mod memory;
pub mod opencode;
pub mod opencode_project;
pub mod opencode_sandbox;
pub mod paths;
pub mod project_agents;
pub mod project_skills;
pub mod projects;
pub mod provider;
pub mod registry;
pub mod sandbox;
pub mod scan;
pub mod secrets;
pub mod shared;
pub mod status;
pub mod theme;
pub mod usage;

pub use error::{Error, Result};
pub use paths::Paths;
