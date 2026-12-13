//! Agent nodes run by OpenCode: `opencode run --standalone --format json` in the run's folder,
//! with the node's account. The message goes in on stdin; the turn's events come back as JSON
//! lines on stdout, each with the session id: steps, tools, texts, retries, an error.
//!
//! The agent may do anything in its run's folder and nothing outside it. OpenCode has no sandbox:
//! its file tools are held to the run's worktree by its `external_directory` permission, and its
//! shell is kindric's sandboxed one ([`crate::shell`]); where kindric has no sandbox, the shell
//! is denied, since a command could write anywhere. It is never asked a question. These
//! permissions come in `OPENCODE_CONFIG_CONTENT`, over the account's and the project's, and with
//! a private server (`--standalone`), never the account's service, which would not read them.
//!
//! OpenCode retries a provider's 429 without end: after a few attempts the turn is stopped and
//! counts as the account's limit.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::agent::{Ended, FOLDER_VARIABLE, Launcher, base_command, tail, take_turn};
use crate::stop::Stop;

/// The variable OpenCode reads its settings from, over every file of settings.
pub const CONFIG_VARIABLE: &str = "OPENCODE_CONFIG_CONTENT";

/// The attempt at which a retried turn is given up: OpenCode has then waited about 15 seconds.
const GIVE_UP_AT_ATTEMPT: u64 = 5;

/// The errors OpenCode gives when the account or the provider is at its limit.
const LIMITS: [&str; 5] = [
    "provider.rate-limit",
    "provider.quota",
    "provider.free-limit",
    "provider.chatgpt-limit",
    "provider.chatgpt-workspace-limit",
];

/// The settings of an agent node that may write only in `writable`, its commands run by the
/// sandboxed `shell` ([`crate::shell::ENVELOPE`]), or denied without one.
pub fn settings(writable: &Path, shell: Option<&Path>) -> String {
    let inside = format!(
        "{}/*",
        writable.to_string_lossy().trim_end_matches(['/', '\\'])
    );
    let mut settings = json!({
        "permission": {
            "*": "allow",
            "question": "deny",
            "external_directory": {"*": "deny", inside: "allow"},
        }
    });
    match shell {
        Some(shell) => settings["shell"] = Value::from(shell.to_string_lossy()),
        None => {
            settings["permission"]["shell"] = "deny".into();
            settings["permission"]["bash"] = "deny".into();
        }
    }
    settings.to_string()
}

/// `opencode run` in `folder`, writing only in `writable` (the run's worktree, which holds
/// `folder`), with `shell` for its commands, resuming the session `session` when there is one.
pub fn command(
    launcher: &Launcher,
    shell: Option<&Path>,
    folder: &Path,
    writable: &Path,
    session: Option<&str>,
) -> Command {
    let mut command = base_command(launcher, folder);
    command.args(["run", "--standalone", "--format", "json"]);
    if let Some(session) = session {
        command.args(["--session", session]);
    }
    command
        .env(CONFIG_VARIABLE, settings(writable, shell))
        .env(FOLDER_VARIABLE, writable);
    command
}

/// One turn: `message` to the agent, until its reply. A sandboxed shell that is not there stops
/// the turn before it starts, since OpenCode would take its own shell in its place.
pub fn turn(
    launcher: &Launcher,
    shell: Option<&Path>,
    folder: &Path,
    writable: &Path,
    session: Option<&str>,
    message: &str,
    stop: &Stop,
) -> Ended {
    if let Some(shell) = shell.filter(|shell| !shell.is_file()) {
        return Ended::Broke {
            session: session.map(str::to_owned),
            message: format!(
                "The sandboxed shell of workflow agents, {}, is not there: kindric writes it when it starts a run.",
                shell.display()
            ),
        };
    }
    let command = command(launcher, shell, folder, writable, session);
    take_turn(
        command,
        "OpenCode",
        session,
        message,
        read_output,
        gives_up,
        stop,
    )
}

/// Whether OpenCode is retrying for so long that the turn is to be stopped.
fn gives_up(line: &[u8]) -> bool {
    serde_json::from_slice::<Value>(line).is_ok_and(|event| {
        event["type"] == "retry" && event["attempt"].as_u64() >= Some(GIVE_UP_AT_ATTEMPT)
    })
}

