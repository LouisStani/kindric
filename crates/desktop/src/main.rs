#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod artifact_page;
mod claim;
#[cfg(target_os = "linux")]
mod clipboard;
mod flows;
mod history;
mod layout;
mod messages;
mod outbox;
mod page_skill;
mod pane;
#[cfg(test)]
mod page;
mod prefs;
mod projects;
mod purge;
mod recap;
mod settings;
mod signal;
mod statistics;
mod store;
mod tabs;
mod terminals;
mod trace;
mod typing;
mod ui_code;
mod ui_file;
mod ui_skill;
mod view;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kindric_core::attach::{Agent, AttachCommand, attach_command, login_command, remove_command, stop_command, trust_command};
use kindric_core::launcher::{self, Request, resolve_directory};
use kindric_core::mailbox::Mailbox;
use kindric_core::accounts::SessionInfo;
use kindric_core::artifacts::{self, Kind};
use kindric_core::{account_limits, accounts, activity, attach, atlas, codex_approval, note_uses, opencode, opencode_request, away, changes, checks, claude_theme, copy_files, images, mailbox, origins, overview, page_edit, pull, refresher, release, self_install, shell, steps, update, worktrees};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_dialog::DialogExt;

use crate::claim::Claim;
use crate::layout::{PaneId, SessionKey, Shown};
use crate::messages::MessageRow;
use crate::pane::Pane;
use crate::prefs::Prefs;
use crate::projects::Project;
use crate::settings::Settings;
use crate::tabs::{Saved, Tabs};
use crate::terminals::Terminals;
use crate::trace::Trace;
use crate::view::{ListView, SessionRow};

/// The tabs, their panes and the sessions attached in them. `generation` changes with every attach, so
/// the end of a session that was since replaced in its pane is ignored. The claim keeps other kindric
/// windows from showing the same session.
#[derive(Default)]
struct Workspace {
    tabs: Tabs,
    generation: u64,
    attached: HashMap<PaneId, (u64, Pane, Claim)>,
}

struct Shared {
    view: Mutex<ListView>,
    /// Problems found at startup, shown above every list since a refresh cannot fix them.
    startup_errors: Vec<String>,
    workspace: Mutex<Workspace>,
    /// Where the projects are kept, or why they cannot be: a file that did not load is
    /// never written over.
    projects_file: Result<PathBuf, String>,
    /// The short names given to sessions, kept like the projects.
    prefs: Mutex<Prefs>,
    prefs_file: Result<PathBuf, String>,
    /// The active tab and each tab's session, kept for the next launch like the projects;
    /// `saved` is what the file holds now.
    workspace_file: Result<PathBuf, String>,
    saved: Mutex<Saved>,
    /// The theme chosen, kept like the projects.
    settings: Mutex<Settings>,
    settings_file: Result<PathBuf, String>,
    /// Off unless `KINDRIC_TRACE` is set.
    trace: Trace,
    helper: Mutex<Helper>,
    /// The shells of the sessions.
    terminals: Mutex<Terminals>,
    /// Where the locks of the sessions shown here are taken, or why they cannot be.
    claims_dir: Result<PathBuf, String>,
    /// What `claude --version` and `--help` said, kept while the same claude is found.
    claude_facts: Mutex<Option<checks::ClaudeFacts>>,
    /// The approval each Codex session waiting for one asks, by session id, read once from its
    /// daemon while it waits (decision 431); `None` when the daemon gave none.
    codex_asked: Mutex<HashMap<String, Option<overview::Request>>>,
    /// When the page first saw each request of an OpenCode session, by request id (decision 441):
    /// those requests are read again from the service at each reading, and keep their time.
    opencode_seen: Mutex<HashMap<String, i64>>,
    /// The limits of the Codex accounts, asked to their daemons now and then.
    account_limits: account_limits::AccountLimits,
    /// Held while the statistics are read: two calls wait for each other instead of reading the
    /// same transcripts and writing the same cache at once.
    stats_reading: Mutex<()>,
    /// Terminal output and the list of sessions until the page takes them.
    outbox: outbox::Outbox,
    /// The searches of Ctrl+Shift+F: a newer one makes the older stop.
    searches: history::Searches,
    /// The folders of the HTML artifacts shown or previewed, the only ones their protocol reads.
    artifact_page: artifact_page::Opened,
    /// Held while kindric updates itself: a second click is refused, not run beside the first.
    installing: Mutex<()>,
    /// The new programs are in place: the window may start again on them.
    installed: AtomicBool,
}

/// The Claude Code shown in a terminal over a dialog: asking whether a folder is trusted, or
/// signing an account in. One at a time. `generation` tells its end apart from that of one closed
/// before.
#[derive(Default)]
struct Helper {
    generation: u64,
    running: Option<Pane>,
}

impl Shared {
    fn workspace(&self) -> MutexGuard<'_, Workspace> {
        self.workspace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn helper(&self) -> MutexGuard<'_, Helper> {
        self.helper.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn terminals(&self) -> MutexGuard<'_, Terminals> {
        self.terminals.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[tauri::command]
fn current_list(shared: State<'_, Shared>) -> ListView {
    let _span = shared.trace.span("current_list");
    shared.view.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

#[tauri::command(async)]
fn filter_sessions(shared: State<'_, Shared>, tab: PaneId, query: String) -> Vec<SessionRow> {
    let _span = shared.trace.span("filter_sessions");
    view::filter(&shared.view.lock().unwrap_or_else(PoisonError::into_inner), tab, &query)
}

/// Built by the release job (decision 853): updated from the releases, not from a copy.
const FROM_RELEASE: bool = !env!("KINDRIC_RELEASE").is_empty();

/// What kindric can update to. Installed from a release: the newer releases (decision 853).
/// Built from a copy: what `origin/main` has over the commit this program was built from, in that
/// copy (decisions 691, 721). Asks the network: off the window's thread.
#[tauri::command(async)]
fn update_changes(shared: State<'_, Shared>) -> Result<Vec<update::Change>, String> {
    let _span = shared.trace.span("update_changes");
    if FROM_RELEASE {
        return release::newer(env!("CARGO_PKG_VERSION"));
    }
    let copy = Path::new(env!("KINDRIC_BUILT_COPY"));
    update::fetch(copy)?;
    update::changes(copy, env!("KINDRIC_BUILT_COMMIT"))
}

/// Where an update is, for the page: `pull`, `build`, then `install`; from a release, `download`
/// then `installer`.
#[derive(Clone, Serialize)]
struct UpdateStep {
    step: &'static str,
}

/// Updates kindric from the copy it was built from (decisions 691, 721): main brought forward,
/// the three programs built in the copy's target folder, then put in place of those beside this
/// one, only once all three are built. This program keeps running the old code until it starts
/// again.
#[tauri::command(async)]
fn update_install(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    let _span = shared.trace.span("update_install");
    let Ok(_installing) = shared.installing.try_lock() else {
        return Err("kindric is already being updated".to_string());
    };
    let tell = |step: &'static str| {
        let _ = app.emit("update-progress", UpdateStep { step });
    };
    if FROM_RELEASE {
        install_release(&tell)?;
        shared.installed.store(true, Ordering::SeqCst);
        return Ok(());
    }
    let copy = Path::new(env!("KINDRIC_BUILT_COPY"));
    tell("pull");
    update::pull(copy)?;
    let cargo = self_install::cargo_program()?;
    tell("build");
    let built = self_install::build(&cargo, copy)?;
    tell("install");
    self_install::put_in_place(&built, &programs_folder()?)?;
    shared.installed.store(true, Ordering::SeqCst);
    Ok(())
}

/// Runs the installer of the newest release (decision 853) on the programs beside this one. On
/// macOS this one runs from kindric.app, which the installer puts back in its own place.
fn install_release(tell: &dyn Fn(&'static str)) -> Result<(), String> {
    tell("download");
    let newest = release::newer(env!("CARGO_PKG_VERSION"))?;
    let version = newest.first().and_then(|change| change.version.clone()).ok_or("no newer release of kindric: nothing to install")?;
    let folder = mailbox::data_dir().map_err(|error| format!("no folder for the installer: {error}"))?.join("update-installer");
    let script = release::download_installer(&version, &folder)?;
    tell("installer");
    let programs = if cfg!(target_os = "macos") { None } else { Some(programs_folder()?) };
    release::run_installer(&script, &version, programs.as_deref())
}

/// The lock the old window holds while the new one starts (`self_install::hold_restart`).
fn restart_lock() -> Result<PathBuf, String> {
    Ok(mailbox::data_dir().map_err(|error| format!("no folder for the restart: {error}"))?.join("restart.lock"))
}

/// The folder of this program and of the two others, the one `update_install` puts them in.
fn programs_folder() -> Result<PathBuf, String> {
    let this = std::env::current_exe().map_err(|error| format!("cannot find this program: {error}"))?;
    this.parent().map(Path::to_path_buf).ok_or_else(|| format!("{} has no folder", this.display()))
}

/// Starts the window again on the programs `update_install` put in place. The new window waits
/// for this one to be gone (`KINDRIC_RESTARTED`); leaving detaches the sessions, which go on.
#[tauri::command]
fn update_restart(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    let _span = shared.trace.span("update_restart");
    if !shared.installed.load(Ordering::SeqCst) {
        return Err("nothing was installed: update first".to_string());
    }
    let lock = self_install::hold_restart(&restart_lock()?)?;
    // By its name, not current_exe(): on Linux that one ends in " (deleted)" once replaced.
    let program = programs_folder()?.join(format!("kindric-desktop{}", std::env::consts::EXE_SUFFIX));
    // Console: none, a windowed program.
    let mut command = std::process::Command::new(&program);
    command.args(std::env::args_os().skip(1)).env(RESTARTED, "1");
    command.spawn().map_err(|error| format!("cannot start {}: {error}", program.display()))?;
    // Kept until the process ends: the new window takes it only once this one is gone.
    std::mem::forget(lock);
    app.exit(0);
    Ok(())
}

/// Ctrl+Shift+F: the sessions of `tab` (all of them with none, from the overview), hidden ones
/// too, whose conversation holds every word of `query`. Reads their transcripts: off the window's
/// thread, and given up for a newer search: `search` numbers them, the newest the highest.
#[tauri::command(async)]
fn search_history(shared: State<'_, Shared>, tab: Option<PaneId>, query: String, search: u64) -> Result<Vec<history::Hit>, String> {
    let _span = shared.trace.span("search_history");
    shared.searches.start(search);
    let rows: Vec<SessionRow> = {
        let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        view.sessions.iter().filter(|row| tab.is_none_or(|tab| row.tab == tab)).cloned().collect()
    };
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let dir_of = |account: &str| accounts::is_implicit(&paths, account).ok().map(|implicit| accounts::dir_of(&paths, account, implicit));
    Ok(history::search(rows, &query, &dir_of, &|| !shared.searches.is_current(search)))
}

#[derive(Serialize)]
struct Created {
    account: String,
    short_id: String,
    warnings: Vec<String>,
    /// Where it runs, so its project remembers the account.
    #[serde(skip)]
    directory: PathBuf,
}

/// Starts a session.
fn start_session(account: String, directory: &str, name: &str, projects: &[Project]) -> Result<Created, String> {
    let home = std::env::home_dir().ok_or("HOME is not set")?;
    let directory = resolve_directory(directory, &home)?;
    let request = Request { account, directory, name: name.trim().to_string() };
    // The state of the folder before the session, to tell later what the session changed.
    let recorded = changes::record(&request.directory);
    // Claude Code draws with the theme kindric keeps in step with the colours of the session's
    // project, else with its own (claude_theme).
    let theme = projects::claude_theme_of(&request.directory, projects);
    let launched = launcher::launch(&request, Some(&theme))?;
    let mut warnings = launched.warnings;
    if let Err(error) = keep_recorded(recorded, &request.account, &launched.short_id) {
        warnings.push(error);
    }
    Ok(Created { account: request.account, short_id: launched.short_id, warnings, directory: request.directory })
}

/// Writes down the state taken before a session's launch; a folder outside git has none.
fn keep_recorded(recorded: Result<Option<changes::Recorded>, String>, account: &str, short_id: &str) -> Result<(), String> {
    let Some(recorded) = recorded? else {
        return Ok(());
    };
    let data_dir = mailbox::data_dir().map_err(|error| error.to_string())?;
    changes::save_recorded(&data_dir, account, short_id, &recorded)
}

/// Why a session did not start, and whether Claude Code can be asked to trust its folder.
#[derive(Serialize)]
struct StartError {
    message: String,
    trust: bool,
}

impl From<String> for StartError {
    fn from(message: String) -> Self {
        let trust = launcher::needs_trust(&message);
        Self { message, trust }
    }
}

/// Starting a session takes a few seconds: it runs off the window's thread.
#[tauri::command]
async fn new_session(app: AppHandle, shared: State<'_, Shared>, account: String, directory: String, name: String) -> Result<Created, StartError> {
    let _span = shared.trace.span("new_session");
    let projects = shared.workspace().tabs.projects();
    let mut created = tauri::async_runtime::spawn_blocking(move || start_session(account, &directory, &name, &projects))
        .await
        .map_err(|error| error.to_string())??;
    if let Err(error) = remember_account(&app, &shared, &created) {
        created.warnings.push(error);
    }
    Ok(created)
}

/// The list of the welcome screen for the accounts and sessions shown now, after `first` (which
/// may change what it finds). It runs programs, so off the window's thread; claude only when it
/// is not the one already asked.
async fn check_setup(
    shared: &Shared,
    first: impl FnOnce(&[String]) -> Result<(), String> + Send + 'static,
) -> Result<Vec<checks::Line>, String> {
    let (accounts, sessions) = shown_now(shared);
    let previous = shared.claude_facts.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (lines, facts) = tauri::async_runtime::spawn_blocking(move || {
        first(&accounts)?;
        let facts = checks::ClaudeFacts::current(previous.as_ref());
        Ok::<_, String>((checks::run(accounts, sessions, &facts)?, facts))
    })
    .await
    .map_err(|error| error.to_string())??;
    *shared.claude_facts.lock().unwrap_or_else(PoisonError::into_inner) = Some(facts);
    Ok(lines)
}

#[tauri::command]
async fn welcome_checks(shared: State<'_, Shared>) -> Result<Vec<checks::Line>, String> {
    let _span = shared.trace.span("welcome_checks");
    check_setup(&shared, |_| Ok(())).await
}

/// The "add" button of the welcome list: adds the messages server where it is missing, then
/// returns the list checked again.
#[tauri::command]
async fn add_messages_server(shared: State<'_, Shared>) -> Result<Vec<checks::Line>, String> {
    let _span = shared.trace.span("add_messages_server");
    check_setup(&shared, checks::add_messages_server).await
}

/// How much of its limits each of `accounts` used, for the account choice of a new session. Reads
/// a small file per account.
#[tauri::command]
fn account_usage(accounts: Vec<String>) -> Result<Vec<accounts::AccountUsage>, String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    Ok(accounts::usages(&paths, &accounts, unix_now()?))
}

fn unix_now() -> Result<i64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .map_err(|error| error.to_string())
}

/// The figures of the overview that no refresh brings: the limits of every account, the context
/// of each session, and how many files each session kept for the user.
#[derive(Serialize)]
struct ControlFigures {
    usages: Vec<accounts::AccountUsage>,
    /// Session id → percentage of its context window used.
    contexts: std::collections::BTreeMap<String, f64>,
    /// Session id → files it kept for the user, in every project.
    kept: std::collections::BTreeMap<String, usize>,
    /// Account → its provider and model, for the accounts whose model is not a Claude login.
    providers: std::collections::BTreeMap<String, String>,
    /// Codex or OpenCode account → its limits, none for one without; null while not known.
    limits: std::collections::BTreeMap<String, Option<Vec<account_limits::CardLimit>>>,
}

