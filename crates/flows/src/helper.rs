//! The helper of a blueprint: an agent that changes the blueprint with the user, from the panel
//! of the editor, and never launches it.
//!
//! It works in its own folder, `<root>/helpers/<id>/`, on `blueprint.json`: kindric writes the
//! blueprint there before each turn, and while the turn goes, each version of the file that reads
//! as a blueprint is saved as the blueprint, so the editor follows. The agent runs as an agent
//! node does (sandbox, writing only in its folder, marked as a workflow's agent so that it cannot
//! start a run), and checks the file with `kindric flow-check`. After the turn kindric checks it
//! too, and tells the agent what is wrong at the next one. Its session is resumed from one message
//! to the next on the same account; another account starts another session.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agent::Ended;
use crate::blueprint::Blueprint;
use crate::check::{Problem, check};
use crate::exec::hide_console;
use crate::files;
use crate::stop::Stop;
use crate::store;

/// The file the helper changes, in its folder.
pub const FILE: &str = "blueprint.json";
/// The talk with the helper, in its folder.
const STATE: &str = "helper.json";
/// Held by the process while a turn goes.
const LOCK: &str = "turn.lock";
/// Written by whoever wants the turn stopped.
const STOP: &str = "stop";
/// How often the file is looked at while the turn goes.
const LOOK: Duration = Duration::from_millis(300);
/// How long a lock held is tried again before it is taken as a turn going: a process started
/// meanwhile by another thread holds it until it runs its program.
const LOCK_GRACE: Duration = Duration::from_secs(1);

/// The folder of the helper of blueprint `id`.
pub fn folder(root: &Path, id: &str) -> io::Result<PathBuf> {
    if !crate::blueprint::is_valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("« {id} » is not the id of a blueprint"),
        ));
    }
    Ok(root.join("helpers").join(id))
}

/// Who said a message of the talk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    User,
    Helper,
    /// What kindric tells of the turn: the account's limit, an agent that broke.
    Kindric,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub from: Speaker,
    pub text: String,
    /// Seconds since 1970.
    pub at: i64,
}

/// The talk with the helper of a blueprint, kept in its folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// The account of the session: the session goes on only on this one.
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// What kindric found wrong after the last turn, told to the helper at the next one.
    #[serde(default)]
    pub problems: Vec<String>,
}

/// The talk with the helper of `id`; an empty one when it never spoke.
pub fn talk(root: &Path, id: &str) -> io::Result<Talk> {
    let file = folder(root, id)?.join(STATE);
    if !file.exists() {
        return Ok(Talk::default());
    }
    files::read_json(&file, "the talk with a helper")
}

fn save_talk(dir: &Path, talk: &Talk) -> io::Result<()> {
    files::write_json(&dir.join(STATE), talk)
}

