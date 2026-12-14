//! `kindric flow-service`: the service of the workflows on this computer, with no window. It takes
//! the workflows of kindric 1.0 into blueprints, then moves the runs on (see
//! `kindric_flows::service`) with the accounts of kindric-accounts, git, the keychain and the
//! desktop's notifications. One runs at a time: a second one stops at once.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::tz::TimeZone;
use kindric_accounts::agent::{self as account_agent, Agent as AccountAgent};
use kindric_accounts::secrets::{SystemVault, Vault};
use kindric_accounts::usage::{self, Usage};
use kindric_accounts::{Paths, launch, registry};
use kindric_core::accounts::{SessionInfo, SessionState};
use kindric_core::refresher::{self, Update};
use kindric_core::worktrees::{self, StartAt};
use kindric_core::{accounts, images, mailbox};
use kindric_flows::agent::{Ended, Launcher};
use kindric_flows::blueprint::Agent;
use kindric_flows::event::{self, PullRequest, SessionTurn};
use kindric_flows::launch::Told;
use kindric_flows::runs::{Run, Worktree};
use kindric_flows::service::{Service, World};
use kindric_flows::step::Turn;
use kindric_flows::stop::Stop;
use kindric_flows::{claude, codex, exec, helper, legacy, notify, opencode, shell, store};
use serde::Deserialize;

/// How long the service sleeps between two passes when no step ends: the schedules are read to
/// the minute.
const PASS: Duration = Duration::from_secs(20);

/// GitHub's command, asked for the pull requests of the projects that workflows listen to.
const GH_PROGRAM: &str = "gh";

/// The program that starts an agent with an account.
const ACCOUNTS_PROGRAM: &str = "kindric-accounts";

/// Runs the service until it is stopped.
pub fn run() -> io::Result<()> {
    let paths = accounts::paths()?;
    let data_dir = mailbox::data_dir()?;
    let root = store::root(&data_dir);
    fs::create_dir_all(&root)
        .map_err(|error| io::Error::other(format!("cannot make {}: {error}", root.display())))?;
    let _lock = lock(&root)?;
    for line in import_lines(legacy::import(&data_dir, &|account| agent_of(&paths, account))) {
        eprintln!("kindric flow-service: {line}");
    }
    let kindric = std::env::current_exe()
        .map_err(|error| io::Error::other(format!("cannot tell where kindric is: {error}")))?;
    let shell = envelope(&root, &kindric);
    let world = System { paths, data_dir, hook: hook_command(&kindric), shell, watch: Mutex::new(None) };
    let mut service = Service::new(root, Arc::new(world));
    let mut told = HashSet::new();
    loop {
        let problems = service.tick();
        for problem in new_problems(&mut told, problems) {
            eprintln!("kindric flow-service: {problem}");
        }
        service.wait(PASS);
    }
}

/// Holds `<root>/service.lock` for as long as the file lives.
fn lock(root: &Path) -> io::Result<File> {
    let path = root.join("service.lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| io::Error::other(format!("cannot open {}: {error}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(io::Error::other(
            "the service of the workflows runs already: stop it before starting another",
        )),
        Err(TryLockError::Error(error)) => {
            Err(io::Error::other(format!("cannot lock {}: {error}", path.display())))
        },
    }
}

/// What to log of the 1.0 workflows taken.
fn import_lines(imported: io::Result<Vec<legacy::Imported>>) -> Vec<String> {
    match imported {
        Ok(imported) => imported
            .into_iter()
            .map(|file| match (file.blueprint, file.problem) {
                (_, Some(problem)) => format!("the workflow {} of kindric 1.0 was not taken: {problem}", file.file),
                (Some(blueprint), None) => format!("the workflow {} of kindric 1.0 is now the blueprint {blueprint}", file.file),
                (None, None) => format!("the workflow {} of kindric 1.0 was looked at", file.file),
            })
            .collect(),
        Err(error) => vec![format!("the workflows of kindric 1.0 were not taken: {error}")],
    }
}

/// The problems of a pass not logged at the last one: a problem that lasts is logged once.
fn new_problems(told: &mut HashSet<String>, problems: Vec<String>) -> Vec<String> {
    let new = problems.iter().filter(|problem| !told.contains(*problem)).cloned().collect();
    *told = problems.into_iter().collect();
    new
}

