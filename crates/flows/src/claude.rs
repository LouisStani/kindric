//! Agent nodes run by Claude Code: `claude -p` in the run's folder, with the node's account.
//! The message goes in on stdin, so that its length and its first characters never matter; the
//! last reply comes back as JSON on stdout. `-p` never waits for anyone: it offers no question
//! to the agent and turns every permission it is not given into a refusal the agent reads.
//!
//! The agent may do anything in its run's folder and nothing outside it: Claude Code runs in
//! `bypassPermissions`, its sandbox is required (no sandbox, no turn) and lets shell commands
//! write only in that folder, and `kindric flow-hook` refuses a file written elsewhere by the
//! tools the sandbox does not hold (Write, Edit). The account's own hooks still apply.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::exec::hide_console;

/// How to start Claude Code with an account, given by whoever knows the accounts: its program,
/// the arguments before Claude Code's own, the variables to take away, and the command line of
/// `kindric flow-hook` (`"<kindric>" flow-hook`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env_remove: Vec<OsString>,
    pub hook: String,
}

/// The only permission mode of an agent node: nothing to grant, as no one would answer.
pub const PERMISSION_MODE: &str = "bypassPermissions";

/// The variable that tells `kindric flow-hook` the folder the agent may write in.
pub const FOLDER_VARIABLE: &str = "KINDRIC_FLOW_FOLDER";

/// The tools of Claude Code that write the file they name, outside the sandbox.
const FILE_WRITERS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The settings added for an agent node: the sandbox, required, writing only in `writable`, and
/// `hook` before each file written.
pub fn settings(writable: &Path, hook: &str) -> String {
    serde_json::json!({
        "sandbox": {
            "enabled": true,
            "failIfUnavailable": true,
            "allowUnsandboxedCommands": false,
            "filesystem": { "allowWrite": [writable.to_string_lossy()] },
        },
        "hooks": { "PreToolUse": [{
            "matcher": FILE_WRITERS.join("|"),
            "hooks": [{ "type": "command", "command": hook }],
        }] },
    })
    .to_string()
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

/// `claude -p` in `folder`, writing only in `writable` (the run's worktree, which holds
/// `folder`), resuming `session` when there is one.
pub fn command(
    launcher: &Launcher,
    folder: &Path,
    writable: &Path,
    session: Option<&str>,
) -> Command {
    let mut command = Command::new(&launcher.program);
    command.args(&launcher.args).args([
        "-p",
        "--output-format",
        "json",
        "--permission-mode",
        PERMISSION_MODE,
        "--settings",
        &settings(writable, &launcher.hook),
    ]);
    if let Some(session) = session {
        command.args(["--resume", session]);
    }
    for variable in &launcher.env_remove {
        command.env_remove(variable);
    }
    command
        .env(FOLDER_VARIABLE, writable)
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
    writable: &Path,
    session: Option<&str>,
    message: &str,
) -> Ended {
    let broke = |message: String| Ended::Broke {
        session: session.map(str::to_owned),
        message,
    };
    let mut child = match command(launcher, folder, writable, session).spawn() {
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

/// Why the tool call `input` (Claude Code's hook input) is refused: a file written outside
/// `writable`.
pub fn refusal(input: &Value, writable: &Path) -> Option<String> {
    let tool = input.get("tool_name")?.as_str()?;
    if !FILE_WRITERS.contains(&tool) {
        return None;
    }
    let tool_input = input.get("tool_input")?;
    let file = tool_input
        .get("file_path")
        .or_else(|| tool_input.get("notebook_path"))
        .and_then(Value::as_str)?;
    let base = input
        .get("cwd")
        .and_then(Value::as_str)
        .map_or_else(|| writable.to_path_buf(), PathBuf::from);
    let target = resolved(&base.join(file));
    if target.starts_with(resolved(writable)) {
        return None;
    }
    Some(format!(
        "{} is outside this workflow run's folder {}: write only there.",
        target.display(),
        writable.display()
    ))
}

/// `path` with `.` and `..` taken away and its longest existing part through its links.
fn resolved(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            other => plain.push(other),
        }
    }
    let mut rest = Vec::new();
    let mut existing = plain.as_path();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |path, part| path.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return plain,
        }
    }
}

/// What `kindric flow-hook` answers to `input` for an agent that may write only in
/// `writable`: a refusal in Claude Code's form, or nothing. Input it cannot read is refused, so
/// that a write is never let through by mistake.
pub fn hook_answer(input: &str, writable: &Path) -> Option<String> {
    let reason = match serde_json::from_str::<Value>(input) {
        Ok(input) => refusal(&input, writable)?,
        Err(error) => format!("kindric flow-hook could not read what Claude Code sent: {error}"),
    };
    let answer = serde_json::json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason } });
    Some(answer.to_string())
}