/// Whether the helper of `id` is taking a turn: its process holds the lock.
pub fn is_working(root: &Path, id: &str) -> bool {
    let Ok(dir) = folder(root, id) else {
        return false;
    };
    let Ok(file) = File::open(dir.join(LOCK)) else {
        return false;
    };
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

/// Takes the lock of `file`; false when a turn holds it.
fn take_lock(file: &File) -> io::Result<bool> {
    let tries = LOCK_GRACE.as_millis() / 50;
    for _ in 0..tries {
        match file.try_lock() {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Ok(false)
}

/// Asks the turn of the helper of `id` to stop; nothing when none goes.
pub fn ask_stop(root: &Path, id: &str) -> io::Result<()> {
    if !is_working(root, id) {
        return Ok(());
    }
    let file = folder(root, id)?.join(STOP);
    fs::write(&file, b"").map_err(|error| files::failed("write", &file, error))
}

/// Forgets the talk: the next message starts a new session.
pub fn forget(root: &Path, id: &str) -> io::Result<()> {
    let dir = folder(root, id)?;
    // Held until the talk is gone: no turn starts meanwhile.
    let lock = match File::open(dir.join(LOCK)) {
        Ok(lock) => Some(lock),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(files::failed("open", &dir.join(LOCK), error)),
    };
    if let Some(lock) = &lock
        && !take_lock(lock)?
    {
        return Err(io::Error::other(
            "the helper is answering: stop it before starting again",
        ));
    }
    let file = dir.join(STATE);
    if file.exists() {
        files::remove(&file)?;
    }
    Ok(())
}

/// `kindric flow-helper <id> <account>`, the message to write on its stdin: in a process group of
/// its own and with no console window, it goes on when the window that started it closes.
pub fn command(kindric: &Path, id: &str, account: &str) -> Command {
    let mut command = Command::new(kindric);
    command
        .args(["flow-helper", id, account])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::stop::own_group(&mut command);
    hide_console(&mut command);
    command
}

/// Takes the agent's turn: in the folder, resuming the session, with the message.
pub type Agent<'a> = dyn Fn(&Path, Option<&str>, &str, &Stop) -> Ended + 'a;

/// What a turn needs from whoever knows the accounts and the agents.
pub struct Turn<'a> {
    pub root: &'a Path,
    pub id: &'a str,
    pub account: &'a str,
    /// What the user said.
    pub text: &'a str,
    /// The command line that checks a file: `"<kindric>" flow-check`.
    pub check: &'a str,
    pub now: &'a dyn Fn() -> i64,
    pub agent: &'a Agent<'a>,
}

/// One turn of the helper: what the user said, the agent's answer, the blueprint saved as the
/// agent changes it. Refused while another turn goes.
pub fn take_turn(turn: &Turn<'_>) -> io::Result<()> {
    let dir = folder(turn.root, turn.id)?;
    fs::create_dir_all(&dir).map_err(|error| files::failed("make", &dir, error))?;
    let lock_file = dir.join(LOCK);
    let lock =
        File::create(&lock_file).map_err(|error| files::failed("open", &lock_file, error))?;
    if !take_lock(&lock).map_err(|error| files::failed("lock", &lock_file, error))? {
        return Err(io::Error::other(
            "the helper is already answering: wait for its reply, or stop it",
        ));
    }
    // A stop asked for a turn that is over does not stop this one.
    let _ = fs::remove_file(dir.join(STOP));

    let blueprint = store::load(turn.root, turn.id)?;
    let written = pretty(&blueprint)?;
    let file = dir.join(FILE);
    fs::write(&file, &written).map_err(|error| files::failed("write", &file, error))?;

    let mut talk = talk(turn.root, turn.id)?;
    if talk.account.as_deref() != Some(turn.account) {
        talk.account = Some(turn.account.to_owned());
        talk.session = None;
    }
    let message = message(&blueprint, &talk, turn.text, turn.check);
    talk.messages.push(Message {
        from: Speaker::User,
        text: turn.text.to_owned(),
        at: (turn.now)(),
    });
    save_talk(&dir, &talk)?;

    let stop = Stop::default();
    let done = AtomicBool::new(false);
    let ended = thread::scope(|scope| {
        scope.spawn(|| {
            let mut seen = written.clone();
            while !done.load(Ordering::SeqCst) {
                thread::sleep(LOOK);
                if dir.join(STOP).exists() {
                    stop.ask();
                }
                // A version that cannot be saved now is told after the turn.
                let _ = follow(turn.root, turn.id, &file, &mut seen);
            }
        });
        let ended = (turn.agent)(&dir, talk.session.as_deref(), &message, &stop);
        done.store(true, Ordering::SeqCst);
        ended
    });

    let mut seen = String::new();
    talk.problems = match follow(turn.root, turn.id, &file, &mut seen) {
        Ok(()) => store::load(turn.root, turn.id).map_or_else(
            |error| vec![error.to_string()],
            |blueprint| check(&blueprint).iter().map(line).collect(),
        ),
        Err(error) => vec![error],
    };
    let at = (turn.now)();
    let (from, text) = match ended {
        Ended::Replied { session, reply } => {
            talk.session = Some(session);
            (Speaker::Helper, reply)
        }
        Ended::Limited { session, message } => {
            talk.session = session.or(talk.session);
            (
                Speaker::Kindric,
                format!("The account {} reached its limit: {message}", turn.account),
            )
        }
        Ended::Broke { session, message } => {
            talk.session = session.or(talk.session);
            let message = if stop.is_asked() {
                "Stopped.".to_owned()
            } else {
                message
            };
            (Speaker::Kindric, message)
        }
    };
    talk.messages.push(Message { from, text, at });
    save_talk(&dir, &talk)?;
    let _ = fs::remove_file(dir.join(STOP));
    Ok(())
}

/// Saves the file as the blueprint `id` when it changed since `seen` and reads as a blueprint;
/// says why it does not read as one.
fn follow(root: &Path, id: &str, file: &Path, seen: &mut String) -> Result<(), String> {
    let text =
        fs::read_to_string(file).map_err(|error| format!("{FILE} cannot be read: {error}"))?;
    if text == *seen {
        return Ok(());
    }
    let mut blueprint: Blueprint = serde_json::from_str(&text)
        .map_err(|error| format!("{FILE} is not a blueprint: {error}"))?;
    *seen = text;
    // The file is this blueprint, whatever id it says.
    blueprint.id = id.to_owned();
    if store::load(root, id).ok().as_ref() == Some(&blueprint) {
        return Ok(());
    }
    store::save(root, &blueprint).map_err(|error| format!("the blueprint was not saved: {error}"))
}

fn pretty(blueprint: &Blueprint) -> io::Result<String> {
    serde_json::to_string_pretty(blueprint)
        .map(|text| text + "\n")
        .map_err(|error| io::Error::other(format!("cannot write the blueprint: {error}")))
}

/// A problem on one line, with its node.
fn line(problem: &Problem) -> String {
    match &problem.node {
        Some(node) => format!("node {node}: {}", problem.message),
        None => problem.message.clone(),
    }
}

/// What the agent is told: who it is and how the file is written when its session starts, what
/// kindric found wrong after its last turn, then what the user said.
pub fn message(blueprint: &Blueprint, talk: &Talk, said: &str, check: &str) -> String {
    let mut text = String::new();
    if talk.session.is_none() {
        text.push_str(&format!(
            "You help the user change the kindric workflow « {name} ». It is the file {FILE} in \
             this folder: change that file and nothing else. Each version of it that reads as a \
             blueprint is saved and shown to the user at once. You cannot launch the workflow, and \
             nothing you do here runs it. After a change, run `{check} {FILE}` to see what is wrong \
             with it: a blueprint with problems is kept, but cannot be launched. Reply to the user \
             in a few sentences: what you changed, or what you need to know.\n\n{FORMAT}\n\n",
            name = blueprint.name,
        ));
    } else {
        text.push_str(&format!(
            "{FILE} holds the blueprint as it is now: the user may have changed it, read it again \
             before changing it.\n\n"
        ));
    }
    if !talk.problems.is_empty() {
        text.push_str(&format!("kindric checked {FILE} after your last turn:\n"));
        for problem in &talk.problems {
            text.push_str(&format!("- {problem}\n"));
        }
        text.push('\n');
    }
    text.push_str("The user says:\n");
    text.push_str(said);
    text
}

/// What `kindric flow-check <file>` says of the blueprint in `file`, and whether it can be
/// launched.
pub fn check_file(file: &Path) -> (String, bool) {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) => return (format!("{} cannot be read: {error}", file.display()), false),
    };
    let blueprint: Blueprint = match serde_json::from_str(&text) {
        Ok(blueprint) => blueprint,
        Err(error) => {
            return (
                format!("{} is not a blueprint: {error}", file.display()),
                false,
            );
        }
    };
    let problems = check(&blueprint);
    if problems.is_empty() {
        return (
            "No problem: the blueprint can be launched.".to_owned(),
            true,
        );
    }
    let lines: Vec<String> = problems.iter().map(line).collect();
    (lines.join("\n"), false)
}