/// How the turn ended, from the events `opencode run --format json` wrote: the last of a step
/// finished, an error, or a retry.
pub fn read_output(session: Option<&str>, stdout: &[u8], stderr: &[u8]) -> Ended {
    let text = String::from_utf8_lossy(stdout);
    let mut found = session.map(str::to_owned);
    // The texts of the last message that has some.
    let mut reply: (String, String) = Default::default();
    let mut end: Option<Result<(), &Value>> = None;
    let events: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line.trim()).ok())
        .collect();
    for event in &events {
        if found.is_none() {
            found = event["sessionID"].as_str().map(str::to_owned);
        }
        match event["type"].as_str() {
            Some("text") => {
                let message = event["part"]["messageID"].as_str().unwrap_or_default();
                let said = event["part"]["text"].as_str().unwrap_or_default();
                if reply.0 != message {
                    reply = (message.to_owned(), String::new());
                }
                reply.1.push_str(said);
            }
            Some("step_start") => end = None,
            Some("step_finish") => {
                end = (event["part"]["reason"] != "tool-calls").then_some(Ok(()));
            }
            Some("error" | "retry") => end = Some(Err(&event["error"])),
            _ => {}
        }
    }
    let error = match end {
        Some(Ok(())) => {
            return match found {
                Some(session) => Ended::Replied {
                    session,
                    reply: reply.1,
                },
                None => Ended::Broke {
                    session: None,
                    message: "OpenCode replied without a session id.".into(),
                },
            };
        }
        Some(Err(error)) => error,
        None => {
            let mut said = String::from_utf8_lossy(stderr).trim().to_owned();
            if said.is_empty() {
                said = text.trim().to_owned();
            }
            return Ended::Broke {
                session: found,
                message: format!("OpenCode gave no result: {}", tail(&said)),
            };
        }
    };
    let kind = error["type"].as_str().unwrap_or_default();
    let message = match error["message"].as_str() {
        Some(said) => format!("{said} ({kind})"),
        None => format!("OpenCode failed: {error}"),
    };
    if LIMITS.contains(&kind) || error["status"] == 429 {
        Ended::Limited {
            session: found,
            message,
        }
    } else {
        Ended::Broke {
            session: found,
            message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: &str, rest: &str) -> String {
        format!(r#"{{"type":"{kind}","timestamp":1,"sessionID":"ses_1"{rest}}}"#)
    }

    fn text(message: &str, said: &str) -> String {
        event(
            "text",
            &format!(r#","part":{{"messageID":"{message}","type":"text","text":{said:?}}}"#),
        )
    }

    fn finish(reason: &str) -> String {
        event(
            "step_finish",
            &format!(r#","part":{{"type":"step-finish","reason":"{reason}"}}"#),
        )
    }

    fn lines(events: &[String]) -> Vec<u8> {
        events.join("\n").into_bytes()
    }

    #[test]
    fn a_finished_turn_gives_the_texts_of_the_last_message() {
        let tool = event(
            "tool_use",
            r#","part":{"messageID":"m1","type":"tool","tool":"write","state":{"output":"x"}}"#,
        );
        let stdout = lines(&[
            event("step_start", r#","part":{}"#),
            text("m1", "looking"),
            tool,
            finish("tool-calls"),
            event("step_start", r#","part":{}"#),
            text("m2", "done\n```json\n"),
            text("m2", "{}\n```"),
            finish("stop"),
        ]);
        assert_eq!(
            read_output(None, &stdout, b""),
            Ended::Replied {
                session: "ses_1".into(),
                reply: "done\n```json\n{}\n```".into()
            }
        );
    }

    #[test]
    fn the_account_limit_is_told_apart() {
        let quota = lines(&[
            event("step_start", r#","part":{}"#),
            event(
                "error",
                r#","error":{"type":"provider.quota","message":"You exceeded your current quota.","status":429}"#,
            ),
        ]);
        assert_eq!(
            read_output(None, &quota, b""),
            Ended::Limited {
                session: Some("ses_1".into()),
                message: "You exceeded your current quota. (provider.quota)".into()
            }
        );
        let retried = event(
            "retry",
            r#","attempt":5,"error":{"type":"provider.rate-limit","message":"Rate limit reached for requests","status":429}"#,
        );
        assert!(gives_up(retried.as_bytes()));
        assert!(matches!(
            read_output(Some("ses_1"), &lines(&[retried]), b""),
            Ended::Limited { .. }
        ));
        let early = event(
            "retry",
            r#","attempt":2,"error":{"type":"provider.rate-limit","status":429}"#,
        );
        assert!(!gives_up(early.as_bytes()));
        assert!(!gives_up(b"not json"));
        // A retry that went through is forgotten.
        let recovered = lines(&[
            early,
            event("step_start", r#","part":{}"#),
            text("m", "ok"),
            finish("stop"),
        ]);
        assert!(matches!(
            read_output(None, &recovered, b""),
            Ended::Replied { reply, .. } if reply == "ok"
        ));
    }

    #[test]
    fn another_error_breaks_the_turn() {
        let stdout = lines(&[event(
            "error",
            r#","error":{"type":"provider.invalid-request","message":"This model does not exist","status":400}"#,
        )]);
        assert_eq!(
            read_output(None, &stdout, b""),
            Ended::Broke {
                session: Some("ses_1".into()),
                message: "This model does not exist (provider.invalid-request)".into()
            }
        );
        let Ended::Broke { session, message } =
            read_output(Some("old"), b"", b"Error: unknown flag --bad\n")
        else {
            panic!("not broken");
        };
        assert_eq!(session.as_deref(), Some("old"));
        assert!(message.contains("unknown flag"), "{message}");
    }

    #[test]
    fn the_command_resumes_the_session_with_a_private_server_and_the_settings() {
        let launcher = Launcher {
            program: "kindric-accounts".into(),
            args: vec!["run".into(), "oc".into()],
            env_remove: Vec::new(),
        };
        let writable = Path::new("/w");
        let shell = Path::new("/k/flow-shell");
        let command = command(
            &launcher,
            Some(shell),
            Path::new("/w/sub"),
            writable,
            Some("ses_1"),
        );
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "run",
                "oc",
                "run",
                "--standalone",
                "--format",
                "json",
                "--session",
                "ses_1"
            ]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/w/sub")));
        let settings = settings(writable, Some(shell));
        let env = |wanted: &str| {
            command
                .get_envs()
                .find(|(name, _)| *name == wanted)
                .and_then(|(_, value)| value?.to_str())
        };
        assert_eq!(env(CONFIG_VARIABLE), Some(settings.as_str()));
        assert_eq!(env(FOLDER_VARIABLE), Some("/w"));
        let fresh = super::command(&launcher, None, writable, writable, None);
        assert_eq!(fresh.get_args().count(), 6);
    }

    #[test]
    fn the_settings_hold_files_to_the_worktree_and_commands_to_the_sandbox() {
        let read = |shell| -> Value {
            serde_json::from_str(&settings(Path::new("/runs/a b/"), shell)).unwrap()
        };
        let sandboxed = read(Some(Path::new("/k/flow-shell")));
        let permission = &sandboxed["permission"];
        assert_eq!(permission["*"], "allow");
        assert_eq!(permission["question"], "deny");
        assert_eq!(
            permission["external_directory"],
            json!({"*": "deny", "/runs/a b/*": "allow"})
        );
        assert_eq!(sandboxed["shell"], "/k/flow-shell");
        assert!(permission.get("shell").is_none());
        // Without a sandbox, no command.
        let denied = read(None);
        assert!(denied.get("shell").is_none());
        assert_eq!(denied["permission"]["shell"], "deny");
        assert_eq!(denied["permission"]["bash"], "deny");
    }

    #[cfg(unix)]
    #[test]
    fn a_turn_sends_the_message_on_stdin_and_reads_the_events() {
        let folder =
            std::env::temp_dir().join(format!("kindric-flows-opencode-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Stands for OpenCode: keeps what it read and its settings, answers in its format.
        let script = format!(
            r#"cat > message.txt; printf %s "${CONFIG_VARIABLE}" > settings.json; printf '%s\n' '{}' '{}'"#,
            text("m", "ok"),
            finish("stop")
        );
        let launcher = Launcher {
            program: "sh".into(),
            args: vec!["-c".into(), script.into(), "opencode".into()],
            env_remove: Vec::new(),
        };
        let message = "-- line one\n```json\n{}\n```";
        assert_eq!(
            turn(
                &launcher,
                None,
                &folder,
                &folder,
                None,
                message,
                &Stop::default()
            ),
            Ended::Replied {
                session: "ses_1".into(),
                reply: "ok".into()
            }
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("message.txt")).unwrap(),
            message
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("settings.json")).unwrap(),
            settings(&folder, None)
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_turn_retried_too_long_is_stopped() {
        let folder = std::env::temp_dir().join(format!(
            "kindric-flows-opencode-stop-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        // Retries like OpenCode on a 429, then would hang.
        let retry = event(
            "retry",
            r#","attempt":5,"error":{"type":"provider.rate-limit","message":"Rate limit reached","status":429}"#,
        );
        let launcher = Launcher {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!("cat > /dev/null; printf '%s\\n' '{retry}'; exec sleep 60").into(),
            ],
            env_remove: Vec::new(),
        };
        let started = std::time::Instant::now();
        assert!(matches!(
            turn(&launcher, None, &folder, &folder, None, "go", &Stop::default()),
            Ended::Limited { session: Some(s), .. } if s == "ses_1"
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_sandboxed_shell_that_is_not_there_stops_the_turn() {
        // Would answer, if it were started.
        let launcher = Launcher {
            program: "true".into(),
            args: Vec::new(),
            env_remove: Vec::new(),
        };
        let folder = std::env::temp_dir();
        let shell = folder.join("kindric-flows-no-such-shell");
        assert!(matches!(
            turn(&launcher, Some(&shell), &folder, &folder, None, "go", &Stop::default()),
            Ended::Broke { message, .. } if message.contains("kindric-flows-no-such-shell")
        ));
    }

    #[test]
    fn a_program_that_is_not_there_breaks_the_turn() {
        let launcher = Launcher {
            program: "kindric-no-such-opencode".into(),
            args: Vec::new(),
            env_remove: Vec::new(),
        };
        let folder = std::env::temp_dir();
        assert!(matches!(
            turn(&launcher, None, &folder, &folder, Some("ses_1"), "go", &Stop::default()),
            Ended::Broke { session: Some(s), message } if s == "ses_1" && message.contains("could not start")
        ));
    }
}