/// The script OpenCode's agents take as their shell, written in `<root>/bin`; none where no
/// sandbox can hold it.
fn envelope(root: &Path, kindric: &Path) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        match shell::write_envelope(&root.join("bin"), kindric) {
            Ok(path) => Some(path),
            Err(error) => {
                eprintln!("kindric flow-service: {error}");
                None
            },
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (root, kindric, shell::ENVELOPE);
        None
    }
}

/// The command line of the hook of Claude Code's agents.
fn hook_command(kindric: &Path) -> String {
    format!("\"{}\" flow-hook", kindric.display())
}

fn flow_agent(agent: AccountAgent) -> Agent {
    match agent {
        AccountAgent::ClaudeCode => Agent::ClaudeCode,
        AccountAgent::Codex => Agent::Codex,
        AccountAgent::OpenCode => Agent::OpenCode,
    }
}

/// The program of a registered account; none for an account kindric-accounts does not have.
fn agent_of(paths: &Paths, account: &str) -> Option<Agent> {
    if !registry::account_exists(paths, account).unwrap_or(false) {
        return None;
    }
    account_agent::read(&paths.account_dir(account)).ok().map(flow_agent)
}

/// Seconds since 1970.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// What starts an agent with an account: the accounts, the hook of Claude Code's agents, the shell
/// of OpenCode's.
struct Agents<'a> {
    paths: &'a Paths,
    hook: &'a str,
    shell: Option<&'a Path>,
}

impl Agents<'_> {
    /// One turn of the agent of `account` in `folder`, writing only in `writable`.
    fn turn(&self, account: &str, folder: &Path, writable: &Path, session: Option<&str>, message: &str, stop: &Stop) -> Ended {
        let claude_path = || launch::require_claude().map_err(|error| error.to_string());
        let (agent, launcher) = match launcher_for(self.paths, account, claude_path) {
            Ok(found) => found,
            Err(message) => return Ended::Broke { session: session.map(str::to_owned), message },
        };
        match agent {
            Agent::ClaudeCode => claude::turn(&launcher, self.hook, folder, writable, session, message, stop),
            Agent::Codex => codex::turn(&launcher, folder, writable, session, message, stop),
            Agent::OpenCode => opencode::turn(&launcher, self.shell, folder, writable, session, message, stop),
        }
    }
}

/// `kindric flow-helper <blueprint> <account>`: one turn of the blueprint's helper on the account,
/// with what the user said on stdin. The editor's panel starts it and reads the talk it keeps.
pub fn run_helper(id: &str, account: &str) -> io::Result<()> {
    let mut said = String::new();
    io::stdin().read_to_string(&mut said)?;
    let said = said.trim();
    if said.is_empty() {
        return Err(io::Error::other("nothing to say to the helper: write the message on stdin"));
    }
    let paths = accounts::paths()?;
    let root = store::root(&mailbox::data_dir()?);
    let kindric = std::env::current_exe()
        .map_err(|error| io::Error::other(format!("cannot tell where kindric is: {error}")))?;
    let shell = envelope(&root, &kindric);
    let hook = hook_command(&kindric);
    let agents = Agents { paths: &paths, hook: &hook, shell: shell.as_deref() };
    let agent = |folder: &Path, session: Option<&str>, message: &str, stop: &Stop| {
        agents.turn(account, folder, folder, session, message, stop)
    };
    let check = format!("\"{}\" flow-check", kindric.display());
    helper::take_turn(&helper::Turn { root: &root, id, account, text: said, check: &check, now: &now, agent: &agent })
}