/// What the control center shows of the session picked: its last steps, when its transcript was
/// last written, and the files it kept for the user.
#[derive(Serialize)]
struct SessionDetail {
    steps: Vec<steps::Step>,
    /// Unix seconds; None when the transcript cannot be found.
    written_at: Option<u64>,
    kept: Vec<KeptByDetail>,
}

#[derive(Serialize)]
struct KeptByDetail {
    #[serde(flatten)]
    file: origins::KeptFile,
    image: bool,
}

fn flows_root() -> Result<PathBuf, String> {
    mailbox::data_dir().map(|data| kindric_flows::store::root(&data)).map_err(|error| format!("kindric's folder of workflows is not known: {error}"))
}

#[tauri::command(async)]
fn workflow_blueprints() -> Result<flows::Blueprints, String> {
    flows::blueprints(&flows_root()?)
}

#[tauri::command(async)]
fn workflow_blueprint(id: String) -> Result<flows::Checked, String> {
    flows::blueprint(&flows_root()?, &id)
}

/// Saves a blueprint, problems or not; gives it back with its id and its problems.
#[tauri::command(async)]
fn workflow_save(blueprint: kindric_flows::blueprint::Blueprint) -> Result<flows::Checked, String> {
    flows::save(&flows_root()?, blueprint)
}

#[tauri::command(async)]
fn workflow_delete(id: String) -> Result<(), String> {
    flows::delete(&flows_root()?, &id)
}

#[tauri::command(async)]
fn workflow_runs() -> Result<flows::Runs, String> {
    flows::runs(&flows_root()?)
}

/// A run whole, with the copy of the blueprint it started with: what its canvas shows.
#[tauri::command(async)]
fn workflow_run(id: String) -> Result<flows::RunView, String> {
    flows::run_view(&flows_root()?, &id)
}

/// Asks the service to run a blueprint; gives the run's id at once.
#[tauri::command(async)]
fn workflow_launch(launch: flows::ByHand) -> Result<String, String> {
    flows::launch_by_hand(&flows_root()?, launch, mailbox::now_secs() as i64)
}

#[tauri::command(async)]
fn workflow_stop(id: String) -> Result<String, String> {
    flows::stop(&flows_root()?, &id)
}

/// The talk with the helper of a blueprint, and whether it is answering.
#[tauri::command(async)]
fn workflow_helper(id: String) -> Result<flows::HelperView, String> {
    flows::helper_view(&flows_root()?, &id)
}

/// Why a turn of a helper could not be taken, for the editor's panel.
#[derive(Clone, Serialize)]
struct HelperFailed {
    blueprint: String,
    message: String,
}

/// Tells the helper of a blueprint what the user said: `kindric flow-helper` takes the turn, out
/// of the window, and keeps the talk; the panel reads it. A turn that could not be taken is told
/// by `workflow-helper-failed`.
#[tauri::command(async)]
fn workflow_helper_say(app: AppHandle, id: String, account: String, text: String) -> Result<(), String> {
    let root = flows_root()?;
    let text = flows::helper_message(&root, &id, &account, &text)?;
    let kindric = programs_folder()?.join(format!("kindric{}", std::env::consts::EXE_SUFFIX));
    let mut child = kindric_flows::helper::command(&kindric, &id, &account)
        .spawn()
        .map_err(|error| format!("The helper could not start ({}): {error}", kindric.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin.write_all(text.as_bytes()).map_err(|error| format!("The helper did not get the message: {error}"))?;
    }
    // Waited for, so that it does not stay a zombie, and heard when it could not take the turn.
    std::thread::spawn(move || {
        let Ok(output) = child.wait_with_output() else {
            return;
        };
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let message = if said.is_empty() { format!("The helper ended with {}.", output.status) } else { said };
            let _ = app.emit("workflow-helper-failed", HelperFailed { blueprint: id, message });
        }
    });
    Ok(())
}

/// Stops the turn of the helper of a blueprint; nothing when none goes.
#[tauri::command(async)]
fn workflow_helper_stop(id: String) -> Result<(), String> {
    kindric_flows::helper::ask_stop(&flows_root()?, &id).map_err(|error| format!("The helper could not be stopped: {error}"))
}

/// Forgets the talk with the helper of a blueprint: the next message starts a new session.
#[tauri::command(async)]
fn workflow_helper_forget(id: String) -> Result<(), String> {
    kindric_flows::helper::forget(&flows_root()?, &id).map_err(|error| error.to_string())
}

/// How many steps of a node's thread the page shows.
const THREAD_STEPS: usize = 60;

/// The thread of one pass of an Agent node of a run, read only: its session is never shown.
#[tauri::command(async)]
fn workflow_thread(run: String, node: String, pass: u32) -> Result<flows::ThreadView, String> {
    let found = flows::run(&flows_root()?, &run)?;
    let thread = flows::thread_of(&found, &node, pass)?;
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let account_dir = accounts::dir_of(&paths, &thread.account, implicit_default(&thread.account)?);
    let steps = steps::of_agent(thread.agent, &account_dir, &thread.session, THREAD_STEPS).0;
    Ok(flows::ThreadView { agent: flows::agent_name(thread.agent), account: thread.account, steps })
}

/// How many steps the detail shows.
const DETAIL_STEPS: usize = 8;

/// Reads the end of the session's transcript and the origins of every project: off the window's
/// thread.
#[tauri::command(async)]
fn session_detail(shared: State<'_, Shared>, account: String, session_id: String) -> Result<SessionDetail, String> {
    let _span = shared.trace.span("session_detail");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let implicit = implicit_default(&account)?;
    let account_dir = accounts::dir_of(&paths, &account, implicit);
    let (steps, written_at) = steps::of_agent(attach::agent_of(&account, implicit), &account_dir, &session_id, DETAIL_STEPS);
    let data = mailbox::data_dir().map_err(|error| error.to_string())?;
    let roots = every_artifacts_root(&data)?;
    let kept = origins::kept_by(&roots, &session_id)
        .into_iter()
        .map(|file| KeptByDetail { image: images::is_image_name(&file.name), file })
        .collect();
    Ok(SessionDetail { steps, written_at, kept })
}

/// Reads a few small files per account and per project, so off the window's thread.
#[tauri::command(async)]
fn control_figures(shared: State<'_, Shared>, accounts: Vec<String>, sessions: Vec<accounts::SessionRef>) -> Result<ControlFigures, String> {
    let _span = shared.trace.span("control_figures");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let data = mailbox::data_dir().map_err(|error| error.to_string())?;
    let roots: Vec<PathBuf> = every_artifacts_root(&data)?.into_iter().map(|(_, root)| root).collect();
    let now = unix_now()?;
    let limits = shared
        .account_limits
        .read(&paths, &accounts, now, |account, error| eprintln!("kindric-desktop: limits of {account} not read: {error}"));
    Ok(ControlFigures {
        limits,
        usages: accounts::usages(&paths, &accounts, now),
        contexts: accounts::contexts(&paths, &sessions),
        kept: origins::kept_for_user(&roots),
        providers: accounts::provider_labels(&paths, &accounts),
    })
}

/// The accounts of the settings: login state, plan, sessions, isolation. Asks Claude Code about
/// each, so off the window's thread.
#[tauri::command]
async fn account_statuses(shared: State<'_, Shared>) -> Result<Vec<accounts::AccountStatus>, String> {
    let _span = shared.trace.span("account_statuses");
    tauri::async_runtime::spawn_blocking(|| accounts::paths().and_then(|paths| accounts::statuses(&paths)))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("cannot read the accounts: {error}"))
}

/// Creates an account of kindric-accounts; returns its warnings, if any. With `provider`, its
/// model comes from an API key or a gateway, and `key` is kept for it.
#[tauri::command]
fn add_account(name: String, provider: Option<accounts::NewProvider>, key: Option<String>, agent: Option<String>) -> Result<Vec<String>, String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    match (agent.as_deref(), provider) {
        (Some("codex"), _) => accounts::add_codex_account(&paths, name.trim()),
        (Some("opencode"), _) => accounts::add_opencode_account(&paths, name.trim()),
        (Some(other), _) => return Err(format!("unknown agent {other:?}")),
        (None, None) => accounts::add_account(&paths, name.trim()),
        (None, Some(provider)) => accounts::add_provider_account(&paths, name.trim(), &provider, key.as_deref()),
    }
    .map_err(|error| error.to_string())
}

/// The models Ollama has on this computer, for the form that adds an Ollama account (418). Off
/// the window's thread: Ollama may take up to two seconds to answer or not.
#[tauri::command]
async fn ollama_models() -> Result<Vec<kindric_core::ollama::Model>, String> {
    tauri::async_runtime::spawn_blocking(kindric_core::ollama::models)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

/// Keeps the key of a provider account. kindric does not keep it: kindric-accounts writes it in
/// the account's folder, readable by the user only.
#[tauri::command]
fn set_account_key(name: String, key: String) -> Result<(), String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    accounts::set_account_key(&paths, &name, &key).map_err(|error| error.to_string())
}

/// Takes an account off the list of kindric-accounts; its directory stays.
#[tauri::command]
fn forget_account(name: String) -> Result<(), String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    accounts::forget_account(&paths, &name).map_err(|error| error.to_string())
}

/// The memory warning of the settings, in KB.
#[tauri::command]
fn memory_warning() -> Result<u64, String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    Ok(accounts::memory_warning_kb(&paths))
}

#[tauri::command]
fn set_memory_warning(kb: u64) -> Result<(), String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    accounts::set_memory_warning_kb(&paths, kb).map_err(|error| error.to_string())
}

/// The accounts listed and the number of sessions, which the welcome list depends on.
fn shown_now(shared: &Shared) -> (Vec<String>, usize) {
    let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
    (view.accounts.clone(), view.sessions.len())
}

/// The project the new session runs in offers its account first at the next Ctrl+N.
fn remember_account(app: &AppHandle, shared: &Shared, created: &Created) -> Result<(), String> {
    let mut workspace = shared.workspace();
    let mut next = workspace.tabs.clone();
    if !next.remember_account(&created.directory, &created.account) {
        return Ok(());
    }
    save_projects(shared, &next)?;
    workspace.tabs = next;
    let tabs = workspace.tabs.clone();
    drop(workspace);
    let _ = app.emit("tabs", &tabs);
    Ok(())
}

/// The memory line of a project tab's tooltip, read at each hover: a zone declared since shows at
/// once.
#[tauri::command(async)]
fn memory_zone(shared: State<'_, Shared>, directory: String) -> String {
    let _span = shared.trace.span("memory_zone");
    projects::memory_label(launcher::memory_zone(std::path::Path::new(&directory)))
}

/// The memory grouped for the atlas (Settings › memory), read again at each opening.
#[tauri::command(async)]
fn memory_atlas(shared: State<'_, Shared>) -> Result<atlas::Atlas, String> {
    let _span = shared.trace.span("memory_atlas");
    Ok(atlas::read(&atlas::default_root()?))
}

/// What is broken or doubtful in the memory (decision 537), for the atlas, read again at each
/// opening.
#[tauri::command(async)]
fn memory_health(shared: State<'_, Shared>) -> Result<Health, String> {
    let _span = shared.trace.span("memory_health");
    let home = std::env::home_dir().ok_or("cannot find the home folder, which the memory's notes cite as ~/")?;
    let root = atlas::default_root()?;
    let set_aside = kindric_core::memory_health::dismissed(&dismissed_file()?)?;
    let (findings, aside): (Vec<_>, Vec<_>) =
        kindric_core::memory_health::check(&root, &home, kindric_core::memory_health::today()).into_iter().partition(|finding| !set_aside.contains(&finding.key));
    Ok(Health { findings, set_aside: aside.len(), root: root.to_string_lossy().into_owned() })
}

/// What the atlas lists, and how many problems the user set aside (« not a problem »).
#[derive(Serialize)]
struct Health {
    findings: Vec<kindric_core::memory_health::Finding>,
    set_aside: usize,
    /// The memory's folder, for a message that names a note.
    root: String,
}

/// Where the problems set aside are kept: kindric's data, not the memory, which agents read.
fn dismissed_file() -> Result<PathBuf, String> {
    Ok(mailbox::data_dir().map_err(|error| error.to_string())?.join("memory-dismissed.json"))
}

/// « not a problem »: the problem named `key` is no longer listed.
#[tauri::command(async)]
fn memory_dismiss(shared: State<'_, Shared>, key: String) -> Result<(), String> {
    let _span = shared.trace.span("memory_dismiss");
    kindric_core::memory_health::dismiss(&dismissed_file()?, &key)
}

/// « put away »: a status note moves to its zone's `status/archive/`; gives its new path.
#[tauri::command(async)]
fn memory_archive(shared: State<'_, Shared>, path: String) -> Result<String, String> {
    let _span = shared.trace.span("memory_archive");
    atlas::archive_status(&atlas::default_root()?, &path)
}

/// The notes a dead link may have meant, as links.
#[tauri::command(async)]
fn memory_link_choices(shared: State<'_, Shared>, target: String) -> Result<Vec<String>, String> {
    let _span = shared.trace.span("memory_link_choices");
    Ok(kindric_core::memory_health::link_choices(&atlas::default_root()?, &target))
}

/// Points a dead link to `replacement`, or makes it text without one.
#[tauri::command(async)]
fn memory_fix_link(shared: State<'_, Shared>, path: String, line: usize, target: String, replacement: Option<String>) -> Result<(), String> {
    let _span = shared.trace.span("memory_fix_link");
    kindric_core::memory_health::fix_link(&atlas::default_root()?, &path, line, &target, replacement.as_deref())
}

/// The text of one note of the memory, for the atlas; nothing outside the memory.
#[tauri::command(async)]
fn memory_note(path: String) -> Result<String, String> {
    atlas::read_note(&atlas::default_root()?, &path)
}

/// The notes of the memory that hold every word of `query`.
#[tauri::command(async)]
fn memory_search(shared: State<'_, Shared>, query: String) -> Result<Vec<String>, String> {
    let _span = shared.trace.span("memory_search");
    Ok(atlas::search(&atlas::default_root()?, &query))
}

/// Repairs a lost note of the atlas: its line added to its project's `INDEX.md`, given back.
#[tauri::command(async)]
fn memory_index_note(shared: State<'_, Shared>, path: String) -> Result<String, String> {
    let _span = shared.trace.span("memory_index_note");
    atlas::index_note(&atlas::default_root()?, &path)
}

/// How far back the atlas looks for the sessions that used a note.
const NOTE_USES_SECONDS: i64 = 24 * 3600;

/// Which sessions read or wrote a note of the memory in the last day, for the atlas: Claude Code
/// accounts only, isolated ones left out.
#[tauri::command(async)]
fn memory_uses(shared: State<'_, Shared>) -> Result<Vec<note_uses::NoteUse>, String> {
    let _span = shared.trace.span("memory_uses");
    let paths = accounts::paths().map_err(|error| format!("cannot find the accounts: {error}"))?;
    let (registry, isolated) = accounts::registered(&paths).map_err(|error| format!("cannot read the accounts: {error}"))?;
    let (names, implicit) = accounts::with_default(registry, accounts::default_logged_in());
    let readable: Vec<(String, PathBuf)> = statistics::sources(&names, &isolated, &[], |account| accounts::dir_of(&paths, account, implicit))
        .into_iter()
        .filter(|source| source.agent == Agent::ClaudeCode)
        .map(|source| (source.account, source.dir))
        .collect();
    Ok(note_uses::since(&atlas::default_root()?, &readable, away::now() - NOTE_USES_SECONDS))
}

