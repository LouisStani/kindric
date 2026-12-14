//! Agent nodes run by Codex: `codex exec` in the run's folder, with the node's account. The
//! message goes in on stdin (`-`); the turn's events come back as JSON lines on stdout, the
//! thread id first, the agent's messages, then the turn completed or failed.
//!
//! The agent may do anything in its run's folder and nothing outside it, through Codex's own
//! sandbox: `workspace-write` with the run's worktree as its only writable root, the network
//! open, and no approval ever asked (`never`), so that a command that needs more is refused at
//! once and the agent reads why. Codex holds its patches to the same roots. These settings take
//! the place of the account's for this turn only.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::agent::{Ended, Launcher, base_command, never_stop, tail, take_turn};
use crate::stop::Stop;

/// The settings given with `-c` for an agent node that may write only in `writable`.
pub fn settings(writable: &Path) -> Vec<String> {
    vec![
        r#"sandbox_mode="workspace-write""#.into(),
        r#"approval_policy="never""#.into(),
        "sandbox_workspace_write.network_access=true".into(),
        // A JSON string is a TOML string too.
        format!(
            "sandbox_workspace_write.writable_roots=[{}]",
            Value::from(writable.to_string_lossy())
        ),
    ]
}

/// `codex exec` in `folder`, writing only in `writable` (the run's worktree, which holds
/// `folder`), resuming the thread `session` when there is one.
pub fn command(
    launcher: &Launcher,
    folder: &Path,
    writable: &Path,
    session: Option<&str>,
) -> Command {
    let mut command = base_command(launcher, folder, writable);
    command.arg("exec");
    if let Some(session) = session {
        command.args(["resume", session]);
    }
    command.args(["--json", "--skip-git-repo-check"]);
    for setting in settings(writable) {
        command.arg("-c").arg(setting);
    }
    command.arg("-");
    command
}

/// One turn: `message` to the agent, until its reply.
pub fn turn(
    launcher: &Launcher,
    folder: &Path,
    writable: &Path,
    session: Option<&str>,
    message: &str,
    stop: &Stop,
) -> Ended {
    let command = command(launcher, folder, writable, session);
    take_turn(
        command,
        "Codex",
        session,
        message,
        read_output,
        never_stop,
        stop,
    )
}

/// How the turn ended, from the events `codex exec --json` wrote.
pub fn read_output(session: Option<&str>, stdout: &[u8], stderr: &[u8]) -> Ended {
    let text = String::from_utf8_lossy(stdout);
    let mut thread = session.map(str::to_owned);
    let mut reply = None;
    let mut completed = false;
    let mut failure = None;
    for event in text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
    {
        let text_at = |pointer: &str| event.pointer(pointer).and_then(Value::as_str);
        match text_at("/type") {
            Some("thread.started") => {
                if let Some(id) = text_at("/thread_id") {
                    thread = Some(id.to_owned());
                }
            }
            Some("item.completed") if text_at("/item/type") == Some("agent_message") => {
                reply = text_at("/item/text").map(str::to_owned);
            }
            Some("turn.completed") => completed = true,
            Some("turn.failed") => failure = text_at("/error/message").map(str::to_owned),
            Some("error") if failure.is_none() => {
                failure = text_at("/message").map(str::to_owned);
            }
            _ => {}
        }
    }
    if completed {
        return match thread {
            Some(session) => Ended::Replied {
                session,
                reply: reply.unwrap_or_default(),
            },
            None => Ended::Broke {
                session: None,
                message: "Codex replied without a thread id.".into(),
            },
        };
    }
    let message = failure.unwrap_or_else(|| {
        let mut said = String::from_utf8_lossy(stderr).trim().to_owned();
        if said.is_empty() {
            said = text.trim().to_owned();
        }
        format!("Codex gave no result: {}", tail(&said))
    });
    if is_limit(&message) {
        Ended::Limited {
            session: thread,
            message,
        }
    } else {
        Ended::Broke {
            session: thread,
            message,
        }
    }
}