/// `kindric flow-check <file>`: what is wrong with the blueprint in `file`; fails when it cannot be
/// launched.
pub fn run_check(file: &Path) -> ExitCode {
    let (said, launchable) = helper::check_file(file);
    println!("{said}");
    if launchable { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// How to start the agent of `account`: through kindric-accounts, or as Claude Code's own
/// configuration for the implicit `default`. The account's program is the one that runs.
fn launcher_for(paths: &Paths, account: &str, claude: impl FnOnce() -> Result<PathBuf, String>) -> Result<(Agent, Launcher), String> {
    let implicit = accounts::is_implicit(paths, account).map_err(|error| format!("cannot read the accounts: {error}"))?;
    if implicit {
        let launcher = Launcher {
            program: claude()?.into_os_string(),
            args: Vec::new(),
            env_remove: accounts::default_removed_env().into_iter().map(OsString::from).collect(),
        };
        return Ok((Agent::ClaudeCode, launcher));
    }
    let agent = agent_of(paths, account).ok_or_else(|| {
        format!("No account « {account} » in kindric-accounts: launch the workflow with another account, or add this one.")
    })?;
    let launcher = Launcher {
        program: ACCOUNTS_PROGRAM.into(),
        args: vec!["run".into(), account.into()],
        env_remove: Vec::new(),
    };
    Ok((agent, launcher))
}

/// When the limit the account reached resets: the week's when it is used up, else the five
/// hours'. None when the figures do not tell.
fn reset_from(usage: &Usage, now: i64) -> Option<i64> {
    let full = |window: Option<&usage::Window>| usage::percent(window, now) >= 100.0;
    let window = if full(usage.seven_day.as_ref()) { usage.seven_day } else { usage.five_hour };
    window.and_then(|window| window.resets_at)
}

/// The entries of `projects.json` the service reads: where each project is, and the account its
/// sessions were last started on.
#[derive(Deserialize)]
struct ProjectEntry {
    directory: PathBuf,
    #[serde(default)]
    account: Option<String>,
}

/// The account of the project that holds `directory` (the deepest one), from the text of
/// `projects.json`.
fn account_in_projects(text: &str, directory: &Path) -> Option<String> {
    let projects: Vec<ProjectEntry> = serde_json::from_str(text).ok()?;
    projects
        .into_iter()
        .filter(|project| directory.starts_with(&project.directory))
        .max_by_key(|project| project.directory.components().count())
        .and_then(|project| project.account)
}

/// The computer as it is.
struct System {
    paths: Paths,
    data_dir: PathBuf,
    hook: String,
    shell: Option<PathBuf>,
    /// The sessions, watched while a blueprint listens to the turns they finish.
    watch: Mutex<Option<Watch>>,
}

/// The lists of sessions kindric's refresher gives, and the last one read.
struct Watch {
    updates: Receiver<Update>,
    /// With whether `default` is Claude Code's own configuration.
    sessions: Option<(Vec<SessionInfo>, bool)>,
}

/// The sessions of `after` that finished a turn since `before`: working, or waiting for an answer,
/// then at rest. A session first seen at rest finished nothing here.
fn turns_of(before: &[SessionInfo], after: &[SessionInfo]) -> Vec<SessionInfo> {
    after
        .iter()
        .filter(|session| session.state != SessionState::Working && session.waiting_for.is_none())
        .filter(|session| {
            before.iter().any(|old| {
                old.session_id == session.session_id && (old.state == SessionState::Working || old.waiting_for.is_some())
            })
        })
        .cloned()
        .collect()
}

impl System {
    fn session_turn(&self, session: SessionInfo, implicit_default: bool) -> SessionTurn {
        let dir = accounts::dir_of(&self.paths, &session.account, implicit_default);
        let reply = images::last_reply(session.agent, &dir, &session.session_id);
        let short = session.short_id.as_deref().unwrap_or(&session.session_id);
        SessionTurn {
            key: format!("{}/{short}", session.account),
            folder: PathBuf::from(&session.cwd),
            session_id: session.session_id,
            name: session.name,
            reply,
        }
    }
}

impl World for System {
    fn now(&self) -> i64 {
        now()
    }

    fn time_zone(&self) -> TimeZone {
        TimeZone::system()
    }

    fn turn(&self, turn: &Turn<'_>) -> Ended {
        let Some(account) = turn.account else {
            return Ended::Broke {
                session: turn.session.map(str::to_owned),
                message: "No account to run this agent on: launch the workflow with an account.".into(),
            };
        };
        let agents = Agents { paths: &self.paths, hook: &self.hook, shell: self.shell.as_deref() };
        agents.turn(account, turn.folder, turn.writable, turn.session, turn.message, turn.stop)
    }

    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        notify::show(title, body)
    }

    fn gh(&self) -> &str {
        GH_PROGRAM
    }

    fn reset_of(&self, account: Option<&str>) -> Option<i64> {
        reset_from(&usage::read(&self.paths, account?)?, self.now())
    }

    fn secret(&self, name: &str) -> io::Result<Option<String>> {
        SystemVault.get(&exec::secret_key(name))
    }

    fn add_worktree(
        &self,
        project: &Path,
        path: &Path,
        branch: &str,
        pull_request: Option<&PullRequest>,
    ) -> Result<Option<Worktree>, String> {
        let start = match pull_request {
            Some(pr) => StartAt::PullRequest { number: pr.number, url: &pr.url },
            None => StartAt::Head,
        };
        Ok(worktrees::add(project, path, branch, start)?.map(|added| Worktree {
            path: added.path.to_string_lossy().into_owned(),
            folder: added.folder.to_string_lossy().into_owned(),
            branch: added.branch,
        }))
    }

    fn remove_worktree(&self, run: &Run) -> Result<(), String> {
        let Some(worktree) = &run.worktree else {
            return Ok(());
        };
        worktrees::remove(Path::new(&run.project), Path::new(&worktree.path), &[]).map(|_| ())
    }

    fn project_account(&self, project: &Path) -> Option<String> {
        let remembered = fs::read_to_string(self.data_dir.join("projects.json"))
            .ok()
            .and_then(|text| account_in_projects(&text, project));
        remembered.or_else(|| {
            let registered = registry::list_accounts(&self.paths).unwrap_or_default();
            accounts::with_default(registered, accounts::default_logged_in()).0.into_iter().next()
        })
    }

    fn home(&self) -> Option<PathBuf> {
        self.paths.home().map(Path::to_path_buf)
    }

    fn open_pull_requests(&self, folder: &Path) -> Result<Vec<PullRequest>, String> {
        event::open_pull_requests(GH_PROGRAM, folder)
    }

    fn tell(&self, told: &Told) -> Result<(), String> {
        let message = mailbox::Message {
            from_session: told.from.clone(),
            from_title: told.title.clone(),
            from_account: told.account.clone().unwrap_or_default(),
            sent_at: mailbox::now_secs(),
            text: told.text.clone(),
            // The session waits for it: one at rest reads it at once.
            wake: true,
        };
        mailbox::Mailbox::new(self.data_dir.join("mailbox"))
            .send(&told.session, &message)
            .map_err(|error| error.to_string())
    }

    fn turns_ended(&self, watch: bool) -> Vec<SessionTurn> {
        let mut slot = self.watch.lock().unwrap_or_else(PoisonError::into_inner);
        if !watch {
            // The refresher stops at its next list, which no one takes.
            *slot = None;
            return Vec::new();
        }
        let watching = slot.get_or_insert_with(|| {
            let (sender, updates) = mpsc::channel();
            refresher::spawn(false, move |update| sender.send(update).is_ok());
            Watch { updates, sessions: None }
        });
        let mut ended = Vec::new();
        for update in watching.updates.try_iter() {
            let Ok((snapshot, _)) = update else {
                continue;
            };
            if let Some((before, _)) = &watching.sessions {
                ended.extend(turns_of(before, &snapshot.sessions).into_iter().map(|session| (session, snapshot.implicit_default)));
            }
            watching.sessions = Some((snapshot.sessions, snapshot.implicit_default));
        }
        drop(slot);
        ended.into_iter().map(|(session, implicit_default)| self.session_turn(session, implicit_default)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("kindric-flow-service-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("folder");
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Accounts `cc` (Claude Code, no file), `cx` (Codex) and `oc` (OpenCode) in `folder`.
    fn paths_with_accounts(folder: &Path) -> Paths {
        let paths = Paths::from_roots(folder.join("config"), folder.join("data"), folder.join("home"));
        fs::create_dir_all(&paths.config_dir).expect("config");
        fs::write(paths.registry_file(), "cc\ncx\noc\n").expect("registry");
        for (name, agent) in [("cc", None), ("cx", Some(AccountAgent::Codex)), ("oc", Some(AccountAgent::OpenCode))] {
            let dir = paths.account_dir(name);
            fs::create_dir_all(&dir).expect("account");
            if let Some(agent) = agent {
                account_agent::write(&dir, agent).expect("agent");
            }
        }
        paths
    }

    #[test]
    fn an_account_runs_its_own_program_through_kindric_accounts() {
        let folder = Folder::new("launchers");
        let paths = paths_with_accounts(&folder.0);
        let no_claude = || Err("no claude".to_string());
        for (account, agent) in [("cc", Agent::ClaudeCode), ("cx", Agent::Codex), ("oc", Agent::OpenCode)] {
            let (found, launcher) = launcher_for(&paths, account, no_claude).expect("launcher");
            assert_eq!(found, agent);
            assert_eq!(launcher.program, OsString::from("kindric-accounts"));
            assert_eq!(launcher.args, [OsString::from("run"), OsString::from(account)]);
        }
        let error = launcher_for(&paths, "gone", no_claude).expect_err("unknown");
        assert!(error.contains("No account « gone »"), "{error}");
    }

    #[test]
    fn the_implicit_default_runs_claude_code_with_its_own_configuration() {
        let folder = Folder::new("default");
        let paths = paths_with_accounts(&folder.0);
        let (agent, launcher) = launcher_for(&paths, "default", || Ok(PathBuf::from("/bin/claude"))).expect("launcher");
        assert_eq!(agent, Agent::ClaudeCode);
        assert_eq!(launcher.program, OsString::from("/bin/claude"));
        assert!(launcher.args.is_empty());
        assert!(launcher.env_remove.contains(&OsString::from("CLAUDE_CONFIG_DIR")));
        let error = launcher_for(&paths, "default", || Err("claude not found in PATH".into())).expect_err("no claude");
        assert_eq!(error, "claude not found in PATH");
    }

    #[test]
    fn the_limit_resets_with_the_window_used_up() {
        let window = |used: f64, at: i64| Some(usage::Window { used_percentage: used, resets_at: Some(at) });
        let both = Usage { five_hour: window(100.0, 500), seven_day: window(100.0, 9000), updated_at: 0 };
        assert_eq!(reset_from(&both, 100), Some(9000));
        let hours = Usage { five_hour: window(100.0, 500), seven_day: window(40.0, 9000), updated_at: 0 };
        assert_eq!(reset_from(&hours, 100), Some(500));
        let unknown = Usage { five_hour: None, seven_day: window(40.0, 9000), updated_at: 0 };
        assert_eq!(reset_from(&unknown, 100), None);
    }

    #[test]
    fn a_run_without_an_account_takes_the_one_of_its_deepest_project() {
        let text = r#"[{"name": "dev", "directory": "/home/l/Dev", "account": "work"},
            {"name": "api", "directory": "/home/l/Dev/api", "account": "perso", "theme": "x"},
            {"name": "web", "directory": "/home/l/Dev/web"}]"#;
        assert_eq!(account_in_projects(text, Path::new("/home/l/Dev/api/src")).as_deref(), Some("perso"));
        assert_eq!(account_in_projects(text, Path::new("/home/l/Dev/api2")).as_deref(), Some("work"));
        assert_eq!(account_in_projects(text, Path::new("/home/l/Dev/web")), None);
        assert_eq!(account_in_projects(text, Path::new("/elsewhere")), None);
        assert_eq!(account_in_projects("not json", Path::new("/home/l/Dev")), None);
    }

    #[test]
    fn a_problem_that_lasts_is_logged_once() {
        let mut told = HashSet::new();
        assert_eq!(new_problems(&mut told, vec!["a".into(), "b".into()]), ["a", "b"]);
        assert_eq!(new_problems(&mut told, vec!["a".into(), "c".into()]), ["c"]);
        assert!(new_problems(&mut told, Vec::new()).is_empty());
        assert_eq!(new_problems(&mut told, vec!["a".into()]), ["a"]);
    }

    #[test]
    fn a_second_service_does_not_start() {
        let folder = Folder::new("lock");
        let first = lock(&folder.0).expect("first");
        let error = lock(&folder.0).expect_err("second");
        assert!(error.to_string().contains("runs already"), "{error}");
        drop(first);
        lock(&folder.0).expect("after the first stopped");
    }

    #[test]
    fn the_hook_command_quotes_kindric() {
        assert_eq!(hook_command(Path::new("/opt/my apps/kindric")), "\"/opt/my apps/kindric\" flow-hook");
    }

    #[test]
    fn each_file_of_kindric_1_is_logged_with_what_became_of_it() {
        let lines = import_lines(Ok(vec![
            legacy::Imported { file: "a.json".into(), blueprint: Some("a".into()), problem: None },
            legacy::Imported { file: "b.json".into(), blueprint: None, problem: Some("bad".into()) },
        ]));
        assert_eq!(lines, [
            "the workflow a.json of kindric 1.0 is now the blueprint a",
            "the workflow b.json of kindric 1.0 was not taken: bad"
        ]);
        assert_eq!(import_lines(Err(io::Error::other("x"))), ["the workflows of kindric 1.0 were not taken: x"]);
    }

    fn session(id: &str, state: SessionState, waiting_for: Option<&str>) -> SessionInfo {
        SessionInfo {
            account: "louis".into(),
            short_id: Some(format!("{id}-short")),
            session_id: id.into(),
            name: id.into(),
            cwd: "/home/louis/web".into(),
            state,
            isolated: false,
            progress: None,
            tasks: None,
            doing: None,
            waiting_for: waiting_for.map(str::to_owned),
            agent: AccountAgent::ClaudeCode,
        }
    }

    #[test]
    fn a_turn_ends_when_a_session_working_or_asking_comes_to_rest() {
        let before = [
            session("worked", SessionState::Working, None),
            session("asked", SessionState::Waiting, Some("permission prompt")),
            session("still", SessionState::Working, None),
            session("rested", SessionState::Waiting, None),
        ];
        let after = [
            session("worked", SessionState::Waiting, None),
            session("asked", SessionState::Paused, None),
            session("still", SessionState::Working, None),
            session("rested", SessionState::Waiting, None),
            session("new", SessionState::Waiting, None),
        ];
        let ended: Vec<String> = turns_of(&before, &after).into_iter().map(|session| session.session_id).collect();
        assert_eq!(ended, ["worked", "asked"]);
        assert!(turns_of(&after, &after).is_empty(), "each turn once");
        let asking = [session("worked", SessionState::Waiting, Some("input needed"))];
        assert!(turns_of(&before, &asking).is_empty(), "a question is not the end of a turn");
    }

    #[test]
    fn a_turn_is_named_with_its_account_and_short_id() {
        let folder = Folder::new("turn-name");
        let system = System {
            paths: paths_with_accounts(&folder.0),
            data_dir: folder.0.clone(),
            hook: String::new(),
            shell: None,
            watch: Mutex::new(None),
        };
        let turn = system.session_turn(session("abc", SessionState::Waiting, None), false);
        assert_eq!(turn.key, "louis/abc-short");
        assert_eq!(turn.folder, PathBuf::from("/home/louis/web"));
        assert_eq!(turn.reply, "", "no transcript, no reply");
    }

    #[test]
    fn a_session_is_told_in_its_inbox_and_woken() {
        let folder = Folder::new("tell");
        let system = System {
            paths: paths_with_accounts(&folder.0),
            data_dir: folder.0.clone(),
            hook: String::new(),
            shell: None,
            watch: Mutex::new(None),
        };
        let told = Told {
            session: "abc-123".into(),
            from: "triage-100".into(),
            title: "workflow « Triage »".into(),
            account: Some("louis".into()),
            text: "The run triage-100 of « Triage » finished.".into(),
        };
        system.tell(&told).expect("told");
        let entries = mailbox::Mailbox::new(folder.0.join("mailbox")).conversation("abc-123").expect("read");
        assert_eq!(entries.len(), 1);
        let message = &entries[0].message;
        assert!(entries[0].unread && message.wake);
        assert_eq!(
            (message.from_session.as_str(), message.from_title.as_str(), message.from_account.as_str(), message.text.as_str()),
            ("triage-100", "workflow « Triage »", "louis", "The run triage-100 of « Triage » finished.")
        );
    }
}