/// `kindric flow-hook`: Claude Code's PreToolUse hook in agent nodes. Out of a workflow run (no
/// `KINDRIC_FLOW_FOLDER`), it answers nothing.
pub fn run_hook() {
    let Some(writable) = std::env::var_os(FOLDER_VARIABLE) else {
        return;
    };
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        input = format!("not text: {error}");
    }
    if let Some(answer) = hook_answer(&input, Path::new(&writable)) {
        println!("{answer}");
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
            hook: "\"k\" flow-hook".into(),
        };
        let command = command(
            &launcher,
            Path::new("/w/sub"),
            Path::new("/w"),
            Some("e4a8"),
        );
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
                "bypassPermissions",
                "--settings",
                &settings(Path::new("/w"), "\"k\" flow-hook"),
                "--resume",
                "e4a8"
            ]
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == FOLDER_VARIABLE
                    && value == Some(Path::new("/w").as_os_str()))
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
            hook: String::new(),
        };
        let message = "-- line one\n```json\n{}\n```";
        assert_eq!(
            turn(&launcher, &folder, &folder, None, message),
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
            "-p --output-format json --permission-mode bypassPermissions --settings ".to_owned()
                + &settings(&folder, "")
                + "\n"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_program_that_is_not_there_breaks_the_turn() {
        let launcher = Launcher {
            program: "kindric-no-such-program".into(),
            args: Vec::new(),
            env_remove: Vec::new(),
            hook: String::new(),
        };
        let temp = std::env::temp_dir();
        let ended = turn(&launcher, &temp, &temp, Some("s"), "hi");
        assert!(
            matches!(&ended, Ended::Broke { session: Some(s), message } if s == "s" && message.contains("could not start")),
            "{ended:?}"
        );
    }

    #[test]
    fn the_settings_require_the_sandbox_and_hook_file_writes() {
        let settings: Value =
            serde_json::from_str(&settings(Path::new("/w"), "\"k\" flow-hook")).unwrap();
        assert_eq!(settings["sandbox"]["enabled"], true);
        assert_eq!(settings["sandbox"]["failIfUnavailable"], true);
        assert_eq!(settings["sandbox"]["allowUnsandboxedCommands"], false);
        assert_eq!(settings["sandbox"]["filesystem"]["allowWrite"][0], "/w");
        let hook = &settings["hooks"]["PreToolUse"][0];
        assert_eq!(hook["matcher"], "Write|Edit|MultiEdit|NotebookEdit");
        assert_eq!(hook["hooks"][0]["command"], "\"k\" flow-hook");
    }

    #[test]
    fn a_file_written_outside_the_run_is_refused() {
        let root = std::env::temp_dir().join(format!("kindric-flows-hook-{}", std::process::id()));
        let writable = root.join("run");
        std::fs::create_dir_all(writable.join("sub")).unwrap();
        let cwd = writable.join("sub");
        let write = |tool: &str, file: &Path| {
            serde_json::json!({ "tool_name": tool, "cwd": cwd,
                "tool_input": { "file_path": file, "content": "x" } })
        };
        for inside in [
            cwd.join("new.txt"),
            writable.join("a/b.txt"),
            PathBuf::from("c.txt"),
        ] {
            assert_eq!(
                refusal(&write("Write", &inside), &writable),
                None,
                "{inside:?}"
            );
        }
        for outside in [
            root.join("other.txt"),
            PathBuf::from("../../other.txt"),
            cwd.join("../../run-2/x.txt"),
        ] {
            let reason = refusal(&write("Edit", &outside), &writable);
            assert!(
                reason.is_some_and(|reason| reason.contains("outside")),
                "{outside:?}"
            );
        }
        let notebook = serde_json::json!({ "tool_name": "NotebookEdit",
            "tool_input": { "notebook_path": root.join("n.ipynb") } });
        assert!(refusal(&notebook, &writable).is_some());
        assert_eq!(refusal(&write("Bash", &root.join("x")), &writable), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, writable.join("out")).unwrap();
            assert!(refusal(&write("Write", &writable.join("out/x.txt")), &writable).is_some());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_hook_answers_in_claude_codes_form_and_refuses_what_it_cannot_read() {
        let writable = std::env::temp_dir();
        let outside = serde_json::json!({ "tool_name": "Write",
            "tool_input": { "file_path": writable.parent().unwrap_or(&writable).join("kindric-x") } });
        let answer: Value =
            serde_json::from_str(&hook_answer(&outside.to_string(), &writable).unwrap()).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        let inside = serde_json::json!({ "tool_name": "Write",
            "tool_input": { "file_path": writable.join("kindric-x") } });
        assert_eq!(hook_answer(&inside.to_string(), &writable), None);
        assert!(hook_answer("not json", &writable).is_some());
    }
}