/// Whether Codex failed on the account's limit: the plan's usage limit, or requests refused
/// (429) until Codex gave up retrying.
fn is_limit(message: &str) -> bool {
    message.contains("usage limit") || message.contains("429 Too Many Requests")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_completed_turn_gives_the_last_message_and_the_thread() {
        let stdout = concat!(
            r#"{"type":"thread.started","thread_id":"01a2"}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"Model metadata not found"}}"#,
            "\n",
            r#"{"type":"turn.started"}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"first"}}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"item_2","type":"command_execution","aggregated_output":"ok"}}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"done\n```json\n{}\n```"}}"#,
            "\n",
            r#"{"type":"turn.completed","usage":{"input_tokens":50}}"#,
            "\n",
        );
        assert_eq!(
            read_output(None, stdout.as_bytes(), b""),
            Ended::Replied {
                session: "01a2".into(),
                reply: "done\n```json\n{}\n```".into()
            }
        );
    }

    #[test]
    fn the_account_limit_is_told_apart() {
        let usage = concat!(
            r#"{"type":"thread.started","thread_id":"01a3"}"#,
            "\n",
            r#"{"type":"error","message":"You’ve hit your usage limit. Upgrade to Pro or try again at 8:13 PM."}"#,
            "\n",
            r#"{"type":"turn.failed","error":{"message":"You’ve hit your usage limit. Upgrade to Pro or try again at 8:13 PM."}}"#,
            "\n",
        );
        assert!(matches!(
            read_output(None, usage.as_bytes(), b""),
            Ended::Limited { session: Some(s), message } if s == "01a3" && message.contains("8:13 PM")
        ));
        let refused = concat!(
            r#"{"type":"error","message":"Reconnecting... 1/1 (exceeded retry limit, last status: 429 Too Many Requests)"}"#,
            "\n",
            r#"{"type":"turn.failed","error":{"message":"exceeded retry limit, last status: 429 Too Many Requests"}}"#,
            "\n",
        );
        assert!(matches!(
            read_output(Some("old"), refused.as_bytes(), b""),
            Ended::Limited { session: Some(s), .. } if s == "old"
        ));
        let other = r#"{"type":"turn.failed","error":{"message":"stream disconnected"}}"#;
        assert_eq!(
            read_output(Some("old"), other.as_bytes(), b""),
            Ended::Broke {
                session: Some("old".into()),
                message: "stream disconnected".into()
            }
        );
    }

    #[test]
    fn no_event_says_what_codex_wrote() {
        let Ended::Broke { session, message } =
            read_output(None, b"", b"error: unexpected argument '--bad' found\n")
        else {
            panic!("not broken");
        };
        assert_eq!(session, None);
        assert!(message.contains("unexpected argument"), "{message}");
    }

    #[test]
    fn the_command_resumes_the_thread_inside_the_sandbox() {
        let launcher = Launcher {
            program: "kindric-accounts".into(),
            args: vec!["run".into(), "cx".into()],
            env_remove: vec!["CODEX_HOME".into()],
        };
        let writable = Path::new("/w");
        let command = command(&launcher, Path::new("/w/sub"), writable, Some("01a2"));
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let mut expected: Vec<String> = [
            "run",
            "cx",
            "exec",
            "resume",
            "01a2",
            "--json",
            "--skip-git-repo-check",
        ]
        .map(String::from)
        .to_vec();
        for setting in settings(writable) {
            expected.extend(["-c".to_owned(), setting]);
        }
        expected.push("-".into());
        assert_eq!(args, expected);
        assert_eq!(command.get_current_dir(), Some(Path::new("/w/sub")));
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "CODEX_HOME" && value.is_none())
        );
        // The hooks of the account know they run for a node, and keep quiet.
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == crate::agent::FOLDER_VARIABLE
                    && value == Some(writable.as_os_str()))
        );
        let fresh = super::command(&launcher, Path::new("/w"), writable, None);
        assert_eq!(
            fresh.get_args().nth(3).and_then(|arg| arg.to_str()),
            Some("--json")
        );
    }

    #[test]
    fn the_settings_write_only_in_the_worktree_and_ask_nothing() {
        let settings = settings(Path::new(r#"C:\runs\a "b""#));
        assert!(settings.contains(&r#"sandbox_mode="workspace-write""#.to_owned()));
        assert!(settings.contains(&r#"approval_policy="never""#.to_owned()));
        assert!(settings.contains(&"sandbox_workspace_write.network_access=true".to_owned()));
        assert!(settings.contains(
            &r#"sandbox_workspace_write.writable_roots=["C:\\runs\\a \"b\""]"#.to_owned()
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_turn_sends_the_message_on_stdin_and_reads_the_events() {
        let folder =
            std::env::temp_dir().join(format!("kindric-flows-codex-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Stands for Codex: keeps what it read and its last argument, answers in its format.
        let launcher = Launcher {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                r#"cat > message.txt; for last; do :; done; echo "$last" > last.txt; printf '%s\n' '{"type":"thread.started","thread_id":"t1"}' '{"type":"item.completed","item":{"type":"agent_message","text":"ok"}}' '{"type":"turn.completed"}'"#.into(),
                "codex".into(),
            ],
            env_remove: Vec::new(),
        };
        let message = "-- line one\n```json\n{}\n```";
        assert_eq!(
            turn(&launcher, &folder, &folder, None, message, &Stop::default()),
            Ended::Replied {
                session: "t1".into(),
                reply: "ok".into()
            }
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("message.txt")).unwrap(),
            message
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("last.txt")).unwrap(),
            "-\n"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
