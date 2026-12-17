mod app;
mod flow_service;
mod keys;
mod layout;
mod new_session;
mod pane;
mod picker;
mod render;
mod ui;

use std::io::{self, stdout};
use std::iter;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Sender};
use std::thread;

use alacritty_terminal::event::Event as TermEvent;
use kindric_core::launcher::Launched;
use kindric_core::{accounts, mcp, refresher};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use ratatui::crossterm::execute;
use ratatui::layout::Rect;

use crate::app::{App, Flow};
use crate::pane::PaneKey;

const USAGE: &str = "usage: kindric [mcp [--account <name>] | unread | wait-message | away-hook | permission-hook | artifact-check | question-check | task-check | guard-hook | rule check [<folder>] | flow-service | flow-hook | flow-shell -c <command> | flow-helper <blueprint> <account> | flow-check <file> | overview-start | manage-start | ask <question> <context> | away done <session id> | away blocked <session id> <what you need> | --version]";

pub enum AppEvent {
    Input(Event),
    InputFailed(io::Error),
    Term(PaneKey, TermEvent),
    Snapshot(refresher::Update),
    Created(Result<(String, Launched), String>),
}

/// The hooks kindric gives the sessions kindric-accounts starts. A workflow's agent node gets them
/// too, through its account, and they do nothing there: it asks no one and waits for no one. The
/// guard stays, for git alone: a node of the workflow commits, not its agents.
const SESSION_HOOKS: [&str; 9] = [
    "unread",
    "wait-message",
    "away-hook",
    "permission-hook",
    "artifact-check",
    "task-check",
    "question-check",
    "overview-start",
    "manage-start",
];

/// Whether `args` run a session's hook that does nothing for a workflow's agent node.
fn quiet(args: &[String], in_an_agent_node: bool) -> bool {
    in_an_agent_node && args.len() == 1 && SESSION_HOOKS.contains(&args[0].as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if quiet(&args, kindric_flows::agent::in_an_agent_node()) {
        return ExitCode::SUCCESS;
    }
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => run_ui(),
        ["mcp"] => mcp::run(None),
        // As kindric-accounts declares it in a Codex account, which names the session in each call.
        ["mcp", "--account", account] => mcp::run(Some(account)),
        // The hook of the sessions kindric-accounts starts: tells a session of its unread messages.
        ["unread"] => {
            kindric_core::mailbox::run_unread_hook();
            Ok(())
        },
        // The Stop and SessionStart hook of the sessions kindric-accounts starts, run in the background:
        // wakes a session at rest when a message asks it to. Claude Code gives the session the error
        // output of exit code 2.
        ["wait-message"] => {
            if let Some(notice) = kindric_core::wake::run_wait_hook() {
                eprintln!("{notice}");
                return ExitCode::from(2);
            }
            Ok(())
        },
        // The Stop hook of the sessions kindric-accounts starts: keeps one working while the user is away.
        ["away-hook"] => {
            kindric_core::away::run_away_hook();
            Ok(())
        },
        // The PermissionRequest hook of the sessions kindric-accounts starts: the question is also
        // put in kindric's overview, and the user's answer there given to Claude Code.
        ["permission-hook"] => {
            kindric_core::permission::run_hook();
            Ok(())
        },
        // The Stop hook of the sessions kindric-accounts starts: asks once per turn to keep for the
        // user the pages and images the turn made, when it kept none.
        ["artifact-check"] => {
            kindric_core::turn_files::run_hook();
            Ok(())
        },
        // The PreToolUse hook of the sessions kindric-accounts starts: a long turn makes its task
        // list, which kindric's page shows.
        ["task-check"] => {
            kindric_core::task_list::run_hook();
            Ok(())
        },
        // The PreToolUse and UserPromptSubmit hook of the sessions kindric-accounts starts: refuses what
        // a rule of the user forbids and a program can tell (environment, decisions, git that writes,
        // model servers, the rules of regles-hooks.toml), and reminds a session of the rules that fit
        // the user's message.
        ["guard-hook"] => {
            kindric_core::guard::run_hook(kindric_flows::agent::in_an_agent_node());
            Ok(())
        },
        // The rules the user asked for, each with its examples run (rules.rs): exit 1 when one fails.
        ["rule", "check"] => return kindric_core::rules::run_check(None),
        ["rule", "check", folder] => return kindric_core::rules::run_check(Some(std::path::Path::new(folder))),
        // The service of the workflows, with no window: started at login, runs until stopped.
        ["flow-service"] => flow_service::run(),
        // The PreToolUse hook of a workflow's agent nodes: refuses a file written outside the run.
        ["flow-hook"] => {
            kindric_flows::claude::run_hook();
            Ok(())
        },
        // The shell of a workflow's OpenCode agents: runs the command in the run's sandbox.
        ["flow-shell", ..] => return kindric_flows::shell::run(&args[1..]),
        // One turn of a blueprint's helper, with what the user said on stdin.
        ["flow-helper", blueprint, account] => flow_service::run_helper(blueprint, account),
        // What is wrong with a blueprint file: the helper's check.
        ["flow-check", file] => return flow_service::run_check(std::path::Path::new(file)),
        // The Stop hook of the sessions kindric-accounts starts: a question the reply asks, as
        // Claude Code classed the turn, goes to the overview.
        ["question-check"] => {
            kindric_core::turn_question::run_hook();
            Ok(())
        },
        // The SessionStart hook of the sessions kindric-accounts starts: how to ask the user.
        ["overview-start"] => {
            println!("{}", kindric_core::overview::START);
            Ok(())
        },
        // The SessionStart hook of the sessions that can add through kindric: how they add.
        ["manage-start"] => {
            println!("{}", kindric_core::session_add::MANAGE);
            Ok(())
        },
        // Run by a session that needs the user to decide something: it goes on meanwhile.
        ["ask", question, context] => kindric_core::overview::run_ask(question, context).map_err(io::Error::other),
        // Run by a session told the user is away, once its task is done: it may stop again.
        ["away", "done", session] => kindric_core::away::default_root().and_then(|root| kindric_core::away::clear(&root, session)),
        // Run by a session told the user is away, once nothing is left that it can do without them:
        // what it needs goes to the overview, and it may stop until that is answered.
        ["away", "blocked", session, need] => kindric_core::away::run_blocked(session, need).map_err(io::Error::other),
        ["--version" | "-V"] => {
            println!("kindric {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        },
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kindric: {error}");
            ExitCode::FAILURE
        },
    }
}

fn run_ui() -> io::Result<()> {
    accounts::check_launcher_version()?;
    let start_dir = std::env::current_dir()?;
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("HOME is not set"))?;
    let result = ratatui::try_init().and_then(|mut terminal| run_loop(&mut terminal, home, start_dir));
    let restored = execute!(stdout(), DisableBracketedPaste).and_then(|()| ratatui::try_restore());
    result.and(restored)
}