/// The folders a directory field offers before anything is typed.
#[tauri::command(async)]
fn known_directories(shared: State<'_, Shared>) -> Vec<String> {
    let _span = shared.trace.span("known_directories");
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    let projects = shared.workspace().tabs.projects();
    view::known_directories(&projects, &shared.view.lock().unwrap_or_else(PoisonError::into_inner), &home)
}

/// The folders that can follow what is typed in a directory field.
#[tauri::command(async)]
fn complete_directory(shared: State<'_, Shared>, text: String) -> Vec<String> {
    let _span = shared.trace.span("complete_directory");
    std::env::home_dir().map(|home| launcher::complete_directory(&text, &home)).unwrap_or_default()
}

/// An account and the program it runs, for the letters of the page of the groups.
#[derive(Serialize)]
struct AccountAgent {
    name: String,
    agent: Agent,
}

/// What each of `names` runs: Claude Code for the implicit `default`.
#[tauri::command(async)]
fn account_agents(shared: State<'_, Shared>, names: Vec<String>) -> Vec<AccountAgent> {
    let _span = shared.trace.span("account_agents");
    names.into_iter().map(|name| AccountAgent { agent: accounts::agent_of(&name), name }).collect()
}

/// What a session of `account` started in `directory` receives from kindric, item by item with
/// where it comes from (page of the groups, view « a session »). `~` is the home directory.
#[tauri::command(async)]
fn session_effective(shared: State<'_, Shared>, account: String, directory: String) -> Result<accounts::Effective, String> {
    let _span = shared.trace.span("session_effective");
    let home = std::env::home_dir().ok_or("the home directory is not known")?;
    let directory = resolve_directory(&directory, &home)?;
    accounts::effective(&account, &directory).map_err(|error| error.to_string())
}

/// Every group with its members and what it gives their agents (page of the groups, view « groups »).
#[tauri::command(async)]
fn groups_overview(shared: State<'_, Shared>) -> Result<Vec<accounts::GroupView>, String> {
    let _span = shared.trace.span("groups_overview");
    accounts::groups().map_err(|error| error.to_string())
}

/// Changes the groups from the page of the groups (move, also add, remove, create, close, delete).
#[tauri::command(async)]
fn groups_change(shared: State<'_, Shared>, change: accounts::Change) -> Result<accounts::GroupsChanged, String> {
    let _span = shared.trace.span("groups_change");
    accounts::change_groups(&change).map_err(|error| error.to_string())
}

/// Undoes a change of the page of the groups, refused when the groups changed since.
#[tauri::command(async)]
fn groups_undo(shared: State<'_, Shared>, expected: accounts::Groups, previous: accounts::Groups) -> Result<accounts::GroupsChanged, String> {
    let _span = shared.trace.span("groups_undo");
    accounts::restore_groups(&expected, &previous).map_err(|error| error.to_string())
}

/// The directory of plugins Claude Code keeps (page of the groups, view « marketplace »).
#[tauri::command(async)]
fn marketplace_catalog(shared: State<'_, Shared>) -> Result<accounts::Catalog, String> {
    let _span = shared.trace.span("marketplace_catalog");
    accounts::marketplace().map_err(|error| error.to_string())
}

/// Adds the plugin `id` of the directory to the project `zone`, or to every session when it is
/// none, once a session of `account` reviewed it and found nothing wrong; long (fetch, then a
/// review of up to a few minutes).
#[tauri::command(async)]
fn marketplace_add(shared: State<'_, Shared>, account: String, zone: Option<String>, id: String) -> Result<kindric_core::marketplace::AddResult, String> {
    let _span = shared.trace.span("marketplace_add");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::marketplace::add(&paths, &account, zone.as_deref(), &id).map_err(|error| error.to_string())
}

/// Takes a plugin kindric added out of a project, or out of every session when `zone` is none.
#[tauri::command(async)]
fn marketplace_remove(shared: State<'_, Shared>, zone: Option<String>, slug: String) -> Result<(), String> {
    let _span = shared.trace.span("marketplace_remove");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::marketplace::remove(&paths, zone.as_deref(), &slug).map_err(|error| error.to_string())
}

/// What a plugin of the directory holds, fetched with git, without a review (view « marketplace »).
#[tauri::command(async)]
fn marketplace_contents(shared: State<'_, Shared>, id: String) -> Result<kindric_core::marketplace::Contents, String> {
    let _span = shared.trace.span("marketplace_contents");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::marketplace::contents(&paths, &id).map_err(|error| error.to_string())
}

/// The plugins kindric added, project by project, then those of every session.
#[tauri::command(async)]
fn marketplace_installed(shared: State<'_, Shared>) -> Result<Vec<kindric_core::marketplace::Installed>, String> {
    let _span = shared.trace.span("marketplace_installed");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::marketplace::installed(&paths).map_err(|error| error.to_string())
}

/// The servers of the official MCP Registry whose name holds `query`; `cursor` asks for the
/// page after (view « marketplace », source « mcp registry »). Adds nothing.
#[tauri::command(async)]
fn registry_search(shared: State<'_, Shared>, query: String, cursor: Option<String>) -> Result<kindric_core::registry::RegistryPage, String> {
    let _span = shared.trace.span("registry_search");
    kindric_core::registry::search(&query, cursor.as_deref()).map_err(|error| error.to_string())
}

/// Adds the server `name` at `version` of the MCP Registry to the project `zone`, or to all
/// sessions without one, once a session of
/// `account` read what it answered and found nothing wrong; long (a minute or two).
#[tauri::command(async)]
fn registry_add(shared: State<'_, Shared>, account: String, zone: Option<String>, name: String, version: String) -> Result<kindric_core::registry_add::ServerAddResult, String> {
    let _span = shared.trace.span("registry_add");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::registry_add::add(&paths, &account, zone.as_deref(), &name, &version).map_err(|error| error.to_string())
}

/// Takes a server kindric added from the registry out of a project, or out of all sessions
/// without one.
#[tauri::command(async)]
fn registry_remove(shared: State<'_, Shared>, zone: Option<String>, name: String) -> Result<(), String> {
    let _span = shared.trace.span("registry_remove");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::registry_add::remove(&paths, zone.as_deref(), &name).map_err(|error| error.to_string())
}

/// Signs in to the server `name` at `version` of the MCP Registry for the project `zone`, or for
/// all sessions without one: the browser opens its sign-in page, and kindric waits up to ten
/// minutes for the user to finish there, then keeps the sign-in in the keychain of the system.
#[tauri::command(async)]
fn registry_sign_in(shared: State<'_, Shared>, zone: Option<String>, name: String, version: String) -> Result<(), String> {
    let _span = shared.trace.span("registry_sign_in");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::registry_add::sign_in(&paths, zone.as_deref(), &name, &version, open_link).map_err(|error| error.to_string())
}

/// Opens the web page `url` in the browser the system gives links to, without waiting for it.
/// Only https pages: a server's sign-in page is never a file or a program.
fn open_link(url: &str) -> std::io::Result<()> {
    if !url.starts_with("https://") {
        return Err(std::io::Error::other(format!("kindric opens only https pages, not {url}")));
    }
    let mut command = link_opener(url);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut child = command.spawn().map_err(|error| std::io::Error::other(format!("the browser did not open: {error}; open {url} yourself")))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The program that hands a link to the browser, on each system. No shell between: a link holds
/// `&`, which `cmd` would read as a second command.
fn link_opener(url: &str) -> std::process::Command {
    #[cfg(windows)]
    {
        // Console: none, a windowed program.
        let mut command = std::process::Command::new("rundll32.exe");
        command.args(["url.dll,FileProtocolHandler", url]);
        command
    }
    #[cfg(target_os = "macos")]
    {
        // Console: not Windows.
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Console: not Windows.
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    }
}

/// The servers kindric added from the registry, project by project, then to all sessions.
#[tauri::command(async)]
fn registry_added(shared: State<'_, Shared>) -> Result<Vec<kindric_core::registry_add::AddedServer>, String> {
    let _span = shared.trace.span("registry_added");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::registry_add::added(&paths).map_err(|error| error.to_string())
}

fn additions_root() -> Result<PathBuf, String> {
    kindric_core::session_add::default_root().map_err(|error| format!("cannot find kindric's data: {error}"))
}

/// What sessions ask to add with the `add` tool, oldest first: kindric's window shows each in turn
/// (decisions 700, 729).
#[tauri::command(async)]
fn additions_pending(shared: State<'_, Shared>) -> Result<Vec<kindric_core::session_add::Request>, String> {
    let _span = shared.trace.span("additions_pending");
    Ok(kindric_core::session_add::live_pending(&additions_root()?, std::time::SystemTime::now()))
}

/// What became of the request `id` of `session`: its `add` tool gives it back to the session.
#[tauri::command(async)]
fn addition_answer(shared: State<'_, Shared>, session: String, id: String, outcome: kindric_core::session_add::Outcome) -> Result<(), String> {
    let _span = shared.trace.span("addition_answer");
    kindric_core::session_add::answer(&additions_root()?, &session, &id, &outcome).map_err(|error| error.to_string())
}

fn page_edits_root() -> Result<PathBuf, String> {
    page_edit::default_root().map_err(|error| format!("cannot find kindric's data: {error}"))
}

/// The pages sessions show the user with the `edit_page` tool, oldest first: kindric's window opens
/// each in turn (decision 821).
#[tauri::command(async)]
fn page_edits_pending(shared: State<'_, Shared>) -> Result<Vec<page_edit::Request>, String> {
    let _span = shared.trace.span("page_edits_pending");
    Ok(page_edit::live_pending(&page_edits_root()?, std::time::SystemTime::now()))
}

/// The number of the folder of the page `id` of `session`, for the `kdpage` protocol: only a page a
/// session still waits for.
#[tauri::command(async)]
fn page_edit_folder(shared: State<'_, Shared>, session: String, id: String) -> Result<usize, String> {
    let pending = page_edit::live_pending(&page_edits_root()?, std::time::SystemTime::now());
    let request = pending.iter().find(|request| request.session_id == session && request.id == id).ok_or("the session no longer waits for this page")?;
    shared.artifact_page.folder_of(&request.path)
}

/// What the user decided of the page `id` of `session`: its `edit_page` tool gives it back.
#[tauri::command(async)]
fn page_edit_answer(shared: State<'_, Shared>, session: String, id: String, outcome: page_edit::Outcome) -> Result<(), String> {
    let _span = shared.trace.span("page_edit_answer");
    page_edit::answer(&page_edits_root()?, &session, &id, &outcome).map_err(|error| error.to_string())
}

/// The agents of every session, then those of each project (settings, category « agents »).
#[tauri::command(async)]
fn agents_list(shared: State<'_, Shared>) -> Result<Vec<accounts::AgentView>, String> {
    let _span = shared.trace.span("agents_list");
    accounts::agents().map_err(|error| error.to_string())
}

/// The agents the places get that kindric does not keep: in the folders of the projects, and of
/// the mods (page of the agents).
#[tauri::command(async)]
fn agents_found(shared: State<'_, Shared>) -> Result<Vec<accounts::FoundAgent>, String> {
    let _span = shared.trace.span("agents_found");
    accounts::found_agents().map_err(|error| error.to_string())
}

/// Moves the agent of the file `path`, in a folder of the project `zone`, into kindric's agents of
/// that project.
#[tauri::command(async)]
fn agent_take(shared: State<'_, Shared>, zone: String, path: PathBuf) -> Result<(), String> {
    let _span = shared.trace.span("agent_take");
    accounts::take_agent(&zone, &path).map_err(|error| error.to_string())
}

/// Writes an agent of the project `zone`, or of every session when it is none, in place of
/// `previous` (its place and file) when one is changed or moved.
#[tauri::command(async)]
fn agent_save(shared: State<'_, Shared>, zone: Option<String>, previous: Option<accounts::Previous>, agent: accounts::AgentInput) -> Result<(), String> {
    let _span = shared.trace.span("agent_save");
    accounts::save_agent(zone.as_deref(), previous.as_ref(), &agent).map_err(|error| error.to_string())
}

/// Takes the agent of the file `<file>.md` out of the project `zone`, or out of every session
/// when it is none.
#[tauri::command(async)]
fn agent_remove(shared: State<'_, Shared>, zone: Option<String>, file: String) -> Result<(), String> {
    let _span = shared.trace.span("agent_remove");
    accounts::remove_agent(zone.as_deref(), &file).map_err(|error| error.to_string())
}

/// Which agent a session would hand each of `requests` to, the agent being written in the settings
/// in place of `previous`; haiku runs on `account` with no tool (decision 681).
#[tauri::command(async)]
fn agent_try(
    shared: State<'_, Shared>,
    account: String,
    zone: Option<String>,
    previous: Option<accounts::Previous>,
    agent: accounts::AgentInput,
    requests: Vec<String>,
) -> Result<kindric_core::agent_try::TryResult, String> {
    let _span = shared.trace.span("agent_try");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    kindric_core::agent_try::try_agent(&paths, &account, zone.as_deref(), previous.as_ref(), &agent, &requests).map_err(|error| error.to_string())
}

/// Every project of the memory with what it gives each agent (page of the groups, view « projects »).
#[tauri::command(async)]
fn projects_overview(shared: State<'_, Shared>) -> Result<Vec<accounts::ProjectView>, String> {
    let _span = shared.trace.span("projects_overview");
    accounts::projects().map_err(|error| error.to_string())
}

/// Turns the sandbox of a project on or off (same view).
#[tauri::command(async)]
fn set_project_sandbox(shared: State<'_, Shared>, zone: String, on: bool) -> Result<(), String> {
    let _span = shared.trace.span("set_project_sandbox");
    accounts::set_project_sandbox(&zone, on).map_err(|error| error.to_string())
}

#[derive(Clone, Serialize)]
struct Ended {
    pane: PaneId,
    generation: u64,
}

/// What `open_session` did. `generation` is None when the session was already shown: the
/// pane showing it now has the focus.
#[derive(Serialize)]
struct Opened {
    tabs: Tabs,
    generation: Option<u64>,
}

#[tauri::command]
fn tabs(shared: State<'_, Shared>) -> Tabs {
    let _span = shared.trace.span("tabs");
    shared.workspace().tabs.clone()
}

/// Takes the session out of `pane`, without waiting for its attaching process to end.
fn detach(workspace: &mut Workspace, pane: PaneId) {
    if let Some((_, attached, _)) = workspace.attached.remove(&pane) {
        pane::detach(attached);
    }
}

/// Writes `workspace.json` when the active tab or a tab's session changed. A failed write is
/// tried again at the next change.
fn remember(shared: &Shared, tabs: &Tabs) {
    let Ok(path) = &shared.workspace_file else {
        return;
    };
    let next = tabs.saved();
    let mut saved = shared.saved.lock().unwrap_or_else(PoisonError::into_inner);
    if *saved == next {
        return;
    }
    match store::save(path, &next) {
        Ok(()) => *saved = next,
        Err(error) => shared.trace.record(&format!("cannot save {}: {error}", path.display()), Duration::ZERO),
    }
}

/// Ends every command that may move the focus: the session now looked at loses its
/// "finished" mark. The two locks are never held together.
fn respond(app: &AppHandle, shared: &Shared, workspace: MutexGuard<'_, Workspace>) -> Tabs {
    let tabs = workspace.tabs.clone();
    drop(workspace);
    remember(shared, &tabs);
    if let Some(key) = tabs.watched() {
        let changed = {
            let mut view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
            view::seen(&mut view, key).then(|| view.clone())
        };
        if let Some(view) = changed {
            let _ = post_sessions(app, &view);
        }
    }
    tabs
}

/// `pointer` is where the mouse is, from the top left corner of the active pane, if known: the new
/// pane goes under it.
#[tauri::command]
fn split_pane(app: AppHandle, shared: State<'_, Shared>, width: f64, height: f64, pointer: Option<(f64, f64)>) -> Tabs {
    let _span = shared.trace.span("split_pane");
    let mut workspace = shared.workspace();
    workspace.tabs.split(width, height, layout::side_under(width, height, pointer));
    respond(&app, &shared, workspace)
}

#[tauri::command]
fn close_pane(app: AppHandle, shared: State<'_, Shared>) -> Tabs {
    let _span = shared.trace.span("close_pane");
    let mut workspace = shared.workspace();
    if let Some(closed) = workspace.tabs.current_mut().close() {
        // Detaching only: the background session keeps running in Claude Code.
        detach(&mut workspace, closed);
    }
    respond(&app, &shared, workspace)
}

#[tauri::command]
fn focus_pane(app: AppHandle, shared: State<'_, Shared>, pane: PaneId) -> Tabs {
    let _span = shared.trace.span("focus_pane");
    let mut workspace = shared.workspace();
    workspace.tabs.current_mut().focus(pane);
    respond(&app, &shared, workspace)
}

#[tauri::command]
fn focus_step(app: AppHandle, shared: State<'_, Shared>, step: i64) -> Tabs {
    let _span = shared.trace.span("focus_step");
    let mut workspace = shared.workspace();
    workspace.tabs.current_mut().focus_step(step);
    respond(&app, &shared, workspace)
}

#[tauri::command]
fn resize_split(shared: State<'_, Shared>, split: PaneId, ratio: f32) -> Tabs {
    let _span = shared.trace.span("resize_split");
    let mut workspace = shared.workspace();
    workspace.tabs.current_mut().set_ratio(split, ratio);
    workspace.tabs.clone()
}

fn save_projects(shared: &Shared, tabs: &Tabs) -> Result<(), String> {
    let path = shared.projects_file.as_ref()?;
    store::save(path, &tabs.projects()).map_err(|error| format!("cannot save {}: {error}", path.display()))
}

/// The projects or the names changed: every session gets its tab and name again.
fn reassign(app: &AppHandle, shared: &Shared, tabs: &Tabs) {
    let prefs = shared.prefs();
    let view = {
        let mut view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        view::assign(&mut view, tabs, &prefs);
        view.clone()
    };
    let _ = post_sessions(app, &view);
}

/// Whether `account` is Claude Code's own configuration rather than an account of
/// kindric-accounts: its sessions run with `claude` alone.
fn implicit_default(account: &str) -> Result<bool, String> {
    accounts::paths().and_then(|paths| accounts::is_implicit(&paths, account)).map_err(|error| error.to_string())
}

/// The full id of the background session `short_id` of `account`.
fn session_id_of(shared: &Shared, account: &str, short_id: &str) -> Result<String, String> {
    let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
    let row = view.sessions.iter().find(|row| row.account == account && row.short_id.as_deref() == Some(short_id));
    row.map(|row| row.info.session_id.clone()).ok_or_else(|| format!("no session {short_id}"))
}

/// Changes what is kept about the sessions, saved in `sessions.json` before it counts, then
/// gives every session its name and visibility again.
fn update_prefs(app: &AppHandle, shared: &Shared, change: impl FnOnce(&mut Prefs)) -> Result<(), String> {
    let path = shared.prefs_file.as_ref()?;
    {
        let mut prefs = shared.prefs.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = prefs.clone();
        change(&mut next);
        store::save(path, &next).map_err(|error| format!("cannot save {}: {error}", path.display()))?;
        *prefs = next;
    }
    let tabs = shared.workspace().tabs.clone();
    reassign(app, shared, &tabs);
    Ok(())
}

/// Gives the session a short name, kept in `sessions.json`; an empty one removes it.
#[tauri::command]
fn rename_session(app: AppHandle, shared: State<'_, Shared>, account: String, short_id: String, name: String) -> Result<(), String> {
    let _span = shared.trace.span("rename_session");
    let session_id = session_id_of(&shared, &account, &short_id)?;
    update_prefs(&app, &shared, |prefs| prefs::set_label(prefs, &session_id, &name))
}

/// Stops the session (its conversation is kept) and hides it from the bar; its panes empty. What it
/// asked leaves the control center (decision 356).
#[tauri::command]
async fn hide_session(app: AppHandle, shared: State<'_, Shared>, account: String, short_id: String) -> Result<Tabs, String> {
    let _span = shared.trace.span("hide_session");
    let session_id = session_id_of(&shared, &account, &short_id)?;
    let implicit = implicit_default(&account)?;
    let (stop_account, stop_id) = (account.clone(), short_id.clone());
    let agent = attach::agent_of(&account, implicit);
    if agent != Agent::ClaudeCode {
        tauri::async_runtime::spawn_blocking(move || match agent {
            Agent::OpenCode => attach::stop_opencode_session(&stop_account, &stop_id),
            _ => attach::stop_codex_session(&stop_account, &stop_id),
        })
        .await
        .map_err(|error| error.to_string())??;
    } else {
        let stopped =
            tauri::async_runtime::spawn_blocking(move || stop_command(&stop_account, &stop_id, implicit).output())
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| format!("cannot stop {short_id}: {error}"))?;
        if !stopped.status.success() {
            let reason = String::from_utf8_lossy(&stopped.stderr).trim().to_string();
            return Err(format!("cannot stop {short_id}: {reason}"));
        }
    }
    update_prefs(&app, &shared, |prefs| prefs::set_hidden(prefs, &session_id, true))?;
    overview::settle_session(&overview_root()?, &session_id).map_err(|error| format!("cannot remove the requests of {short_id}: {error}"))?;
    let mut workspace = shared.workspace();
    let key = SessionKey { account, short_id };
    shared.terminals().close(&key);
    // Detaching: the session is stopped already.
    for pane in workspace.tabs.clear_session(&key) {
        detach(&mut workspace, pane);
    }
    Ok(respond(&app, &shared, workspace))
}