/// How a blueprint is written, for the helper. Its example is checked by the tests.
pub const FORMAT: &str = concat!(
    "How a blueprint is written. The run starts at the node of kind start and follows the edges; ",
    "a node runs once the nodes before it are done. Each node gives fields that the nodes after ",
    "it can read: it names them in its \"needs\" ({\"name\", \"optional\"}), and writes them as ",
    "{name} in its texts. {secret.NAME} is a secret of the system's keychain (never in an agent's ",
    "prompt). Ids: lowercase letters, digits, - and _. Field names: lowercase letters, digits and _, ",
    "starting with a letter. x and y place the node on the canvas (about 260 apart).\n",
    "Kinds:\n",
    "- start: \"inputs\" (fields given at launch: {\"name\", \"description\"}), \"schedules\" ",
    "({\"when\": {\"every\": \"week\", \"days\": [\"mon\"…\"sun\"], \"times\": [\"08:00\"]} or ",
    "{\"every\": \"minutes\", \"minutes\": 30}, \"missed\": \"once\" or \"skip\", \"project\": its ",
    "folder, \"account\", \"values\" of the inputs}), \"events\" ({\"on\": \"session_done\" (gives ",
    "input, session, folder, reply) or \"pr_opened\" (gives input, number, title, branch, url), ",
    "\"project\", \"account\", \"values\"}).\n",
    "- agent: \"agent\" (claude_code, codex or open_code), \"account\" (none: the run's), ",
    "\"prompt\", \"gives\" (the fields it ends with: {\"name\", \"description\"}).\n",
    "- command: \"command\", run in the run's worktree; gives exit_code and output.\n",
    "- api: \"method\" (GET, POST, PUT, PATCH, DELETE), \"url\", \"headers\" ({\"name\", ",
    "\"value\"}), \"body\"; gives status and body.\n",
    "- condition: \"test\" {\"field\", \"op\" (equals, not_equals, contains, empty, not_empty), ",
    "\"value\"}; its two edges out have \"branch\": \"yes\" and \"no\". An edge back to an earlier ",
    "node runs it again.\n",
    "- notify: \"heading\", \"body\": a desktop notification.\n",
    "- git: \"commit\" {\"message\"}, \"push\" (true or false), \"pull_request\" {\"title\", ",
    "\"body\"}; gives commit, branch, pr_url and error.\n",
    "Example:\n",
    include_str!("helper-example.json"),
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kindric-helper-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn example() -> Blueprint {
        serde_json::from_str(include_str!("helper-example.json")).unwrap()
    }

    /// The turn's lock is free, at once or after a child process forked by another test, which
    /// holds the descriptors until it runs its program, has done so; says who holds it if not.
    fn assert_not_working(root: &Path, id: &str) {
        for _ in 0..40 {
            if !is_working(root, id) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let lock = folder(root, id).unwrap().join(LOCK);
        let holders = std::process::Command::new("lsof")
            .arg(&lock)
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_else(|error| error.to_string());
        panic!("the turn's lock is still held after 2 s:\n{holders}");
    }

    fn saved(root: &Path) -> Blueprint {
        let mut blueprint = example();
        blueprint.id = "triage".into();
        store::save(root, &blueprint).unwrap();
        blueprint
    }

    #[test]
    fn the_example_of_the_format_can_be_launched() {
        assert_eq!(check(&example()), Vec::new());
    }

    #[test]
    fn the_first_message_says_who_the_helper_is_and_the_next_ones_what_is_wrong() {
        let blueprint = example();
        let first = message(
            &blueprint,
            &Talk::default(),
            "add a test",
            "\"/k\" flow-check",
        );
        assert!(first.contains("« Fix a failing test »"));
        assert!(first.contains("`\"/k\" flow-check blueprint.json`"));
        assert!(first.contains("cannot launch"));
        assert!(first.contains("Example:"));
        assert!(first.ends_with("The user says:\nadd a test"));

        let talk = Talk {
            session: Some("s1".into()),
            problems: vec!["node fix: needs « issue »".into()],
            ..Talk::default()
        };
        let next = message(&blueprint, &talk, "and now?", "k");
        assert!(!next.contains("Example:"));
        assert!(next.contains("read it again"));
        assert!(next.contains("after your last turn:\n- node fix: needs « issue »\n"));
        assert!(next.ends_with("The user says:\nand now?"));
    }

    #[test]
    fn each_version_that_reads_as_a_blueprint_is_saved_under_its_id() {
        let root = temp("follow");
        let blueprint = saved(&root);
        let file = root.join(FILE);
        let mut changed = blueprint.clone();
        changed.id = "something-else".into();
        changed.name = "Renamed".into();
        fs::write(&file, pretty(&changed).unwrap()).unwrap();
        let mut seen = String::new();
        follow(&root, "triage", &file, &mut seen).unwrap();
        let now = store::load(&root, "triage").unwrap();
        assert_eq!(now.name, "Renamed");
        assert_eq!(now.id, "triage");
        assert!(store::load(&root, "something-else").is_err());

        fs::write(&file, "{ \"id\": ").unwrap();
        let error = follow(&root, "triage", &file, &mut seen).unwrap_err();
        assert!(
            error.starts_with("blueprint.json is not a blueprint"),
            "{error}"
        );
        assert_eq!(store::load(&root, "triage").unwrap().name, "Renamed");
    }

    #[test]
    fn a_turn_saves_what_the_agent_wrote_keeps_its_session_and_checks() {
        let root = temp("turn");
        saved(&root);
        let asked: Mutex<Vec<(Option<String>, String)>> = Mutex::new(Vec::new());
        let agent = |dir: &Path, session: Option<&str>, message: &str, _stop: &Stop| {
            asked
                .lock()
                .unwrap()
                .push((session.map(str::to_owned), message.to_owned()));
            let file = dir.join(FILE);
            let mut blueprint: Blueprint =
                serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            blueprint.name = format!("{} again", blueprint.name);
            // A node that needs a field nobody gives: a problem.
            blueprint.nodes[1].needs.push(crate::blueprint::Need {
                name: "nobody_gives_it".into(),
                optional: false,
            });
            fs::write(&file, pretty(&blueprint).unwrap()).unwrap();
            Ended::Replied {
                session: "s1".into(),
                reply: "Done.".into(),
            }
        };
        let turn = Turn {
            root: &root,
            id: "triage",
            account: "lystriq",
            text: "rename it",
            check: "k flow-check",
            now: &|| 7,
            agent: &agent,
        };
        take_turn(&turn).unwrap();
        assert_eq!(
            store::load(&root, "triage").unwrap().name,
            "Fix a failing test again"
        );
        let talk1 = talk(&root, "triage").unwrap();
        assert_eq!(talk1.session.as_deref(), Some("s1"));
        assert_eq!(talk1.account.as_deref(), Some("lystriq"));
        assert_eq!(
            talk1
                .messages
                .iter()
                .map(|m| (m.from, m.text.as_str()))
                .collect::<Vec<_>>(),
            vec![(Speaker::User, "rename it"), (Speaker::Helper, "Done.")]
        );
        assert_eq!(talk1.problems.len(), 1);
        assert!(
            talk1.problems[0].contains("nobody_gives_it"),
            "{:?}",
            talk1.problems
        );
        assert_not_working(&root, "triage");

        take_turn(&Turn {
            text: "again",
            ..turn
        })
        .unwrap();
        let asked = asked.lock().unwrap();
        assert_eq!(asked[1].0.as_deref(), Some("s1"));
        assert!(asked[1].1.contains("nobody_gives_it"));
    }

    #[test]
    fn another_account_starts_another_session() {
        let root = temp("account");
        saved(&root);
        let sessions: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
        let agent = |_dir: &Path, session: Option<&str>, _message: &str, _stop: &Stop| {
            sessions.lock().unwrap().push(session.map(str::to_owned));
            Ended::Replied {
                session: "s".into(),
                reply: "ok".into(),
            }
        };
        let turn = |account| Turn {
            root: &root,
            id: "triage",
            account,
            text: "hi",
            check: "k",
            now: &|| 0,
            agent: &agent,
        };
        take_turn(&turn("a")).unwrap();
        take_turn(&turn("a")).unwrap();
        take_turn(&turn("b")).unwrap();
        assert_eq!(
            *sessions.lock().unwrap(),
            vec![None, Some("s".into()), None]
        );
    }

    #[test]
    fn a_limit_or_a_broken_agent_is_said_by_kindric_and_the_session_kept() {
        let root = temp("limit");
        saved(&root);
        let limited = |_: &Path, _: Option<&str>, _: &str, _: &Stop| Ended::Limited {
            session: None,
            message: "resets at 5".into(),
        };
        let turn = Turn {
            root: &root,
            id: "triage",
            account: "a",
            text: "hi",
            check: "k",
            now: &|| 0,
            agent: &limited,
        };
        take_turn(&turn).unwrap();
        let last = talk(&root, "triage").unwrap().messages.pop().unwrap();
        assert_eq!(last.from, Speaker::Kindric);
        assert_eq!(last.text, "The account a reached its limit: resets at 5");
    }

    #[test]
    fn a_turn_is_refused_while_another_goes_and_can_be_stopped() {
        let root = temp("busy");
        saved(&root);
        let agent = |_dir: &Path, _: Option<&str>, _: &str, stop: &Stop| {
            assert!(is_working(&root, "triage"));
            let busy = Turn {
                root: &root,
                id: "triage",
                account: "a",
                text: "second",
                check: "k",
                now: &|| 0,
                agent: &|_: &Path, _: Option<&str>, _: &str, _: &Stop| unreachable!(),
            };
            let error = take_turn(&busy).unwrap_err();
            assert!(error.to_string().contains("already answering"));
            ask_stop(&root, "triage").unwrap();
            for _ in 0..50 {
                if stop.is_asked() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            assert!(stop.is_asked());
            Ended::Broke {
                session: None,
                message: "killed".into(),
            }
        };
        take_turn(&Turn {
            root: &root,
            id: "triage",
            account: "a",
            text: "first",
            check: "k",
            now: &|| 0,
            agent: &agent,
        })
        .unwrap();
        let last = talk(&root, "triage").unwrap().messages.pop().unwrap();
        assert_eq!(
            (last.from, last.text.as_str()),
            (Speaker::Kindric, "Stopped.")
        );
        assert!(!folder(&root, "triage").unwrap().join(STOP).exists());
    }

    #[test]
    fn forgetting_starts_again_and_a_bad_id_is_refused() {
        let root = temp("forget");
        saved(&root);
        let agent = |_: &Path, _: Option<&str>, _: &str, _: &Stop| Ended::Replied {
            session: "s".into(),
            reply: "ok".into(),
        };
        take_turn(&Turn {
            root: &root,
            id: "triage",
            account: "a",
            text: "hi",
            check: "k",
            now: &|| 0,
            agent: &agent,
        })
        .unwrap();
        forget(&root, "triage").unwrap();
        assert_eq!(talk(&root, "triage").unwrap(), Talk::default());
        assert!(folder(&root, "../x").is_err());
    }

    #[test]
    fn the_helper_runs_as_kindric_flow_helper() {
        let command = command(Path::new("/opt/kindric"), "triage", "lystriq");
        assert_eq!(command.get_program(), "/opt/kindric");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["flow-helper", "triage", "lystriq"]);
    }

    #[test]
    fn the_check_of_a_file_says_what_is_wrong() {
        let root = temp("check");
        let file = root.join("b.json");
        assert!(!check_file(&file).1);
        fs::write(&file, pretty(&example()).unwrap()).unwrap();
        assert_eq!(
            check_file(&file),
            ("No problem: the blueprint can be launched.".into(), true)
        );
        let mut broken = example();
        broken.edges.clear();
        fs::write(&file, pretty(&broken).unwrap()).unwrap();
        let (said, ok) = check_file(&file);
        assert!(!ok);
        assert!(!said.is_empty());
        fs::write(&file, "nope").unwrap();
        assert!(check_file(&file).0.contains("is not a blueprint"));
    }
}