fn run_loop(terminal: &mut DefaultTerminal, home: PathBuf, start_dir: PathBuf) -> io::Result<()> {
    execute!(stdout(), EnableBracketedPaste)?;
    let (events, inbox) = mpsc::channel();
    spawn_input_reader(events.clone());
    let publisher = events.clone();
    refresher::spawn(false, move |update| publisher.send(AppEvent::Snapshot(update)).is_ok());
    let size = terminal.size()?;
    let mut app = App::new(events, Rect::new(0, 0, size.width, size.height), home, start_dir);
    loop {
        terminal.draw(|frame| ui::draw(frame, &app))?;
        let first = inbox.recv().map_err(|_| io::Error::other("event channel closed"))?;
        for event in iter::once(first).chain(inbox.try_iter()) {
            match app.handle(event) {
                Flow::Continue => {},
                Flow::Quit => return Ok(()),
                Flow::FullRedraw => terminal.clear()?,
            }
        }
    }
}

fn spawn_input_reader(events: Sender<AppEvent>) {
    thread::spawn(move || {
        loop {
            let message = match event::read() {
                Ok(event) => AppEvent::Input(event),
                Err(error) => AppEvent::InputFailed(error),
            };
            let failed = matches!(message, AppEvent::InputFailed(_));
            if events.send(message).is_err() || failed {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn the_hooks_of_the_sessions_keep_quiet_in_an_agent_node_alone() {
        for hook in SESSION_HOOKS {
            assert!(quiet(&args(&[hook]), true), "{hook} in a node");
            assert!(!quiet(&args(&[hook]), false), "{hook} in a session");
        }
        // The node's own hook and shell, and what a node runs on purpose, still work.
        for words in [&["guard-hook"][..], &["flow-hook"], &["flow-shell", "-c", "ls"], &["mcp"], &["ask", "q", "c"], &[]] {
            assert!(!quiet(&args(words), true), "{words:?}");
        }
        // Every hook a session gets is in the list.
        for hook in USAGE.split(['[', '|', ']']).map(str::trim).filter(|word| word.ends_with("-hook") || word.ends_with("-check") || word.ends_with("-start")) {
            assert!(SESSION_HOOKS.contains(&hook) || ["flow-hook", "guard-hook"].contains(&hook), "{hook} is not in SESSION_HOOKS");
        }
    }
}