/// The sessions a purge of those idle for more than `days` would remove, now.
fn purge_targets(shared: &Shared, days: u32) -> Result<Vec<purge::Target>, String> {
    if days == 0 {
        return Err("a purge keeps at least the sessions of the last day".into());
    }
    let now = unix_now()?;
    let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(view::purgeable(&view, now, days).into_iter().filter_map(purge::Target::of).collect())
}

/// How many sessions of each account a purge of those idle for more than `days` would remove.
#[tauri::command]
fn purge_preview(shared: State<'_, Shared>, days: u32) -> Result<Vec<purge::Count>, String> {
    let _span = shared.trace.span("purge_preview");
    Ok(purge::counts(&purge_targets(&shared, days)?))
}

#[derive(Serialize)]
struct Purged {
    report: purge::Report,
    tabs: Tabs,
}

/// Removes the sessions idle for more than `days` (decision 361) with `claude rm`, which stops one
/// still running; its conversation stays for `claude --resume`. The panes that showed one empty.
#[tauri::command]
async fn purge_sessions(app: AppHandle, shared: State<'_, Shared>, days: u32) -> Result<Purged, String> {
    let _span = shared.trace.span("purge_sessions");
    let targets = purge_targets(&shared, days)?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        purge::purge(targets, |target| {
            let implicit = implicit_default(&target.account)?;
            match attach::agent_of(&target.account, implicit) {
                Agent::Codex => return attach::archive_codex_session(&target.account, &target.short_id),
                Agent::OpenCode => return attach::archive_opencode_session(&target.account, &target.short_id),
                Agent::ClaudeCode => {},
            }
            let output = remove_command(&target.account, &target.short_id, implicit)
                .output()
                .map_err(|error| format!("cannot run claude rm: {error}"))?;
            if output.status.success() {
                return Ok(());
            }
            Err(purge::failure_words(&output.stderr, &output.stdout, output.status.code()))
        })
    })
    .await
    .map_err(|error| error.to_string())?;
    let mut workspace = shared.workspace();
    for target in &report.removed {
        let key = SessionKey { account: target.account.clone(), short_id: target.short_id.clone() };
        shared.terminals().close(&key);
        for pane in workspace.tabs.clear_session(&key) {
            detach(&mut workspace, pane);
        }
    }
    Ok(Purged { report, tabs: respond(&app, &shared, workspace) })
}

/// What the session received and sent, oldest first, read or not. Nothing is marked read.
/// By full id: a session running in another terminal has messages too.
#[tauri::command(async)]
fn messages(shared: State<'_, Shared>, session_id: String) -> Result<Vec<MessageRow>, String> {
    let _span = shared.trace.span("messages");
    let known: HashMap<String, (String, String)> = {
        let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        if !view.sessions.iter().any(|row| row.session_id == session_id) {
            return Err("this session is gone".into());
        }
        view.sessions.iter().map(|row| (row.session_id.clone(), (row.label.clone(), row.account.clone()))).collect()
    };
    let mailbox = Mailbox::new(mailbox::default_root().map_err(|error| error.to_string())?);
    let entries = mailbox.conversation(&session_id).map_err(|error| format!("cannot read messages: {error}"))?;
    Ok(messages::rows(entries, &session_id, |id| known.get(id).cloned()))
}

/// A hidden session comes back to the bar.
#[tauri::command]
fn show_session(app: AppHandle, shared: State<'_, Shared>, account: String, short_id: String) -> Result<(), String> {
    let _span = shared.trace.span("show_session");
    let session_id = session_id_of(&shared, &account, &short_id)?;
    update_prefs(&app, &shared, |prefs| prefs::set_hidden(prefs, &session_id, false))
}

/// A tab for the folder typed in the page, kept in `projects.json`.
#[tauri::command]
fn add_project(app: AppHandle, shared: State<'_, Shared>, directory: String) -> Result<Tabs, String> {
    let _span = shared.trace.span("add_project");
    let home = std::env::home_dir().ok_or("HOME is not set")?;
    let directory = resolve_directory(&directory, &home)?;
    let mut workspace = shared.workspace();
    let mut next = workspace.tabs.clone();
    next.add_project(Project::new(directory))?;
    save_projects(&shared, &next)?;
    workspace.tabs = next;
    let tabs = respond(&app, &shared, workspace);
    reassign(&app, &shared, &tabs);
    Ok(tabs)
}

/// Forgets the project of the active tab. Detaching only: its sessions keep running.
#[tauri::command]
fn close_tab(app: AppHandle, shared: State<'_, Shared>) -> Result<Tabs, String> {
    let _span = shared.trace.span("close_tab");
    let mut workspace = shared.workspace();
    let mut next = workspace.tabs.clone();
    let Some(panes) = next.close_tab() else {
        return Err("the other tab stays".into());
    };
    save_projects(&shared, &next)?;
    workspace.tabs = next;
    for pane in panes {
        detach(&mut workspace, pane);
    }
    let tabs = respond(&app, &shared, workspace);
    reassign(&app, &shared, &tabs);
    Ok(tabs)
}

/// A project tab dragged to another place; the new order is kept in `projects.json`.
#[tauri::command]
fn move_tab(app: AppHandle, shared: State<'_, Shared>, from: usize, to: usize) -> Result<Tabs, String> {
    let _span = shared.trace.span("move_tab");
    let mut workspace = shared.workspace();
    let mut next = workspace.tabs.clone();
    next.move_tab(from, to)?;
    save_projects(&shared, &next)?;
    workspace.tabs = next;
    Ok(respond(&app, &shared, workspace))
}

#[tauri::command]
fn tab_step(app: AppHandle, shared: State<'_, Shared>, step: i64) -> Tabs {
    let _span = shared.trace.span("tab_step");
    let mut workspace = shared.workspace();
    workspace.tabs.step(step);
    respond(&app, &shared, workspace)
}

#[tauri::command]
fn go_tab(app: AppHandle, shared: State<'_, Shared>, number: usize) -> Tabs {
    let _span = shared.trace.span("go_tab");
    let mut workspace = shared.workspace();
    workspace.tabs.go(number);
    respond(&app, &shared, workspace)
}

/// Keeps a terminal's output for the page, numbered `output` by the page.
fn post_output(app: &AppHandle, output: u32, bytes: &[u8]) {
    if app.state::<Shared>().outbox.post_output(output, bytes) {
        ring(app);
    }
}

/// Keeps the list of sessions for the page, in place of an older one it has not taken.
fn post_sessions(app: &AppHandle, view: &ListView) -> bool {
    let Ok(json) = serde_json::to_string(view) else {
        return false;
    };
    if app.state::<Shared>().outbox.post_sessions(json) {
        ring(app);
    }
    true
}

/// Tells the page something waits in the outbox (`outbox::RING`).
fn ring(app: &AppHandle) {
    for window in app.webview_windows().values() {
        let _ = window.eval(outbox::RING);
    }
}

/// What waits for the page (`Outbox::take`).
#[tauri::command]
fn take_outbox(shared: State<'_, Shared>) -> Response {
    Response::new(shared.outbox.take())
}

/// A session ended by itself: its pane is emptied, unless another session was opened there since.
fn end_session(app: &AppHandle, pane: PaneId, generation: u64) {
    let shared = app.state::<Shared>();
    let tabs = {
        let mut workspace = shared.workspace();
        if workspace.attached.get(&pane).map(|(current, ..)| *current) != Some(generation) {
            return;
        }
        workspace.attached.remove(&pane);
        workspace.tabs.clear(pane);
        workspace.tabs.clone()
    };
    remember(&shared, &tabs);
    let _ = app.emit("pane-ended", Ended { pane, generation });
    let _ = app.emit("tabs", &tabs);
}

