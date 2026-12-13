//! Agent nodes run by Claude Code: `claude -p` in the run's folder, with the node's account.
//! The message goes in on stdin, so that its length and its first characters never matter; the
//! last reply comes back as JSON on stdout. `-p` never waits for anyone: it offers no question
//! to the agent and turns every permission it is not given into a refusal the agent reads.

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::exec::hide_console;

/// How to start Claude Code with an account, given by whoever knows the accounts: its program,
/// the arguments before Claude Code's own, and the variables to take away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env_remove: Vec<OsString>,
}

/// How a turn of the agent ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// Its last reply, in the session that is resumed for the next turn.
    Replied { session: String, reply: String },
    /// The account reached its limit: the turn is to be made again after the reset.
    Limited {
        session: Option<String>,
        message: String,
    },
    /// Claude Code could not do the turn.
    Broke {
        session: Option<String>,
        message: String,
    },
}

/// `claude -p` in `folder`, resuming `session` when there is one, with `permission_mode`.
pub fn command(
    launcher: &Launcher,
    folder: &Path,
    permission_mode: &str,
    session: Option<&str>,
) -> Command {
    let mut command = Command::new(&launcher.program);
    command.args(&launcher.args).args([
        "-p",
        "--output-format",
        "json",
        "--permission-mode",
        permission_mode,
    ]);
    if let Some(session) = session {
        command.args(["--resume", session]);
    }
    for variable in &launcher.env_remove {
        command.env_remove(variable);
    }
    command
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    command
}

/// One turn: `message` to the agent, until its reply.
pub fn turn(
    launcher: &Launcher,
    folder: &Path,
    permission_mode: &str,
    session: Option<&str>,
    message: &str,
) -> Ended {
    let broke = |message: String| Ended::Broke {
        session: session.map(str::to_owned),
        message,
    };
    let mut child = match command(launcher, folder, permission_mode, session).spawn() {
        Ok(child) => child,
        Err(error) => {
            return broke(format!(
                "Claude Code could not start ({}): {error}",
                launcher.program.to_string_lossy()
            ));
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        // A write that fails is seen in what Claude Code answers.
        let _ = stdin.write_all(message.as_bytes());
    }
    match child.wait_with_output() {
        Ok(output) => read_output(session, &output.stdout, &output.stderr),
        Err(error) => broke(format!("Claude Code stopped answering: {error}")),
    }
}

/// How the turn ended, from what `claude -p --output-format json` wrote.
pub fn read_output(session: Option<&str>, stdout: &[u8], stderr: &[u8]) -> Ended {
    let text = String::from_utf8_lossy(stdout);
    let Some(result) = text
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter(|value| value.get("type").and_then(Value::as_str) == Some("result"))
    else {
        let mut said = String::from_utf8_lossy(stderr).trim().to_owned();
        if said.is_empty() {
            said = text.trim().to_owned();
        }
        return Ended::Broke {
            session: session.map(str::to_owned),
            message: format!("Claude Code gave no result: {}", tail(&said)),
        };
    };
    let session = result
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| session.map(str::to_owned));
    let reply = result
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if result.get("is_error").and_then(Value::as_bool) != Some(true) {
        if let Some(session) = session {
            return Ended::Replied { session, reply };
        }
        return Ended::Broke {
            session: None,
            message: "Claude Code replied without a session id.".into(),
        };
    }
    if result.get("api_error_status").and_then(Value::as_u64) == Some(429) {
        return Ended::Limited {
            session,
            message: reply,
        };
    }
    Ended::Broke {
        session,
        message: if reply.is_empty() {
            "Claude Code ended the turn on an error.".into()
        } else {
            reply
        },
    }
}

/// The end of a long text, where errors are.
fn tail(text: &str) -> &str {
    const KEEP: usize = 2000;
    if text.len() <= KEEP {
        return text;
    }
    let mut start = text.len() - KEEP;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_gives_its_text_and_session() {
        let stdout = br#"{"type":"result","subtype":"success","is_error":false,"result":"done\n```json\n{}\n```","session_id":"e4a8","num_turns":7,"permission_denials":[{"tool_name":"Bash"}]}"#;
        assert_eq!(
            read_output(None, stdout, b""),
            Ended::Replied {
                session: "e4a8".into(),
                reply: "done\n```json\n{}\n```".into()
            }
        );
    }

    #[test]
    fn the_account_limit_is_told_apart() {
        let stdout = br#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429,"api_error_type":"rate_limit_error","terminal_reason":"api_error","result":"API Error: Request rejected (429)","session_id":"3c8c"}"#;
        assert_eq!(
            read_output(Some("old"), stdout, b""),
            Ended::Limited {
                session: Some("3c8c".into()),
                message: "API Error: Request rejected (429)".into()
            }
        );
        let stdout = br#"{"type":"result","is_error":true,"api_error_status":500,"result":"API Error: 500"}"#;
        assert_eq!(
            read_output(Some("old"), stdout, b""),
            Ended::Broke {
                session: Some("old".into()),
                message: "API Error: 500".into()
            }
        );
    }

    #[test]
    fn no_result_says_what_claude_code_wrote() {
        let Ended::Broke { session, message } =
            read_output(Some("s"), b"", b"error: unknown option '--bad'\n")
        else {
            panic!("not broken");
        };
        assert_eq!(session.as_deref(), Some("s"));
        assert!(message.contains("unknown option"), "{message}");
    }

    #[test]
    fn the_command_resumes_the_session_in_the_folder() {
        let launcher = Launcher {
            program: "kindric-accounts".into(),
            args: vec!["run".into(), "work".into()],
            env_remove: vec!["CLAUDE_CONFIG_DIR".into()],
        };
        let command = command(&launcher, Path::new("/w/sub"), "auto", Some("e4a8"));
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect();
        assert_eq!(
            args,
            [
                "run",
                "work",
                "-p",
                "--output-format",
                "json",
                "--permission-mode",
                "auto",
                "--resume",
                "e4a8"
            ]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/w/sub")));
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "CLAUDE_CONFIG_DIR" && value.is_none())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_turn_sends_the_message_on_stdin_and_reads_the_reply() {
        let folder =
            std::env::temp_dir().join(format!("kindric-flows-claude-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Stands for Claude Code: keeps what it read and its arguments, answers in its format.
        let launcher = Launcher {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                r#"cat > message.txt; echo "$@" > args.txt; printf '%s\n' '{"type":"result","is_error":false,"result":"ok","session_id":"s1"}'"#.into(),
                "claude".into(),
            ],
            env_remove: Vec::new(),
        };
        let message = "-- line one\n```json\n{}\n```";
        assert_eq!(
            turn(&launcher, &folder, "acceptEdits", None, message),
            Ended::Replied {
                session: "s1".into(),
                reply: "ok".into()
            }
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("message.txt")).unwrap(),
            message
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("args.txt")).unwrap(),
            "-p --output-format json --permission-mode acceptEdits\n"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_program_that_is_not_there_breaks_the_turn() {
        let launcher = Launcher {
            program: "kindric-no-such-program".into(),
            args: Vec::new(),
            env_remove: Vec::new(),
        };
        let ended = turn(&launcher, &std::env::temp_dir(), "auto", Some("s"), "hi");
        assert!(
            matches!(&ended, Ended::Broke { session: Some(s), message } if s == "s" && message.contains("could not start")),
            "{ended:?}"
        );
    }
}