/// Shows a session in `pane`, unless another pane of the same tab already shows it; shown in
/// another tab, it moves here. The sessions it replaces or leaves are detached, not stopped.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn open_session(
    app: AppHandle,
    shared: State<'_, Shared>,
    pane: PaneId,
    account: String,
    short_id: String,
    columns: u16,
    rows: u16,
    output: u32,
) -> Result<Opened, String> {
    let _span = shared.trace.span("open_session");
    shared.trace.record(&format!("attach {short_id} in pane {pane} at {columns}x{rows}"), Duration::ZERO);
    let implicit = implicit_default(&account)?;
    // Before the lock: starting the daemon of a Codex account takes a moment.
    let command = attach::session_attach_command(&account, &short_id, implicit)?;
    let mut workspace = shared.workspace();
    let key = SessionKey { account: account.clone(), short_id: short_id.clone() };
    let left = match workspace.tabs.show(pane, key.clone()) {
        None => return Err(format!("no pane {pane}")),
        Some((Shown::Already(_), _)) => return Ok(Opened { tabs: respond(&app, &shared, workspace), generation: None }),
        Some((Shown::Attach, left)) => left,
    };
    {
        let _span = shared.trace.span("detach previous");
        // The session shown here before, and this one where it was shown in another tab.
        for pane in left.into_iter().chain([pane]) {
            detach(&mut workspace, pane);
        }
    }
    // Taken once the panes of this window that showed the session have let it go.
    let claim = match shared.claims_dir.as_ref().map_err(Clone::clone).and_then(|directory| claim::claim(directory, &key)) {
        Ok(claim) => claim,
        Err(error) => {
            workspace.tabs.clear(pane);
            return Err(error);
        },
    };
    workspace.generation += 1;
    let generation = workspace.generation;
    let ended = app.clone();
    let traced = app.clone();
    let posted = app.clone();
    let mut first_output = Some((Instant::now(), format!("attach {short_id} first output")));
    let opened = Pane::open(
        &command,
        columns,
        rows,
        move |bytes| {
            if let Some((start, what)) = first_output.take() {
                traced.state::<Shared>().trace.record(&what, start.elapsed());
            }
            post_output(&posted, output, bytes);
        },
        // Waits for the lock held here, so it always sees this attach recorded.
        move || end_session(&ended, pane, generation),
    );
    match opened {
        Ok(attached) => {
            workspace.attached.insert(pane, (generation, attached, claim));
            Ok(Opened { tabs: respond(&app, &shared, workspace), generation: Some(generation) })
        },
        Err(error) => {
            workspace.tabs.clear(pane);
            Err(format!("cannot open {short_id}: {error}"))
        },
    }
}

/// The session the active tab waited for is gone, or belongs to another tab now.
#[tauri::command]
fn drop_restore(app: AppHandle, shared: State<'_, Shared>) -> Tabs {
    let _span = shared.trace.span("drop_restore");
    let mut workspace = shared.workspace();
    workspace.tabs.drop_restore();
    respond(&app, &shared, workspace)
}

#[tauri::command]
fn settings(shared: State<'_, Shared>) -> Settings {
    shared.settings.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The theme chosen with Ctrl+Shift+E, saved before it counts.
#[tauri::command]
fn set_theme(shared: State<'_, Shared>, name: String) -> Result<(), String> {
    let path = shared.settings_file.as_ref()?;
    let mut settings = shared.settings.lock().unwrap_or_else(PoisonError::into_inner);
    let mut next = settings.clone();
    next.theme = Some(name);
    store::save(path, &next).map_err(|error| format!("cannot save {}: {error}", path.display()))?;
    *settings = next;
    Ok(())
}

/// The column of sessions hidden or shown, saved before it counts.
#[tauri::command]
fn set_bar_folded(shared: State<'_, Shared>, folded: bool) -> Result<(), String> {
    let path = shared.settings_file.as_ref()?;
    let mut settings = shared.settings.lock().unwrap_or_else(PoisonError::into_inner);
    let next = Settings { bar_folded: folded, ..settings.clone() };
    store::save(path, &next).map_err(|error| format!("cannot save {}: {error}", path.display()))?;
    *settings = next;
    Ok(())
}

/// The terminals are on `background`, those of each project on its own: Claude Code's themes
/// follow, so the sessions that use them draw for that background (see `claude_theme`).
#[tauri::command]
fn follow_claude_theme(shared: State<'_, Shared>, background: String, projects: Vec<claude_theme::ProjectBackground>) -> Result<(), String> {
    let _span = shared.trace.span("follow_claude_theme");
    let paths = accounts::paths().map_err(|error| format!("Claude Code's theme not changed: {error}"))?;
    claude_theme::follow(&paths.shared_root, &background, &projects)
}

/// The project of the active tab takes the theme `theme`, or kindric's with None; kept in
/// `projects.json`.
#[tauri::command]
fn set_project_theme(app: AppHandle, shared: State<'_, Shared>, theme: Option<String>) -> Result<Tabs, String> {
    let _span = shared.trace.span("set_project_theme");
    let mut workspace = shared.workspace();
    let mut next = workspace.tabs.clone();
    next.set_project_theme(theme)?;
    save_projects(&shared, &next)?;
    workspace.tabs = next;
    Ok(respond(&app, &shared, workspace))
}

/// The project of tab `tab` shows in the control center's "all" or is left out of it; kept in
/// `projects.json`.
#[tauri::command]
fn set_in_all(app: AppHandle, shared: State<'_, Shared>, tab: PaneId, in_all: bool) -> Result<Tabs, String> {
    let _span = shared.trace.span("set_in_all");
    let mut workspace = shared.workspace();
    let mut next = workspace.tabs.clone();
    next.set_in_all(tab, in_all)?;
    save_projects(&shared, &next)?;
    workspace.tabs = next;
    Ok(respond(&app, &shared, workspace))
}

/// A shortcut changed in the settings, saved before it counts; None gives it its own keys back.
#[tauri::command]
fn set_key(shared: State<'_, Shared>, id: String, keys: Option<String>) -> Result<(), String> {
    if !settings::is_shortcut_id(&id) {
        return Err(format!("unknown shortcut {id:?}"));
    }
    if let Some(keys) = &keys
        && !settings::is_key_name(keys)
    {
        return Err(format!("{keys:?} is not a key the app can use"));
    }
    let path = shared.settings_file.as_ref()?;
    let mut saved = shared.settings.lock().unwrap_or_else(PoisonError::into_inner);
    let mut next = saved.clone();
    match keys {
        Some(keys) => next.keys.insert(id, keys),
        None => next.keys.remove(&id),
    };
    store::save(path, &next).map_err(|error| format!("cannot save {}: {error}", path.display()))?;
    *saved = next;
    Ok(())
}

/// Whether an isolated account counts in the statistics, saved before it counts. Only a
/// registered isolated account can be ticked: the others always count. Unticking is always
/// taken, so that an account no longer isolated does not stay in the list.
#[tauri::command]
fn set_stats_isolated(shared: State<'_, Shared>, account: String, shown: bool) -> Result<(), String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let (_, isolated) = accounts::registered(&paths).map_err(|error| error.to_string())?;
    if shown && !isolated.contains(&account) {
        let known = if isolated.is_empty() { "none".to_string() } else { isolated.join(", ") };
        return Err(format!("{account:?} is not an isolated account (isolated accounts: {known})"));
    }
    let path = shared.settings_file.as_ref()?;
    let mut saved = shared.settings.lock().unwrap_or_else(PoisonError::into_inner);
    let next = saved.with_stats_isolated(&account, shown);
    store::save(path, &next).map_err(|error| format!("cannot save {}: {error}", path.display()))?;
    *saved = next;
    Ok(())
}

/// What the statistics page shows: figures from the transcripts and the usage noted over time of
/// the accounts that count (see `statistics::sources`). Runs off the window's thread: the first
/// read of the transcripts takes seconds.
#[tauri::command(async)]
fn stats(shared: State<'_, Shared>) -> Result<serde_json::Value, String> {
    read_statistics(&shared)
}

/// How long after the launch, then how often, the statistics are read without being asked: Claude
/// Code removes its transcripts after about a month, and only figures read before are kept.
const FIRST_STATISTICS: Duration = Duration::from_secs(60);
const STATISTICS_EVERY: Duration = Duration::from_secs(24 * 3600);

fn keep_statistics(app: &AppHandle) {
    std::thread::sleep(FIRST_STATISTICS);
    loop {
        if let Err(error) = read_statistics(&app.state::<Shared>()) {
            eprintln!("kindric-desktop: {error}");
        }
        std::thread::sleep(STATISTICS_EVERY);
    }
}

fn read_statistics(shared: &Shared) -> Result<serde_json::Value, String> {
    let _span = shared.trace.span("stats");
    let _reading = shared.stats_reading.lock().unwrap_or_else(PoisonError::into_inner);
    let shown_isolated = shared.settings.lock().unwrap_or_else(PoisonError::into_inner).stats_isolated.clone();
    let paths = accounts::paths().map_err(|error| format!("statistics unavailable: {error}"))?;
    let (registry, isolated) = accounts::registered(&paths).map_err(|error| format!("statistics unavailable: {error}"))?;
    let (names, implicit) = accounts::with_default(registry, accounts::default_logged_in());
    let sources = statistics::sources(&names, &isolated, &shown_isolated, |account| accounts::dir_of(&paths, account, implicit));
    let cache_path = kindric_core::stats::cache_file(&paths).map_err(|error| format!("statistics unavailable: {error}"))?;
    let mut cache = kindric_core::stats::Cache::load(&cache_path);
    let mut problems = cache.refresh(&sources, statistics::unseen(&names));
    if let Err(error) = cache.save(&cache_path) {
        problems.push(format!("the statistics cache was not saved, the next read will be slower: {error}"));
    }
    let counted: Vec<String> = sources.into_iter().map(|source| source.account).collect();
    Ok(serde_json::json!({
        "summary": cache.summary(&accounts::costs(&paths, &counted)),
        "history": accounts::histories(&paths, &counted),
        "problems": problems,
    }))
}

/// Writes the recap image the page drew in the user's pictures, else in their home. Returns where.
#[tauri::command(async)]
fn save_recap(app: AppHandle, png: Vec<u8>) -> Result<String, String> {
    let dir = app
        .path()
        .picture_dir()
        .ok()
        .filter(|dir| dir.is_dir())
        .or_else(std::env::home_dir)
        .ok_or("neither your pictures folder nor your home was found to save the recap in")?;
    recap::save(&dir, &png).map(|path| path.display().to_string())
}

/// The colors of `theme.json`, read again each time it is chosen; None without the file.
#[tauri::command(async)]
fn custom_theme() -> Result<Option<std::collections::BTreeMap<String, String>>, String> {
    let path = mailbox::data_dir().map_err(|error| error.to_string())?.join("theme.json");
    match std::fs::read_to_string(&path) {
        Ok(json) => settings::custom_theme(&json).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

/// `ui.json`, checked (`ui_file`): read when the page loads and each time the file changes.
#[tauri::command(async)]
fn ui_settings() -> Result<ui_file::Ui, String> {
    ui_file::read(&mailbox::data_dir().map_err(|error| format!("{}: {error}", ui_file::FILE))?)
}

/// `ui.js` and whether it waits for the user (`ui_code`): read with `ui.json`.
#[tauri::command(async)]
fn ui_code() -> Result<ui_code::Code, String> {
    ui_code::read(&mailbox::data_dir().map_err(|error| format!("{}: {error}", ui_code::FILE))?)
}

/// The user approved `shown`, the text of `ui.js` they saw: kindric runs this one from now on.
#[tauri::command(async)]
fn ui_code_approve(shown: String) -> Result<(), String> {
    ui_code::approve(&mailbox::data_dir().map_err(|error| format!("{}: {error}", ui_code::FILE))?, &shown)
}

/// kindric 1.0's skill for its workflows, whose tools are gone: removed where kindric wrote it.
fn remove_old_workflow_skill() -> Vec<String> {
    match std::env::home_dir() {
        Some(home) => ui_skill::remove_named(&ui_skill::folders_of(&home, ui_skill::OLD_WORKFLOWS), ui_skill::OLD_WORKFLOWS),
        None => Vec::new(),
    }
}

/// The skill that tells agents about `ui.json`, written again for this version (`ui_skill`).
fn write_ui_skill() -> Vec<String> {
    let not_written = |why: String| vec![format!("the skill {} for agents was not written: {why}", ui_skill::NAME)];
    let Some(home) = std::env::home_dir() else {
        return not_written("no home folder".into());
    };
    match mailbox::data_dir() {
        Ok(directory) => match ui_skill::text(&directory.join(ui_file::FILE)) {
            Ok(text) => ui_skill::write(&ui_skill::folders(&home), &text),
            Err(error) => not_written(error),
        },
        Err(error) => not_written(error.to_string()),
    }
}

/// The skill that tells agents how to rework a screen with the user (`page_skill`).
fn write_page_skill() -> Vec<String> {
    match std::env::home_dir() {
        Some(home) => ui_skill::write_named(&ui_skill::folders_of(&home, page_skill::NAME), page_skill::TEXT, page_skill::NAME, "edit_page"),
        None => vec![format!("the skill {} for agents was not written: no home folder", page_skill::NAME)],
    }
}

/// Tells the page each time `ui.json` changes, for as long as the app runs.
fn follow_ui_file(app: &AppHandle, watch: ui_file::Watch) {
    for () in watch.changes {
        if app.state::<Shared>().outbox.post_ui() {
            ring(app);
        }
    }
}

/// Whether the page measures too: it asks once, when it loads.
#[tauri::command]
fn trace_enabled(shared: State<'_, Shared>) -> bool {
    shared.trace.enabled()
}

/// A timing measured by the page.
#[tauri::command]
fn trace(shared: State<'_, Shared>, what: String, ms: f64) {
    shared.trace.record(&what, Duration::from_secs_f64(ms.max(0.0) / 1000.0));
}

#[tauri::command]
fn write_input(shared: State<'_, Shared>, pane: PaneId, data: String) -> Result<(), String> {
    let mut workspace = shared.workspace();
    let (_, attached, _) = workspace.attached.get_mut(&pane).ok_or("no session in this pane")?;
    attached.write(data.as_bytes()).map_err(|error| error.to_string())
}

#[tauri::command]
fn resize_pane(shared: State<'_, Shared>, pane: PaneId, columns: u16, rows: u16) -> Result<(), String> {
    let _span = shared.trace.span("resize_pane");
    shared.trace.record(&format!("pane {pane} resized to {columns}x{rows}"), Duration::ZERO);
    let workspace = shared.workspace();
    let (_, attached, _) = workspace.attached.get(&pane).ok_or("no session in this pane")?;
    attached.resize(columns, rows).map_err(|error| error.to_string())
}

/// Larger image files are not shown.
const LARGEST_IMAGE: u64 = 32 * 1024 * 1024;

/// The bytes of an image a session proposed; the page can read no other file.
#[tauri::command(async)]
fn image_bytes(shared: State<'_, Shared>, path: String) -> Result<Response, String> {
    let _span = shared.trace.span("image_bytes");
    let proposed = shared.view.lock().unwrap_or_else(PoisonError::into_inner).sessions.iter().any(|row| row.images.contains(&path));
    if !proposed {
        return Err(format!("{path}: no session proposes this image now"));
    }
    let size = std::fs::metadata(&path).map_err(|error| format!("cannot read {path}: {error}"))?.len();
    if size > LARGEST_IMAGE {
        return Err(format!("{path}: {} MiB, too large to show (32 MiB at most)", size / (1024 * 1024)));
    }
    std::fs::read(&path).map(Response::new).map_err(|error| format!("cannot read {path}: {error}"))
}

/// The user's artifacts of `project` (a tab's folder; None for "other"), those of the closed group
/// `closed` when it is given.
fn artifacts_root(project: Option<&str>, closed: Option<&str>) -> Result<PathBuf, String> {
    let data = mailbox::data_dir().map_err(|error| error.to_string())?;
    Ok(artifacts::root_of(&data, project.map(Path::new), closed))
}

/// Every folder of artifacts, the closed groups' included, with its project (None for "other").
fn every_artifacts_root(data: &Path) -> Result<Vec<(Option<String>, PathBuf)>, String> {
    let projects = artifacts::read_projects(data)?;
    let places = projects.iter().map(|project| Some(project.as_path())).chain(std::iter::once(None));
    Ok(places
        .flat_map(|project| {
            let name = project.map(|project| project.to_string_lossy().into_owned());
            let closed = artifacts::closed_roots(data, project).into_iter().map(|(_, root)| root);
            std::iter::once(artifacts::root_of_project(data, project)).chain(closed).map(move |root| (name.clone(), root))
        })
        .collect())
}

/// The closed group of `account`, if any: the artifacts window of its sessions shows that group's.
#[tauri::command(async)]
fn closed_group(account: String) -> Result<Option<String>, String> {
    accounts::closed_group_of(&account).map_err(|error| format!("cannot read the groups: {error}"))
}

#[derive(Serialize)]
struct ArtifactFile {
    name: String,
    /// Seconds since 1970.
    modified: u64,
    shown: artifacts::Shown,
    /// Kept by a session since the window was last opened.
    new: bool,
}

/// A file a session kept for the user and the user has not seen yet.
#[derive(Serialize)]
struct NewArtifact {
    session_id: String,
    /// The project's folder; None for "other".
    project: Option<String>,
    group: Option<String>,
    name: String,
    image: bool,
}

/// What the column and the overview say of the artifacts.
#[derive(Serialize)]
struct NewArtifacts {
    /// Not seen yet, oldest first in each project.
    files: Vec<NewArtifact>,
    /// How many files each session kept for the user, by session id.
    kept: std::collections::BTreeMap<String, usize>,
}

/// The files sessions kept for the user in every project: those not seen yet, and how many.
#[tauri::command(async)]
fn new_artifacts(shared: State<'_, Shared>) -> Result<NewArtifacts, String> {
    let _span = shared.trace.span("new_artifacts");
    let data = mailbox::data_dir().map_err(|error| error.to_string())?;
    let (projects, roots): (Vec<_>, Vec<_>) = every_artifacts_root(&data)?.into_iter().unzip();
    let files = projects
        .iter()
        .zip(&roots)
        .flat_map(|(project, root)| {
            artifacts::unseen(root).into_iter().map(move |kept| NewArtifact {
                image: images::is_image_name(&kept.name),
                session_id: kept.session_id,
                project: project.clone(),
                group: kept.group,
                name: kept.name,
            })
        })
        .collect();
    Ok(NewArtifacts { files, kept: origins::kept_for_user(&roots) })
}

/// Where the artifacts of a session are, as the commands below take it.
#[derive(Serialize)]
struct ArtifactsPlace {
    /// The project's folder; None for "other".
    project: Option<String>,
    closed: Option<String>,
}

/// The place of what `session` kept for the user; `directory` is where it works.
#[tauri::command(async)]
fn session_artifacts(session: accounts::SessionRef, directory: String) -> Result<ArtifactsPlace, String> {
    let data = mailbox::data_dir().map_err(|error| error.to_string())?;
    let closed = closed_group(session.account)?;
    let project = artifacts::project_of_session(&data, &session.session_id, Path::new(&directory), closed.as_deref())?;
    Ok(ArtifactsPlace { project: project.map(|project| project.to_string_lossy().into_owned()), closed })
}

/// The user saw the artifacts of `project`, or those of `session` alone: what was new no longer is.
#[tauri::command(async)]
fn artifacts_seen(project: Option<String>, closed: Option<String>, session: Option<accounts::SessionRef>) -> Result<(), String> {
    let session_id = session.map(|session| session.session_id);
    artifacts::mark_seen(&artifacts_root(project.as_deref(), closed.as_deref())?, session_id.as_deref())
}

/// A block of the artifacts window: the unsorted files (no name), then each group.
#[derive(Serialize)]
struct ArtifactGroup {
    name: Option<String>,
    files: Vec<ArtifactFile>,
}

/// The unsorted files first, then every group by name, empty ones included; the newest file first
/// in each. With `session`, the files it kept alone.
#[tauri::command(async)]
fn artifacts_view(shared: State<'_, Shared>, project: Option<String>, closed: Option<String>, session: Option<accounts::SessionRef>) -> Result<Vec<ArtifactGroup>, String> {
    let _span = shared.trace.span("artifacts_view");
    let root = artifacts_root(project.as_deref(), closed.as_deref())?;
    let mut listed = artifacts::entries(&root, Kind::User)?;
    if let Some(session) = session {
        let mine = origins::files_of(&root, &session.session_id);
        listed.retain(|file| mine.contains(&(file.group.clone(), file.name.clone())));
    }
    let unseen = artifacts::unseen(&root);
    let names = std::iter::once(None).chain(artifacts::groups(&root, Kind::User)?.into_iter().map(Some));
    Ok(names
        .map(|name| {
            let files = listed
                .iter()
                .filter(|file| file.group == name)
                .map(|file| ArtifactFile {
                    name: file.name.clone(),
                    modified: file.modified,
                    shown: artifacts::shown_as(&file.name),
                    new: unseen.iter().any(|kept| kept.group == file.group && kept.name == file.name),
                })
                .collect();
            ArtifactGroup { name, files }
        })
        .collect())
}

#[tauri::command(async)]
fn move_artifact(project: Option<String>, closed: Option<String>, group: Option<String>, name: String, to: Option<String>) -> Result<(), String> {
    artifacts::move_to(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.as_deref(), &name, to.as_deref()).map(drop)
}

#[tauri::command(async)]
fn create_artifact_group(project: Option<String>, closed: Option<String>, group: String) -> Result<(), String> {
    artifacts::create_group(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.trim())
}

#[tauri::command(async)]
fn rename_artifact_group(project: Option<String>, closed: Option<String>, from: String, to: String) -> Result<(), String> {
    artifacts::rename_group(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, &from, to.trim())
}

/// Its files go back to the unsorted ones.
#[tauri::command(async)]
fn remove_artifact_group(project: Option<String>, closed: Option<String>, group: String) -> Result<(), String> {
    artifacts::remove_group(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, &group)
}

#[tauri::command(async)]
fn delete_artifact(project: Option<String>, closed: Option<String>, group: Option<String>, name: String) -> Result<(), String> {
    artifacts::delete(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.as_deref(), &name)
}

/// What the user added: the names the copies got, then one message per file left out.
#[derive(Serialize, Default)]
struct AddedArtifacts {
    names: Vec<String>,
    errors: Vec<String>,
}

/// Asks the system's file picker for files, then keeps a copy of each in `group` (None:
/// unsorted), as a file of `session` when it is given. Nothing is written over. Closing the picker
/// adds nothing.
#[tauri::command(async)]
fn add_artifacts(window: tauri::WebviewWindow, project: Option<String>, closed: Option<String>, session: Option<accounts::SessionRef>, group: Option<String>) -> Result<AddedArtifacts, String> {
    let root = artifacts_root(project.as_deref(), closed.as_deref())?;
    let Some(picked) = window.dialog().file().set_title("add artifacts").set_parent(&window).blocking_pick_files() else {
        return Ok(AddedArtifacts::default());
    };
    let mut errors = Vec::new();
    let sources: Vec<PathBuf> = picked
        .into_iter()
        .filter_map(|file| {
            let shown = file.to_string();
            file.into_path().map_err(|error| errors.push(format!("{shown}: not a file on this computer ({error})"))).ok()
        })
        .collect();
    let kept = artifacts::keep_each(&root, Kind::User, group.as_deref(), &sources);
    errors.extend(kept.errors);
    if let Some(session) = session {
        for name in &kept.names {
            let origin = origins::Origin { session_id: session.session_id.clone(), account: session.account.clone(), kept_at: mailbox::now_secs() };
            let noted = artifacts::file_path(&root, Kind::User, group.as_deref(), name).and_then(|path| origins::note(&root, &path, origin));
            if let Err(error) = noted {
                errors.push(format!("{name} is in the project's artifacts, not in this session's: {error}"));
            }
        }
    }
    Ok(AddedArtifacts { names: kept.names, errors })
}

/// The bytes of a kept image, for its thumbnail and its full view.
#[tauri::command(async)]
fn artifact_bytes(project: Option<String>, closed: Option<String>, group: Option<String>, name: String) -> Result<Response, String> {
    let path = artifacts::file_path(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.as_deref(), &name)?;
    let size = std::fs::metadata(&path).map_err(|error| format!("cannot read {name}: {error}"))?.len();
    if size > LARGEST_IMAGE {
        return Err(format!("{name}: {} MiB, too large to show (32 MiB at most)", size / (1024 * 1024)));
    }
    std::fs::read(&path).map(Response::new).map_err(|error| format!("cannot read {name}: {error}"))
}

/// A kept text, for the viewer.
#[tauri::command(async)]
fn artifact_text(project: Option<String>, closed: Option<String>, group: Option<String>, name: String) -> Result<String, String> {
    artifacts::text_of(&artifacts::file_path(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.as_deref(), &name)?)
}

/// The program that opens a file with its usual app, on each system.
fn system_opener(path: &Path) -> std::process::Command {
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        kindric_core::console::hide_console(&mut command).args(["/C", "start", ""]).arg(path);
        command
    }
    #[cfg(target_os = "macos")]
    {
        // Console: not Windows.
        let mut command = std::process::Command::new("open");
        command.arg(path);
        command
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Console: not Windows.
        let mut command = std::process::Command::new("xdg-open");
        command.arg(path);
        command
    }
}

/// Opens a kept file with the app the system gives it.
#[tauri::command(async)]
fn open_artifact(project: Option<String>, closed: Option<String>, group: Option<String>, name: String) -> Result<(), String> {
    let path = artifacts::file_path(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.as_deref(), &name)?;
    start_opener(system_opener(&path), &name)
}

/// The program that opens a text in an editor, on each system. Not the usual app of the file:
/// for a script of a project, that is the program that runs it.
fn editor_opener(path: &Path) -> std::process::Command {
    #[cfg(windows)]
    {
        // Console: a windowed program.
        let mut command = std::process::Command::new("notepad.exe");
        command.arg(path);
        command
    }
    #[cfg(target_os = "macos")]
    {
        // Console: not Windows.
        let mut command = std::process::Command::new("open");
        command.arg("-t").arg(path);
        command
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    system_opener(path)
}

/// Starts what opens the file `name`, without waiting for it.
fn start_opener(mut command: std::process::Command, name: &str) -> Result<(), String> {
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut child = command.spawn().map_err(|error| format!("cannot open {name}: {error}"))?;
    // Reaped in the background: the opener ends once it has handed the file over.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The number of the folder of a kept HTML file or PDF: the `kdpage` protocol serves the page at
/// `<number>/<name>`, to open it or to preview it, and nothing outside that folder.
#[tauri::command(async)]
fn artifact_page_folder(shared: State<'_, Shared>, project: Option<String>, closed: Option<String>, group: Option<String>, name: String) -> Result<usize, String> {
    let path = artifacts::file_path(&artifacts_root(project.as_deref(), closed.as_deref())?, Kind::User, group.as_deref(), &name)?;
    shared.artifact_page.folder_of(&path)
}

/// The images the last turn of `session` proposed; none when the files cannot be found.
fn proposed_images(session: &SessionInfo, implicit_default: bool) -> Vec<String> {
    let Ok(paths) = accounts::paths() else {
        return Vec::new();
    };
    let account_dir = accounts::dir_of(&paths, &session.account, implicit_default);
    images::proposed_by(session.agent, &account_dir, &session.session_id, Path::new(&session.cwd), std::env::home_dir().as_deref())
}

fn publish(app: &AppHandle, update: refresher::Update) -> bool {
    let shared = app.state::<Shared>();
    let start = Instant::now();
    let implicit_default = update.as_ref().is_ok_and(|(snapshot, _)| snapshot.implicit_default);
    if let Ok((snapshot, _)) = &update {
        for (account, took) in &snapshot.timings {
            shared.trace.record(&format!("agents {account}"), *took);
        }
    }
    let tabs = shared.workspace().tabs.clone();
    let prefs = shared.prefs();
    let (view, to_count, resting) = {
        let mut current = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = view::apply(&current, update, tabs.watched());
        let resting = view::came_to_rest(&current, &next);
        view::propose_images(&mut next, &current, |session| proposed_images(session, implicit_default));
        let to_count = view::to_count(&next, &current);
        view::carry_changed(&mut next, &current, &HashMap::new());
        mark_asking(&mut next, implicit_default);
        view::assign(&mut next, &tabs, &prefs);
        mark_away(&mut next);
        mark_activity(&mut next, implicit_default);
        next.errors.splice(0..0, shared.startup_errors.iter().cloned());
        // The same list again (the 30-second refresh, mostly): the page has nothing to draw.
        if next == *current {
            (None, to_count, resting)
        } else {
            *current = next.clone();
            (Some(next), to_count, resting)
        }
    };
    for session in resting {
        std::thread::spawn(move || relaunch_away_opencode(&session));
    }
    let emitted = match view {
        Some(view) => {
            let emitted = post_sessions(app, &view);
            shared.trace.record(&format!("list published ({} sessions)", view.sessions.len()), start.elapsed());
            emitted
        },
        None => {
            shared.trace.record("list unchanged", start.elapsed());
            true
        },
    };
    count_changes(app, &to_count, implicit_default);
    emitted
}


/// What the away hook does for Claude Code and Codex, done by kindric for an OpenCode session that
/// came to rest: relaunched while the user is away (see `away::opencode_relaunch`).
fn relaunch_away_opencode(session: &SessionInfo) {
    let (Ok(root), Ok(overview_root), Ok(paths)) = (away::default_root(), overview::default_root(), accounts::paths()) else {
        return;
    };
    let now = away::now();
    if away::until(&root, &session.session_id).is_none_or(|until| until <= now) {
        return;
    }
    let dir = paths.account_dir(&session.account);
    let relaunched = opencode::session_messages(&dir, &session.session_id).and_then(|messages| {
        match away::opencode_relaunch(&root, &overview_root, &session.session_id, &session.cwd, &messages, now) {
            Some(text) => opencode::tell(&dir, &session.session_id, &text),
            None => Ok(()),
        }
    });
    if let Err(error) = relaunched {
        eprintln!("kindric: {} came to rest while you are away and could not be relaunched: {error}", session.title());
    }
}

/// Until when each session of `view` keeps working while the user is away; none when kindric's
/// data cannot be found.
fn mark_away(view: &mut view::ListView) {
    let root = away::default_root().ok();
    view::mark_away(view, |session| root.as_deref().and_then(|root| away::until(root, session)));
}

/// Which sessions of `view` wait for an answer, with the requests they left in the overview; a
/// folder that cannot be found leaves only the questions of Claude Code. A `kindric ask` the user
/// answered by typing into its session goes first (decision 363), and so does a question taken
/// from a reply once its session went on or no longer runs under that id (decision 734).
fn mark_asking(view: &mut view::ListView, implicit_default: bool) {
    let paths = accounts::paths().ok();
    let account_dir = |session: &str| {
        let row = view.sessions.iter().find(|row| row.session_id == session)?;
        Some(accounts::dir_of(paths.as_ref()?, &row.account, implicit_default))
    };
    let gone = |session: &str| view::no_longer_runs(view, session);
    let requested: HashSet<String> = overview::default_root()
        .map(|root| {
            overview::pending_after_typed_answers(&root, std::time::SystemTime::now(), account_dir, gone)
                .into_iter()
                .map(|request| request.session_id)
                .collect()
        })
        .unwrap_or_default();
    view::mark_asking(view, &requested);
}

/// When each session of `view` was last active, from its transcript; none when the accounts'
/// folders cannot be found.
fn mark_activity(view: &mut view::ListView, implicit_default: bool) {
    let Ok(paths) = accounts::paths() else {
        return;
    };
    view::mark_activity(view, |account, sessions| activity::last_written(&accounts::dir_of(&paths, account, implicit_default), sessions));
}

/// What `set_away` changed: the end, none when back, and what to tell the session in the user's
/// name.
#[derive(Serialize)]
struct Away {
    until: Option<i64>,
    words: String,
}

/// The user is away from `session_id` for `minutes`, or back with none: the session keeps working
/// until then (see `away`). The end shows at once in the list.
#[tauri::command]
fn set_away(app: AppHandle, shared: State<'_, Shared>, session_id: String, minutes: Option<u32>) -> Result<Away, String> {
    let _span = shared.trace.span("set_away");
    let root = away::default_root().map_err(|error| format!("cannot find kindric's data: {error}"))?;
    let until = match minutes.filter(|minutes| *minutes > 0) {
        Some(minutes) => {
            let until = away::now() + i64::from(minutes) * 60;
            away::set(&root, &session_id, until).map_err(|error| format!("cannot write {}: {error}", root.display()))?;
            Some(until)
        },
        None => {
            away::clear(&root, &session_id).map_err(|error| format!("cannot clear {}: {error}", root.display()))?;
            None
        },
    };
    let view = {
        let mut view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        mark_away(&mut view);
        view.clone()
    };
    let _ = post_sessions(&app, &view);
    Ok(Away { until, words: away::user_words(&session_id, minutes) })
}

fn overview_root() -> Result<PathBuf, String> {
    overview::default_root().map_err(|error| format!("cannot find kindric's data: {error}"))
}

/// What the sessions ask the user, oldest first: what their hooks wrote, the approvals Codex
/// sessions wait for, and the permissions and questions of OpenCode sessions. The approval of a Codex session is read from its daemon once while the
/// session waits: the page asks every second.
#[tauri::command]
async fn overview_requests(shared: State<'_, Shared>) -> Result<Vec<overview::Request>, String> {
    let _span = shared.trace.span("overview_requests");
    let mut requests = overview::live_pending(&overview_root()?, std::time::SystemTime::now());
    let waiting: Vec<SessionInfo> = {
        let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        view.sessions.iter().map(|row| row.info.clone()).filter(codex_approval::asks_approval).collect()
    };
    let unknown: Vec<SessionInfo> = {
        let mut asked = shared.codex_asked.lock().unwrap_or_else(PoisonError::into_inner);
        let still: HashSet<&str> = waiting.iter().map(|info| info.session_id.as_str()).collect();
        asked.retain(|session, _| still.contains(session.as_str()));
        waiting.into_iter().filter(|info| !asked.contains_key(&info.session_id)).collect()
    };
    if !unknown.is_empty() {
        let now = unix_now()?;
        let read = unknown.clone();
        let found = tauri::async_runtime::spawn_blocking(move || codex_approval::requests(&read, now)).await.map_err(|error| error.to_string())?;
        let mut asked = shared.codex_asked.lock().unwrap_or_else(PoisonError::into_inner);
        for info in &unknown {
            let request = found.iter().find(|request| request.session_id == info.session_id).cloned();
            asked.insert(info.session_id.clone(), request);
        }
    }
    {
        let asked = shared.codex_asked.lock().unwrap_or_else(PoisonError::into_inner);
        requests.extend(asked.values().flatten().cloned());
    }
    requests.extend(opencode_requests(&shared).await?);
    requests.sort_by_key(|request| request.asked_at);
    Ok(requests)
}

/// What the OpenCode sessions waiting for the user ask, read from their services now: a request
/// costs a few milliseconds and stays right when it is answered in the TUI. Each keeps the time it
/// was first seen.
async fn opencode_requests(shared: &Shared) -> Result<Vec<overview::Request>, String> {
    let asking: Vec<SessionInfo> = {
        let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        view.sessions.iter().map(|row| row.info.clone()).filter(opencode_request::asks).collect()
    };
    let now = unix_now()?;
    let mut found = if asking.is_empty() {
        Vec::new()
    } else {
        tauri::async_runtime::spawn_blocking(move || opencode_request::requests(&asking, now)).await.map_err(|error| error.to_string())?
    };
    let mut seen = shared.opencode_seen.lock().unwrap_or_else(PoisonError::into_inner);
    seen.retain(|id, _| found.iter().any(|request| &request.id == id));
    for request in &mut found {
        request.asked_at = *seen.entry(request.id.clone()).or_insert(request.asked_at);
    }
    Ok(found)
}

/// The user answers a permission or a question of AskUserQuestion: the hook waiting in the
/// session reads the answer and gives it to Claude Code.
#[tauri::command]
async fn answer_request(shared: State<'_, Shared>, session_id: String, id: String, answer: overview::Answer) -> Result<(), String> {
    let _span = shared.trace.span("answer_request");
    if matches!(answer, overview::Answer::Text { .. }) {
        return Err("the answer to kindric ask is typed into the session, not written for a hook".into());
    }
    if opencode_request::is_opencode_request(&id) {
        return tauri::async_runtime::spawn_blocking(move || opencode_request::answer(&id, &answer)).await.map_err(|error| error.to_string())?;
    }
    if codex_approval::is_codex_request(&id) {
        let allow = match answer {
            overview::Answer::Allow => true,
            overview::Answer::Deny => false,
            _ => return Err("a Codex session asks to allow or deny".into()),
        };
        // Read again once answered: the session asks the next one, or none.
        shared.codex_asked.lock().unwrap_or_else(PoisonError::into_inner).remove(&session_id);
        return tauri::async_runtime::spawn_blocking(move || codex_approval::answer(&id, allow)).await.map_err(|error| error.to_string())?;
    }
    overview::answer(&overview_root()?, &session_id, &id, &answer).map_err(|error| error.to_string())
}

/// What the page types into the pane that shows the session for `text`, the user's answer to
/// its `kindric ask`; `settle_request` once typed.
#[tauri::command]
fn answer_words(session_id: String, id: String, text: String) -> Result<String, String> {
    overview::typed_answer(&overview_root()?, &session_id, &id, &text)
}

/// The page typed the answer to a `kindric ask` in the pane that shows the session.
#[tauri::command]
fn settle_request(shared: State<'_, Shared>, session_id: String, id: String) -> Result<(), String> {
    let _span = shared.trace.span("settle_request");
    overview::settle(&overview_root()?, &session_id, &id).map_err(|error| format!("cannot remove the request: {error}"))
}

/// Types the answer to a `kindric ask` into a session no pane shows, as the user's message with
/// its question (`overview::answer_words`), then removes the request. Holds the session's claim
/// meanwhile, as a pane does.
#[tauri::command]
async fn type_answer(
    shared: State<'_, Shared>,
    account: String,
    short_id: String,
    session_id: String,
    id: String,
    text: String,
) -> Result<(), String> {
    let _span = shared.trace.span("type_answer");
    let implicit = implicit_default(&account)?;
    let claims = shared.claims_dir.clone()?;
    let root = overview_root()?;
    let typed = move || {
        let words = overview::typed_answer(&root, &session_id, &id, &text)?;
        type_as_user(&claims, &account, &short_id, implicit, &words)?;
        overview::settle(&root, &session_id, &id).map_err(|error| format!("cannot remove the request: {error}"))
    };
    tauri::async_runtime::spawn_blocking(typed).await.map_err(|error| error.to_string())?
}

/// Types `words` into a session no pane shows, then Enter, holding its claim meanwhile as a pane
/// does. Blocks for a few seconds.
fn type_as_user(claims: &Path, account: &str, short_id: &str, implicit: bool, words: &str) -> Result<(), String> {
    match attach::agent_of(account, implicit) {
        Agent::Codex => return attach::send_codex_message(account, short_id, words),
        Agent::OpenCode => return attach::send_opencode_message(account, short_id, words),
        Agent::ClaudeCode => {},
    }
    let key = SessionKey { account: account.to_string(), short_id: short_id.to_string() };
    let _claim = claim::claim(claims, &key)?;
    typing::type_into(&attach_command(account, short_id, implicit), words, &typing::TIMINGS).map_err(|error| format!("cannot type into {short_id}: {error}"))
}

/// Types a prompt from the control center into a session no pane shows, as the user's message.
/// Claude Code reads it even in the middle of a turn.
#[tauri::command]
async fn type_prompt(shared: State<'_, Shared>, account: String, short_id: String, text: String) -> Result<(), String> {
    let _span = shared.trace.span("type_prompt");
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("nothing to send".into());
    }
    let implicit = implicit_default(&account)?;
    let claims = shared.claims_dir.clone()?;
    tauri::async_runtime::spawn_blocking(move || type_as_user(&claims, &account, &short_id, implicit, &text)).await.map_err(|error| error.to_string())?
}

/// Counts the files the sessions of `to_count` changed, outside the lock of the list (git takes
/// tens to hundreds of milliseconds a session), then shows the counts.
fn count_changes(app: &AppHandle, to_count: &[SessionInfo], implicit_default: bool) {
    if to_count.is_empty() {
        return;
    }
    let shared = app.state::<Shared>();
    let start = Instant::now();
    let counted: HashMap<String, Option<usize>> =
        to_count.iter().map(|session| (session.session_id.clone(), changed_count(session, implicit_default))).collect();
    shared.trace.record(&format!("changes counted ({} sessions)", to_count.len()), start.elapsed());
    let view = {
        let mut current = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        view::set_changed(&mut current, &counted).then(|| current.clone())
    };
    if let Some(view) = view {
        let _ = post_sessions(app, &view);
    }
}

/// How many files `session` changed in its repositories; `None` when it cannot be told (no
/// conversation, git missing).
fn changed_count(session: &SessionInfo, implicit_default: bool) -> Option<usize> {
    blocks_of(session, implicit_default).ok().map(|blocks| changes::count(&blocks))
}

/// What `session` changed, one block per working copy, compared with the state kindric wrote
/// down when it launched it, if it did.
fn blocks_of(session: &SessionInfo, implicit_default: bool) -> Result<Vec<changes::Block>, String> {
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let account_dir = accounts::dir_of(&paths, &session.account, implicit_default);
    let recorded = session.short_id.as_deref().and_then(|short_id| {
        let data_dir = mailbox::data_dir().ok()?;
        changes::load_recorded(&data_dir, &account_dir, &session.account, short_id, &session.session_id)
    });
    changes::session_changes(&account_dir, &session.session_id, recorded.as_ref())
}

/// The files the background session `short_id` of `account` changed, for the window of
/// Ctrl+Shift+G.
#[tauri::command]
async fn session_changes(shared: State<'_, Shared>, account: String, short_id: String) -> Result<Vec<changes::Block>, String> {
    let _span = shared.trace.span("session_changes");
    let session = {
        let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
        let row = view.sessions.iter().find(|row| row.account == account && row.short_id.as_deref() == Some(short_id.as_str()));
        row.map(|row| row.info.clone()).ok_or_else(|| format!("no session {short_id}"))?
    };
    let implicit = implicit_default(&account)?;
    tauri::async_runtime::spawn_blocking(move || blocks_of(&session, implicit))
        .await
        .map_err(|error| error.to_string())?
}

/// The diff of one file of a block of `session_changes`, against the block's `base`.
#[tauri::command]
async fn file_diff(shared: State<'_, Shared>, copy: PathBuf, base: String, path: String, from: Option<String>) -> Result<String, String> {
    let _span = shared.trace.span("file_diff");
    tauri::async_runtime::spawn_blocking(move || changes::file_diff(&copy, &base, &path, from.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

/// The folders of the live sessions with their names, for the worktrees a session works in.
fn session_folders(shared: &Shared) -> Vec<(PathBuf, String)> {
    let view = shared.view.lock().unwrap_or_else(PoisonError::into_inner);
    view.sessions.iter().filter(|row| !row.directory.is_empty()).map(|row| (PathBuf::from(&row.directory), row.label.clone())).collect()
}

/// The worktrees of the repository of `project` (a tab's folder), main checkout first.
#[tauri::command]
async fn project_worktrees(shared: State<'_, Shared>, project: PathBuf) -> Result<Vec<worktrees::Worktree>, String> {
    let _span = shared.trace.span("project_worktrees");
    let sessions = session_folders(&shared);
    tauri::async_runtime::spawn_blocking(move || worktrees::list(&project, &sessions))
        .await
        .map_err(|error| error.to_string())?
}

/// What the head of a project in the control center counts.
#[derive(Serialize)]
struct ProjectFigures {
    /// The worktrees besides the main checkout; None outside a git repository or for "other".
    worktrees: Option<usize>,
    /// The files kept for the user in the project.
    artifacts: usize,
}

/// Asks git about each worktree and lists the project's artifacts, so off the window's thread.
#[tauri::command]
async fn project_figures(shared: State<'_, Shared>, project: Option<String>) -> Result<ProjectFigures, String> {
    let _span = shared.trace.span("project_figures");
    let sessions = session_folders(&shared);
    let root = artifacts_root(project.as_deref(), None)?;
    let counted = move || -> Result<ProjectFigures, String> {
        let worktrees = project.and_then(|project| worktrees::list(Path::new(&project), &sessions).ok()).map(|all| all.len().saturating_sub(1));
        Ok(ProjectFigures { worktrees, artifacts: artifacts::list(&root, Kind::User)?.len() })
    };
    tauri::async_runtime::spawn_blocking(counted).await.map_err(|error| error.to_string())?
}

/// Removes a worktree of `project` and its branch if git finds it merged; never forced.
#[tauri::command]
async fn remove_worktree(shared: State<'_, Shared>, project: PathBuf, path: PathBuf) -> Result<worktrees::BranchOutcome, String> {
    let _span = shared.trace.span("remove_worktree");
    let sessions = session_folders(&shared);
    tauri::async_runtime::spawn_blocking(move || worktrees::remove(&project, &path, &sessions))
        .await
        .map_err(|error| error.to_string())?
}

/// Runs `command` in the helper window, closing the one running before. Returns the generation
/// that `helper-ended` will carry.
fn start_helper(
    app: &AppHandle,
    shared: &Shared,
    command: &AttachCommand,
    columns: u16,
    rows: u16,
    output: u32,
) -> std::io::Result<u64> {
    let mut helper = shared.helper();
    if let Some(previous) = helper.running.take() {
        pane::detach(previous);
    }
    helper.generation += 1;
    let generation = helper.generation;
    let ended = app.clone();
    let posted = app.clone();
    let running = Pane::open(
        command,
        columns,
        rows,
        move |bytes| post_output(&posted, output, bytes),
        // Waits for the lock held here, so it always sees this one recorded.
        move || end_helper(&ended, generation),
    )?;
    helper.running = Some(running);
    Ok(generation)
}

/// Starts Claude Code in `directory` on `account`, not in the background, so that it asks whether
/// the folder is trusted; Claude Code keeps the answer.
#[tauri::command]
fn open_trust(
    app: AppHandle,
    shared: State<'_, Shared>,
    account: String,
    directory: String,
    columns: u16,
    rows: u16,
    output: u32,
) -> Result<u64, String> {
    let home = std::env::home_dir().ok_or("HOME is not set")?;
    let directory = resolve_directory(&directory, &home)?;
    let implicit = implicit_default(&account)?;
    start_helper(&app, &shared, &trust_command(&account, &directory, implicit), columns, rows, output)
        .map_err(|error| format!("cannot start Claude Code in {}: {error}", directory.display()))
}

/// Starts the login of `account`, an account of kindric-accounts; Claude Code, or Codex on a Codex
/// account, keeps the credentials.
#[tauri::command]
fn open_login(
    app: AppHandle,
    shared: State<'_, Shared>,
    account: String,
    columns: u16,
    rows: u16,
    output: u32,
) -> Result<u64, String> {
    let codex = accounts::is_codex(&accounts::paths().map_err(|error| error.to_string())?, &account);
    start_helper(&app, &shared, &login_command(&account, codex), columns, rows, output)
        .map_err(|error| format!("cannot start the login of {account}: {error}"))
}

/// Claude Code ended by itself in the helper window: answered, or quit.
fn end_helper(app: &AppHandle, generation: u64) {
    let shared = app.state::<Shared>();
    {
        let mut helper = shared.helper();
        if helper.generation != generation || helper.running.is_none() {
            return;
        }
        helper.running = None;
    }
    let _ = app.emit("helper-ended", generation);
}

#[tauri::command]
fn helper_input(shared: State<'_, Shared>, data: String) -> Result<(), String> {
    let mut helper = shared.helper();
    let running = helper.running.as_mut().ok_or("Claude Code is not running in this window")?;
    running.write(data.as_bytes()).map_err(|error| error.to_string())
}

#[tauri::command]
fn helper_resize(shared: State<'_, Shared>, columns: u16, rows: u16) -> Result<(), String> {
    let helper = shared.helper();
    let running = helper.running.as_ref().ok_or("Claude Code is not running in this window")?;
    running.resize(columns, rows).map_err(|error| error.to_string())
}

/// The helper window was closed: its Claude Code ends, what it was asked already kept.
#[tauri::command]
fn close_helper(shared: State<'_, Shared>) {
    if let Some(running) = shared.helper().running.take() {
        pane::detach(running);
    }
}

#[derive(Clone, Serialize)]
struct TerminalEnded {
    session: SessionKey,
    generation: u64,
}

/// Shows the shell of a session in the terminal `output` of the page, starting it in `directory`
/// when none runs. It goes on while the page shows something else.
#[tauri::command]
fn open_terminal(
    app: AppHandle,
    shared: State<'_, Shared>,
    session: SessionKey,
    directory: PathBuf,
    columns: u16,
    rows: u16,
    output: u32,
) -> Result<terminals::Opened, String> {
    let _span = shared.trace.span("open_terminal");
    let posted = app.clone();
    let key = session.clone();
    shared.terminals().open(
        session,
        || shell::command(&directory),
        (columns, rows),
        output,
        move |output, bytes| post_output(&posted, output, bytes),
        move |generation| end_terminal(&app, key, generation),
    )
}

/// The shell of a session ended by itself.
fn end_terminal(app: &AppHandle, session: SessionKey, generation: u64) {
    if app.state::<Shared>().terminals().ended(&session, generation) {
        let _ = app.emit("terminal-ended", TerminalEnded { session, generation });
    }
}

#[tauri::command]
fn terminal_input(shared: State<'_, Shared>, session: SessionKey, data: String) -> Result<(), String> {
    shared.terminals().write(&session, &data)
}

#[tauri::command]
fn resize_terminal(shared: State<'_, Shared>, session: SessionKey, columns: u16, rows: u16) -> Result<(), String> {
    shared.terminals().resize(&session, columns, rows)
}

/// Ends the shell of a session and what runs in it, to start another.
#[tauri::command]
fn close_terminal(shared: State<'_, Shared>, session: SessionKey) {
    shared.terminals().close(&session);
}

/// The files of the folder a session works in.
#[tauri::command(async)]
fn folder_files(shared: State<'_, Shared>, directory: PathBuf) -> Result<copy_files::Listing, String> {
    let _span = shared.trace.span("folder_files");
    copy_files::list(&directory)
}

/// The branch checked out in a folder a session works in, or null.
#[tauri::command(async)]
fn folder_branch(directory: PathBuf) -> Option<String> {
    copy_files::branch(&directory)
}

/// The text of the file `name` of a folder a session works in.
#[tauri::command(async)]
fn folder_file(directory: PathBuf, name: String) -> Result<String, String> {
    copy_files::read(&directory, &name)
}

/// Opens the file `name` of a folder a session works in: an image or a PDF with the app the
/// system gives it, anything else in a text editor.
#[tauri::command(async)]
fn open_folder_file(directory: PathBuf, name: String) -> Result<(), String> {
    let path = copy_files::path_of(&directory, &name)?;
    let command = match artifacts::shown_as(&name) {
        artifacts::Shown::Image | artifacts::Shown::Pdf => system_opener(&path),
        _ => editor_opener(&path),
    };
    start_opener(command, &name)
}

/// The pull request of the background session `short_id`, which works in `directory`: `wanted`
/// (a link of its own) when the user chose one.
#[tauri::command(async)]
fn session_pull(shared: State<'_, Shared>, account: String, short_id: String, directory: PathBuf, wanted: Option<String>) -> Result<pull::Answer, String> {
    let _span = shared.trace.span("session_pull");
    let paths = accounts::paths().map_err(|error| error.to_string())?;
    let account_dir = accounts::dir_of(&paths, &account, implicit_default(&account)?);
    Ok(pull::read(&directory, &pull::noted(&account_dir, &short_id), wanted.as_deref()))
}

/// Opens a page of GitHub a pull request names in the browser.
#[tauri::command(async)]
fn open_page(url: String) -> Result<(), String> {
    open_link(&url).map_err(|error| error.to_string())
}

/// Leaves no `claude attach`, no Claude Code in the helper window and no shell behind when the window closes.
fn detach_on_exit(app: &AppHandle, event: RunEvent) {
    if let RunEvent::Exit = event {
        let shared = app.state::<Shared>();
        shared.workspace().attached.clear();
        shared.helper().running = None;
        shared.terminals().close_all();
    }
}

/// `name` in the data directory, read at startup, and where to save it: a file that did not
/// load is reported and never written over.
fn load_file<T: DeserializeOwned + Default>(name: &str, errors: &mut Vec<String>) -> (T, Result<PathBuf, String>) {
    let path = match mailbox::data_dir() {
        Ok(directory) => directory.join(name),
        Err(error) => {
            errors.push(format!("{name} unavailable: {error}"));
            return (T::default(), Err(format!("{name} unavailable: {error}")));
        },
    };
    match store::load(&path) {
        Ok(value) => (value, Ok(path)),
        Err(error) => {
            errors.push(format!("{name} not loaded: {error}"));
            (T::default(), Err(format!("{} did not load: fix or delete it", path.display())))
        },
    }
}

/// `trace.log` in the data directory when `KINDRIC_TRACE` is set; a trace that cannot
/// be opened is reported, and the app runs without it.
fn open_trace(errors: &mut Vec<String>) -> Trace {
    if std::env::var_os(trace::VARIABLE).is_none_or(|value| value.is_empty()) {
        return Trace::off();
    }
    match mailbox::data_dir().and_then(|directory| Trace::open(&directory.join("trace.log"))) {
        Ok(trace) => trace,
        Err(error) => {
            errors.push(format!("trace.log unavailable: {error}"));
            Trace::off()
        },
    }
}

/// Set for a window started again by `update_restart`.
const RESTARTED: &str = "KINDRIC_RESTARTED";
/// How long a window started again waits for the old one before it starts anyway.
const RESTART_WAIT: Duration = Duration::from_secs(15);

/// Before any file is read: the old window writes the workspace and holds the sessions' locks
/// until it ends.
fn wait_for_the_old_window() {
    match restart_lock() {
        Ok(lock) => {
            if !self_install::wait_restart(&lock, RESTART_WAIT) {
                eprintln!("kindric-desktop: the old window did not end within {} s, starting anyway", RESTART_WAIT.as_secs());
            }
        },
        Err(error) => eprintln!("kindric-desktop: {error}"),
    }
    match programs_folder() {
        Ok(folder) => self_install::remove_old(&folder),
        Err(error) => eprintln!("kindric-desktop: {error}"),
    }
}

/// Opens the window of `tauri.conf.json`, whose `create` is false: the access to the clipboard is
/// only asked from code. Without it, WebView2 refuses the page the text to paste. Windows only:
/// macOS pastes already, Linux has `clipboard_text`. Its background is the one of the default theme, not the white
/// WebView2 shows until the page is drawn.
fn open_window(app: &tauri::App) -> tauri::Result<()> {
    for config in &app.config().app.windows {
        let window = tauri::WebviewWindowBuilder::from_config(app.handle(), config)?.on_navigation(artifact_page::stays_in_kindric);
        #[cfg(windows)]
        let window = window.enable_clipboard_access();
        window.build()?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(action) = signal::parse(&args) {
        return signal::run(action);
    }
    if std::env::var_os(RESTARTED).is_some() {
        wait_for_the_old_window();
    }
    let mut startup_errors = Vec::new();
    let timings = open_trace(&mut startup_errors);
    let asked = timings.span("launcher version");
    startup_errors.extend(accounts::check_launcher_version().err().map(|error| error.to_string()));
    drop(asked);
    let (projects, projects_file) = load_file::<Vec<Project>>("projects.json", &mut startup_errors);
    let (prefs, prefs_file) = load_file::<Prefs>("sessions.json", &mut startup_errors);
    let (saved, workspace_file) = load_file::<Saved>("workspace.json", &mut startup_errors);
    let (chosen, settings_file) = load_file::<Settings>("settings.json", &mut startup_errors);
    let ui_watch = mailbox::data_dir().map_err(|error| format!("{} is not followed: {error}", ui_file::FILE)).and_then(|directory| ui_file::watch(&directory));
    let ui_watch = ui_watch.map_err(|error| startup_errors.push(error)).ok();
    startup_errors.extend(write_ui_skill());
    startup_errors.extend(write_page_skill());
    startup_errors.extend(remove_old_workflow_skill());
    let mut restored = Tabs::with_projects(projects);
    restored.restore(&saved);
    let workspace = Workspace { tabs: restored, ..Workspace::default() };
    let shared = Shared {
        view: Mutex::new(ListView::default()),
        startup_errors,
        workspace: Mutex::new(workspace),
        projects_file,
        prefs: Mutex::new(prefs),
        prefs_file,
        workspace_file,
        saved: Mutex::new(saved),
        settings: Mutex::new(chosen),
        settings_file,
        trace: timings,
        helper: Mutex::new(Helper::default()),
        terminals: Mutex::new(Terminals::default()),
        claims_dir: mailbox::data_dir()
            .map(|directory| directory.join("attached"))
            .map_err(|error| format!("cannot tell whether another kindric window shows a session: {error}")),
        claude_facts: Mutex::new(None),
        codex_asked: Mutex::new(HashMap::new()),
        opencode_seen: Mutex::new(HashMap::new()),
        account_limits: account_limits::AccountLimits::default(),
        stats_reading: Mutex::new(()),
        outbox: outbox::Outbox::default(),
        searches: history::Searches::default(),
        artifact_page: artifact_page::Opened::default(),
        installing: Mutex::new(()),
        installed: AtomicBool::new(false),
    };
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(shared)
        .register_asynchronous_uri_scheme_protocol(artifact_page::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            let address = request.uri().path_and_query().map_or_else(String::new, ToString::to_string);
            // Off the webview's thread: a page may ask for large files.
            std::thread::spawn(move || responder.respond(app.state::<Shared>().artifact_page.respond(&address)));
        })
        .register_asynchronous_uri_scheme_protocol(ui_code::SCHEME, |_context, request, responder| {
            let path = request.uri().path().to_string();
            std::thread::spawn(move || {
                let answer = match mailbox::data_dir() {
                    Ok(directory) => ui_code::respond(&directory, &path),
                    Err(error) => ui_code::failure(format!("{}: {error}", ui_code::FILE)),
                };
                responder.respond(answer)
            });
        })
        .invoke_handler(tauri::generate_handler![
            current_list,
            take_outbox,
            filter_sessions,
            search_history,
            new_session,
            welcome_checks,
            add_messages_server,
            known_directories,
            complete_directory,
            account_agents,
            session_effective,
            projects_overview,
            set_project_sandbox,
            agents_list,
            agents_found,
            agent_take,
            agent_save,
            agent_remove,
            agent_try,
            groups_overview,
            groups_change,
            groups_undo,
            marketplace_catalog,
            marketplace_add,
            marketplace_remove,
            marketplace_installed,
            marketplace_contents,
            registry_search,
            registry_add,
            registry_remove,
            registry_sign_in,
            registry_added,
            additions_pending,
            page_edits_pending,
            page_edit_folder,
            page_edit_answer,
            addition_answer,
            memory_zone,
            tabs,
            split_pane,
            close_pane,
            focus_pane,
            focus_step,
            resize_split,
            add_project,
            rename_session,
            hide_session,
            purge_preview,
            purge_sessions,
            show_session,
            messages,
            close_tab,
            move_tab,
            tab_step,
            go_tab,
            open_session,
            drop_restore,
            settings,
            set_theme,
            follow_claude_theme,
            set_project_theme,
            set_in_all,
            custom_theme,
            ui_settings,
            ui_code,
            ui_code_approve,
            trace_enabled,
            trace,
            write_input,
            #[cfg(target_os = "linux")]
            clipboard::clipboard_text,
            resize_pane,
            image_bytes,
            memory_atlas,
            memory_health,
            memory_dismiss,
            memory_archive,
            memory_link_choices,
            memory_fix_link,
            memory_note,
            memory_search,
            memory_index_note,
            memory_uses,
            artifacts_view,
            new_artifacts,
            artifacts_seen,
            session_artifacts,
            closed_group,
            add_artifacts,
            move_artifact,
            create_artifact_group,
            rename_artifact_group,
            remove_artifact_group,
            delete_artifact,
            artifact_bytes,
            artifact_text,
            open_artifact,
            artifact_page_folder,
            open_trust,
            open_login,
            account_statuses,
            workflow_blueprints,
            workflow_blueprint,
            workflow_save,
            workflow_delete,
            workflow_runs,
            workflow_run,
            workflow_launch,
            workflow_stop,
            workflow_thread,
            workflow_helper,
            workflow_helper_say,
            workflow_helper_stop,
            workflow_helper_forget,
            account_usage,
            control_figures,
            session_detail,
            session_changes,
            file_diff,
            set_away,
            overview_requests,
            answer_request,
            answer_words,
            settle_request,
            type_answer,
            type_prompt,
            project_worktrees,
            project_figures,
            remove_worktree,
            add_account,
            set_account_key,
            ollama_models,
            forget_account,
            memory_warning,
            set_memory_warning,
            set_key,
            set_bar_folded,
            set_stats_isolated,
            stats,
            save_recap,
            helper_input,
            helper_resize,
            close_helper,
            open_terminal,
            terminal_input,
            resize_terminal,
            close_terminal,
            folder_files,
            folder_branch,
            folder_file,
            open_folder_file,
            session_pull,
            open_page,
            update_changes,
            update_install,
            update_restart
        ])
        .setup(|app| {
            let shared = app.state::<Shared>();
            shared.trace.record("starting the window", Duration::ZERO);
            let opening = shared.trace.span("open window");
            open_window(app)?;
            drop(opening);
            let handle = app.handle().clone();
            // Stopped sessions too: Ctrl+P finds them and opening one starts it again.
            refresher::spawn(true, move |update| publish(&handle, update));
            let handle = app.handle().clone();
            std::thread::spawn(move || keep_statistics(&handle));
            if let Some(watch) = ui_watch {
                let handle = app.handle().clone();
                std::thread::spawn(move || follow_ui_file(&handle, watch));
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    match built {
        Ok(app) => {
            app.run(detach_on_exit);
            ExitCode::SUCCESS
        },
        Err(error) => {
            eprintln!("kindric-desktop: {error}");
            ExitCode::FAILURE
        },
    }
}
