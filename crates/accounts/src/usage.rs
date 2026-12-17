//! How much of its limits an account has used, over five hours and over the week. Claude Code
//! gives these figures (`rate_limits`) only to the command of its status line. The sessions
//! kindric-accounts starts get settings whose status line is `kindric-accounts statusline`: it
//! writes the figures down per account, then runs the user's own status line with the same
//! input, so the user sees no difference. The user's `settings.json` is never written.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::console::hide_console;
use crate::files;
use crate::launch;
use crate::paths::Paths;
use crate::provider;
use crate::registry;
use crate::status;

/// The subcommand Claude Code runs for the status line.
pub const SUBCOMMAND: &str = "statusline";
/// Set for the user's status line: a status line that runs kindric-accounts again stops there.
const NESTED: &str = "KINDRIC_ACCOUNTS_STATUSLINE";

#[cfg(windows)]
const PROGRAM_NAMES: [&str; 2] = ["kindric-accounts.exe", "kindric-accounts"];
#[cfg(not(windows))]
const PROGRAM_NAMES: [&str; 1] = ["kindric-accounts"];

/// One window of limits, as Claude Code gives it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub used_percentage: f64,
    /// Unix seconds.
    pub resets_at: Option<i64>,
}

/// The last figures of an account. A window Claude Code left out had just been reset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    /// Unix seconds.
    pub updated_at: i64,
}

/// The share of a window used at `now`: 0 once it has been reset.
pub fn percent(window: Option<&Window>, now: i64) -> f64 {
    match window {
        Some(window) if window.resets_at.is_none_or(|resets_at| resets_at > now) => window.used_percentage,
        _ => 0.0,
    }
}

pub fn usage_file(paths: &Paths, name: &str) -> PathBuf {
    paths.data_root.join(".usage").join(format!("{name}.json"))
}

/// The last figures written down for `name`; `None` when there are none or they cannot be read.
pub fn read(paths: &Paths, name: &str) -> Option<Usage> {
    serde_json::from_str(&std::fs::read_to_string(usage_file(paths, name)).ok()?).ok()
}

/// Figures that did not change are noted again after this long, in seconds.
const HISTORY_EVERY_SECONDS: i64 = 10 * 60;
/// Figures older than this leave the history, in seconds.
const HISTORY_KEPT_SECONDS: i64 = 60 * 24 * 3600;
/// The history is cut once its oldest figures are this much older than the limit: about once a day.
const HISTORY_SLACK_SECONDS: i64 = 24 * 3600;
/// Enough to hold the last line of the history.
const HISTORY_TAIL_BYTES: u64 = 4096;

/// One line per note, the same fields as `usage_file`.
pub fn history_file(paths: &Paths, name: &str) -> PathBuf {
    paths.data_root.join(".usage").join("history").join(format!("{name}.jsonl"))
}

/// The figures noted for `name`, oldest first; lines that cannot be read are skipped.
pub fn read_history(paths: &Paths, name: &str) -> Vec<Usage> {
    let Ok(text) = std::fs::read_to_string(history_file(paths, name)) else {
        return Vec::new();
    };
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// The end of `file`, its first line perhaps cut; `None` when it cannot be read.
fn tail_of(file: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(file).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(HISTORY_TAIL_BYTES))).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    Some(String::from_utf8_lossy(&tail).into_owned())
}

fn last_noted(file: &Path) -> Option<Usage> {
    serde_json::from_str(tail_of(file)?.lines().last()?).ok()
}

fn first_noted(file: &Path) -> io::Result<Option<Usage>> {
    use std::io::BufRead;
    let mut line = String::new();
    io::BufReader::new(std::fs::File::open(file)?).read_line(&mut line)?;
    Ok(serde_json::from_str(&line).ok())
}

/// Whether `usage` says something the last note did not, or the last note is old.
fn worth_noting(last: Option<&Usage>, usage: &Usage) -> bool {
    last.is_none_or(|last| {
        last.five_hour != usage.five_hour || last.seven_day != usage.seven_day || usage.updated_at - last.updated_at >= HISTORY_EVERY_SECONDS
    })
}

/// Notes `usage` at the end of the history, then drops what is older than `HISTORY_KEPT_SECONDS`
/// once there is a day of it. Two status lines cutting and noting at the same moment can lose
/// one note.
fn note_history(file: &Path, usage: &Usage) -> io::Result<()> {
    if !worth_noting(last_noted(file).as_ref(), usage) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        files::create_private_dir(dir)?;
    }
    files::append_line(file, &serde_json::to_string(usage).map_err(io::Error::other)?)?;
    let oldest_kept = usage.updated_at - HISTORY_KEPT_SECONDS;
    if first_noted(file)?.is_some_and(|first| first.updated_at < oldest_kept - HISTORY_SLACK_SECONDS) {
        let kept: String = std::fs::read_to_string(file)?
            .lines()
            .filter(|line| serde_json::from_str::<Usage>(line).is_ok_and(|noted| noted.updated_at >= oldest_kept))
            .map(|line| format!("{line}\n"))
            .collect();
        files::write_atomic(file, &kept)?;
    }
    Ok(())
}

/// How full the context window of one session was when its status line last ran.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub used_percentage: f64,
    /// Unix seconds.
    pub updated_at: i64,
}

/// A context file untouched this long belongs to a session gone: it is removed when the account
/// writes a new one.
const CONTEXT_KEPT_SECONDS: i64 = 7 * 24 * 3600;

/// A session id as Claude Code gives it, safe as a file name.
fn is_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn context_dir(paths: &Paths, name: &str) -> PathBuf {
    paths.data_root.join(".usage").join("context").join(name)
}

/// `None` for an id that cannot be a session's.
pub fn context_file(paths: &Paths, name: &str, session_id: &str) -> Option<PathBuf> {
    is_session_id(session_id).then(|| context_dir(paths, name).join(format!("{session_id}.json")))
}

/// The last context written down for a session of `name`; `None` when there is none.
pub fn read_context(paths: &Paths, name: &str, session_id: &str) -> Option<Context> {
    serde_json::from_str(&std::fs::read_to_string(context_file(paths, name, session_id)?).ok()?).ok()
}

/// The session and its context in the status line input; `None` while Claude Code gives no
/// percentage, before the first answer.
fn context_of(input: &[u8], now: i64) -> Option<(String, Context)> {
    #[derive(Deserialize)]
    struct Input {
        session_id: Option<String>,
        context_window: Option<ContextWindow>,
    }
    #[derive(Deserialize)]
    struct ContextWindow {
        used_percentage: Option<f64>,
    }
    let input = serde_json::from_slice::<Input>(input).ok()?;
    let session = input.session_id.filter(|id| is_session_id(id))?;
    let used = input.context_window?.used_percentage.filter(|used| used.is_finite())?.clamp(0.0, 100.0);
    Some((session, Context { used_percentage: used, updated_at: now }))
}

/// Removes the context files of `dir` untouched for `CONTEXT_KEPT_SECONDS` at `now`.
fn forget_old_contexts(dir: &Path, now: i64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|since| i64::try_from(since.as_secs()).ok());
        if modified.is_some_and(|modified| now - modified > CONTEXT_KEPT_SECONDS) {
            // Another status line may have removed it first: gone all the same.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What a session of an account paid by use has cost since it started, as its status line gave it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub session_id: String,
    /// US dollars; it goes on when the session is resumed.
    pub total_usd: f64,
    /// Unix seconds.
    pub updated_at: i64,
}

/// One line each time the cost of a session of `name` grew.
pub fn cost_file(paths: &Paths, name: &str) -> PathBuf {
    paths.data_root.join(".usage").join("cost").join(format!("{name}.jsonl"))
}

/// The costs noted for `name`, oldest first; lines that cannot be read are skipped.
pub fn read_costs(paths: &Paths, name: &str) -> Vec<Cost> {
    std::fs::read_to_string(cost_file(paths, name)).map(|text| costs_in(&text)).unwrap_or_default()
}

fn costs_in(text: &str) -> Vec<Cost> {
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// The cost of the session in the status line input; `None` before it cost anything.
fn cost_of(input: &[u8], now: i64) -> Option<Cost> {
    #[derive(Deserialize)]
    struct Input {
        session_id: Option<String>,
        cost: Option<Given>,
    }
    #[derive(Deserialize)]
    struct Given {
        total_cost_usd: Option<f64>,
    }
    let input = serde_json::from_slice::<Input>(input).ok()?;
    let session_id = input.session_id.filter(|id| is_session_id(id))?;
    let total_usd = input.cost?.total_cost_usd.filter(|total| total.is_finite() && *total > 0.0)?;
    Some(Cost { session_id, total_usd, updated_at: now })
}

/// Whether an account without a provider pays by use, and when Claude Code was asked.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Billing {
    by_use: bool,
    /// Unix seconds.
    asked_at: i64,
}

/// A login may change: Claude Code is asked again after this long, in seconds.
const BILLING_KEPT_SECONDS: i64 = 10 * 60;

fn billing_file(paths: &Paths, name: &str) -> PathBuf {
    paths.data_root.join(".usage").join("billing").join(format!("{name}.json"))
}

/// Whether what Claude Code says the sessions of `name` cost is what they cost: with a key of
/// Anthropic, of the account's provider or of its login. A subscription is not paid by use, and
/// Claude Code gives the models it does not know (Ollama, OpenRouter, gateways) the price of
/// another. `ask` asks Claude Code how the account in a directory is billed; when it cannot tell,
/// the last answer stands.
fn paid_by_use(paths: &Paths, name: &str, now: i64, ask: impl Fn(&Path) -> Option<bool>) -> io::Result<bool> {
    let dir = paths.account_dir(name);
    match provider::read(&dir) {
        Ok(Some(provider)) => return Ok(provider.provider == provider::Kind::Api),
        Ok(None) => {},
        Err(_) => return Ok(false),
    }
    let file = billing_file(paths, name);
    let known = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str::<Billing>(&text).ok());
    if let Some(known) = known.filter(|known| (0..BILLING_KEPT_SECONDS).contains(&(now - known.asked_at))) {
        return Ok(known.by_use);
    }
    let by_use = ask(&dir).or(known.map(|known| known.by_use)).unwrap_or(false);
    write_json(&file, &Billing { by_use, asked_at: now })?;
    Ok(by_use)
}

/// Asks the `claude` of `PATH`.
fn ask_claude(dir: &Path) -> Option<bool> {
    status::billed_by_use(&launch::require_claude().ok()?, dir)
}

/// `costs` without those before `oldest_kept`, except the last one of a session that has some
/// after: what it costs later is counted from it.
fn recent_costs(costs: Vec<Cost>, oldest_kept: i64) -> Vec<Cost> {
    let split = costs.partition_point(|cost| cost.updated_at < oldest_kept);
    let (old, recent) = costs.split_at(split);
    let mut kept: Vec<Cost> = Vec::new();
    for (index, cost) in old.iter().enumerate() {
        let same = |other: &Cost| other.session_id == cost.session_id;
        if recent.iter().any(same) && !old[index + 1..].iter().any(same) {
            kept.push(cost.clone());
        }
    }
    kept.extend_from_slice(recent);
    kept
}

/// Whether the last line of its session in `costs` says `cost`.
fn already_noted(costs: &[Cost], cost: &Cost) -> bool {
    let last = costs.iter().rev().find(|noted| noted.session_id == cost.session_id);
    #[allow(clippy::float_cmp)] // The same figure read twice.
    last.is_some_and(|noted| noted.total_usd == cost.total_usd)
}

/// Notes `cost` unless the last line of its session already says it, then drops what is older
/// than `HISTORY_KEPT_SECONDS` once there is a day of it. Two status lines cutting and noting at
/// the same moment can lose one line: the next one of the session makes up for it.
fn note_cost(file: &Path, cost: &Cost) -> io::Result<()> {
    // A status line runs far more often than its session replies: the end of the file is enough
    // most of the time.
    if already_noted(&tail_of(file).map(|tail| costs_in(&tail)).unwrap_or_default(), cost) {
        return Ok(());
    }
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let costs = costs_in(&text);
    if already_noted(&costs, cost) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        files::create_private_dir(dir)?;
    }
    files::append_line(file, &serde_json::to_string(cost).map_err(io::Error::other)?)?;
    let oldest_kept = cost.updated_at - HISTORY_KEPT_SECONDS;
    let too_old = |noted: &Cost| noted.updated_at < oldest_kept - HISTORY_SLACK_SECONDS;
    let bases = recent_costs(costs.clone(), oldest_kept).iter().filter(|noted| noted.updated_at < oldest_kept).count();
    if costs.iter().filter(|noted| too_old(noted)).count() > bases {
        let mut text = String::new();
        for kept in recent_costs(costs, oldest_kept).iter().chain([cost]) {
            text.push_str(&serde_json::to_string(kept).map_err(io::Error::other)?);
            text.push('\n');
        }
        files::write_atomic(file, &text)?;
    }
    Ok(())
}

fn write_json(file: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        files::create_private_dir(dir)?;
    }
    files::write_atomic(file, &serde_json::to_string(value).map_err(io::Error::other)?)
}

/// The figures of the input Claude Code gives a status line; `None` without `rate_limits`
/// (an account billed by API key has none).
fn usage_of(input: &[u8], now: i64) -> Option<Usage> {
    #[derive(Deserialize)]
    struct Input {
        rate_limits: Option<Limits>,
    }
    #[derive(Deserialize)]
    struct Limits {
        five_hour: Option<RawWindow>,
        seven_day: Option<RawWindow>,
    }
    #[derive(Deserialize)]
    struct RawWindow {
        used_percentage: Option<f64>,
        resets_at: Option<f64>,
    }
    let window = |raw: Option<RawWindow>| {
        let raw = raw?;
        let used = raw.used_percentage.filter(|used| used.is_finite())?.clamp(0.0, 100.0);
        // Whole seconds: the cast saturates on a value out of range.
        #[allow(clippy::cast_possible_truncation)]
        let resets_at = raw.resets_at.filter(|at| at.is_finite()).map(|at| at as i64);
        Some(Window { used_percentage: used, resets_at })
    };
    let limits = serde_json::from_slice::<Input>(input).ok()?.rate_limits?;
    Some(Usage { five_hour: window(limits.five_hour), seven_day: window(limits.seven_day), updated_at: now })
}

/// The account a status line runs for: the last part of `CLAUDE_CONFIG_DIR`, when that is the
/// directory of an account of the list.
fn account_of(paths: &Paths, config_dir: Option<&OsStr>) -> Option<String> {
    let dir = Path::new(config_dir?);
    let name = dir.file_name()?.to_str()?.to_string();
    let listed = registry::account_exists(paths, &name).unwrap_or(false);
    (listed && paths.account_dir(&name) == dir).then_some(name)
}

/// Writes down the figures of `input` for the account of `config_dir`, how full the context of its
/// session is, and what it cost when the account is paid by use. Nothing to write is not an error.
pub fn record(paths: &Paths, config_dir: Option<&OsStr>, input: &[u8], now: i64) -> io::Result<()> {
    record_asking(paths, config_dir, input, now, ask_claude)
}

fn record_asking(paths: &Paths, config_dir: Option<&OsStr>, input: &[u8], now: i64, ask: impl Fn(&Path) -> Option<bool>) -> io::Result<()> {
    let Some(name) = account_of(paths, config_dir) else {
        return Ok(());
    };
    // A history that cannot be written leaves the context to note all the same.
    let mut history = Ok(());
    let usage = usage_of(input, now);
    // Claude Code gives limits to subscriptions only: asking about those is needless.
    let subscription = usage.is_some();
    if let Some(usage) = usage {
        write_json(&usage_file(paths, &name), &usage)?;
        history = note_history(&history_file(paths, &name), &usage)
            .map_err(|error| io::Error::new(error.kind(), format!("history of {name}: {error}")));
    }
    let mut cost_noted = Ok(());
    if let Some(cost) = cost_of(input, now).filter(|_| !subscription) {
        cost_noted = paid_by_use(paths, &name, now, ask)
            .and_then(|by_use| if by_use { note_cost(&cost_file(paths, &name), &cost) } else { Ok(()) })
            .map_err(|error| io::Error::new(error.kind(), format!("costs of {name}: {error}")));
    }
    if let Some((session, context)) = context_of(input, now)
        && let Some(file) = context_file(paths, &name, &session)
    {
        let first = !file.exists();
        write_json(&file, &context)?;
        if first {
            forget_old_contexts(&context_dir(paths, &name), now);
        }
    }
    history.and(cost_noted)
}

/// The command of the user's status line, in `~/.claude/settings.json`.
fn user_statusline(paths: &Paths) -> Option<String> {
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(paths.shared_root.join("settings.json")).ok()?).ok()?;
    let command = settings.get("statusLine")?.get("command")?.as_str()?.trim();
    (!command.is_empty()).then(|| command.to_string())
}

#[cfg(not(windows))]
fn shell(command: &str) -> Command {
    // Console: none, not Windows.
    let mut shell = Command::new("sh");
    shell.arg("-c").arg(command);
    shell
}

/// Claude Code on Windows runs hooks through Git Bash when it is there; not tried.
/// Console: the one of the session, whose status line this is.
#[cfg(windows)]
fn shell(command: &str) -> Command {
    let path = std::env::var_os("PATH").unwrap_or_default();
    match launch::find_in(&path, &["bash.exe"]) {
        Some(bash) => {
            let mut shell = Command::new(bash);
            shell.arg("-c").arg(command);
            shell
        },
        None => {
            let mut shell = Command::new("cmd");
            shell.arg("/C").arg(command);
            shell
        },
    }
}

/// Runs the user's status line with `input` and returns what it prints and its exit code.
/// `None` when there is none to run, or when this is already the user's status line calling
/// kindric-accounts again.
pub fn run_user_statusline(paths: &Paths, input: &[u8]) -> io::Result<Option<(Vec<u8>, i32)>> {
    if std::env::var_os(NESTED).is_some() {
        return Ok(None);
    }
    let Some(command) = user_statusline(paths) else {
        return Ok(None);
    };
    let mut child = shell(&command).env(NESTED, "1").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // A status line that does not read its input closes it early: not an error.
        let _ = stdin.write_all(input);
    }
    let output = child.wait_with_output()?;
    Ok(Some((output.stdout, output.status.code().unwrap_or(1))))
}

/// `"<kindric-accounts>" statusline`, the status line of the sessions kindric-accounts starts:
/// this program when it is kindric-accounts, else the one in `PATH` when it is recent enough to
/// know `statusline` (an older one would break the status line). `None` otherwise.
pub fn wrapper_command() -> Option<String> {
    let program = current_program().or_else(|| program_in_path().filter(|program| knows_statusline(program)))?;
    Some(format!("\"{}\" {SUBCOMMAND}", program.display()))
}

/// This program when it is kindric-accounts.
fn current_program() -> Option<PathBuf> {
    std::env::current_exe().ok().filter(|exe| exe.file_stem().is_some_and(|stem| stem == "kindric-accounts"))
}

fn program_in_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    launch::find_in(&path, &PROGRAM_NAMES)
}

/// kindric-accounts itself, or the one in `PATH`: what a session runs to get its key.
pub fn program() -> Option<PathBuf> {
    current_program().or_else(program_in_path)
}

/// The first version of kindric-accounts with `statusline`.
const STATUSLINE_SINCE: (u32, u32, u32) = (2, 1, 0);

/// Whether `program --version` says `kindric-accounts X.Y.Z` with a version that has `statusline`.
fn knows_statusline(program: &Path) -> bool {
    let mut command = Command::new(program);
    hide_console(&mut command);
    command.arg("--version").stdin(Stdio::null()).stderr(Stdio::null());
    let Ok(output) = command.output() else {
        return false;
    };
    version_of(&String::from_utf8_lossy(&output.stdout)).is_some_and(|version| version >= STATUSLINE_SINCE)
}

/// `kindric-accounts 2.1.0` → (2, 1, 0).
fn version_of(output: &str) -> Option<(u32, u32, u32)> {
    let mut parts = output.trim().strip_prefix("kindric-accounts ")?.split('.').map(str::parse::<u32>);
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Ok(major)), Some(Ok(minor)), Some(Ok(patch)), None) => Some((major, minor, patch)),
        _ => None,
    }
}

/// `settings` (a `settings.json`) with its status line replaced by `command`; what else it holds
/// is kept, its `padding` too. Settings that do not parse are left out: the second value says why.
pub fn with_statusline(settings: Option<&str>, command: &str) -> (String, Option<String>) {
    with_additions(settings, Some(command), &KindricHooks::default())
}

/// The hooks of `kindric` set on a session, each when the `kindric` in `PATH` has it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KindricHooks {
    /// Tells a session of its unread messages.
    pub unread: Option<String>,
    /// Keeps a session working while the user is away.
    pub away: Option<String>,
    /// Wakes a session at rest when a message asks it to.
    pub wake: Option<String>,
    /// Puts the questions Claude Code asks on a session's screen in kindric's overview, and gives
    /// back the user's answer from there.
    pub permission: Option<String>,
    /// Tells a session, when it starts, how to ask the user through the overview.
    pub start: Option<String>,
    /// Asks a session, once per turn, to keep for the user the pages and images it made.
    pub artifacts: Option<String>,
    /// Has a long turn make its task list, which kindric's page shows.
    pub tasks: Option<String>,
    /// Puts in kindric's overview the question a session's reply asks, when Claude Code classed
    /// its turn as waiting for the user.
    pub question: Option<String>,
    /// Refuses before it runs what a rule of the user forbids: changing the environment, writing
    /// over a decision, git that writes, a model server started by hand, what the rules the user
    /// asked for forbid; gives a session, with each message of the user, the
    /// reminders of those rules that fit it; and sends back a reply that gives a forbidden command.
    pub guard: Option<String>,
    /// Tools of kindric's MCP server allowed without asking: those that find and add servers and
    /// plugins (decisions 723, 724) and those that read the workflows (812). Not a hook: given
    /// with them.
    pub kindric_tools: bool,
    /// Tells a session, when it starts, that kindric manages its MCP servers, skills and mods and
    /// how it adds one (decision 725).
    pub manage: Option<String>,
}

impl KindricHooks {
    pub(crate) fn is_empty(&self) -> bool {
        [&self.unread, &self.away, &self.wake, &self.permission, &self.start, &self.manage, &self.artifacts, &self.question, &self.tasks, &self.guard]
            .iter()
            .all(|hook| hook.is_none())
            && !self.kindric_tools
    }
}

/// `settings` with the status line replaced by `statusline` and kindric's `hooks` added, each when
/// given. What else the settings hold is kept, the user's own hooks too.
pub fn with_additions(settings: Option<&str>, statusline: Option<&str>, hooks: &KindricHooks) -> (String, Option<String>) {
    let (mut settings, problem) = match settings.map(serde_json::from_str::<Map<String, Value>>) {
        Some(Ok(settings)) => (settings, None),
        Some(Err(error)) => (Map::new(), Some(error.to_string())),
        None => (Map::new(), None),
    };
    if let Some(command) = statusline {
        let mut line = Map::new();
        line.insert("type".into(), Value::from("command"));
        line.insert("command".into(), Value::from(command));
        if let Some(padding) = settings.get("statusLine").and_then(|line| line.get("padding")) {
            line.insert("padding".into(), padding.clone());
        }
        settings.insert("statusLine".into(), Value::Object(line));
    }
    if let Some(command) = &hooks.unread {
        add_hook(&mut settings, &UNREAD_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.away {
        add_hook(&mut settings, &AWAY_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.wake {
        // In the background: Claude Code wakes the session when it exits with code 2.
        let hook = serde_json::json!({ "type": "command", "command": command, "asyncRewake": true, "timeout": WAIT_SECONDS });
        add_hook(&mut settings, &WAKE_EVENTS, &hook);
        allow_tool(&mut settings, READ_MESSAGES_TOOL);
    }
    if hooks.kindric_tools {
        for tool in ADD_TOOLS.iter().chain(&[EDIT_TOOL]).chain(&WORKFLOW_READ_TOOLS) {
            allow_tool(&mut settings, tool);
        }
    }
    if let Some(command) = &hooks.permission {
        // Waits for the user's answer: as long as a day, as for the wait above.
        let hook = serde_json::json!({ "type": "command", "command": command, "timeout": WAIT_SECONDS });
        add_hook(&mut settings, &PERMISSION_EVENTS, &hook);
    }
    if let Some(command) = &hooks.start {
        add_hook(&mut settings, &START_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.manage {
        add_hook(&mut settings, &START_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.question {
        add_hook(&mut settings, &QUESTION_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.artifacts {
        add_hook(&mut settings, &ARTIFACT_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.tasks {
        add_hook(&mut settings, &TASK_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    if let Some(command) = &hooks.guard {
        add_hook(&mut settings, &GUARD_EVENTS, &serde_json::json!({ "type": "command", "command": command }));
    }
    let text = serde_json::to_string_pretty(&Value::Object(settings)).unwrap_or_default();
    (text, problem)
}

/// The events the hook of kindric's messages runs on: before each prompt, after each tool.
const UNREAD_EVENTS: [(&str, Option<&str>); 2] = [("UserPromptSubmit", None), ("PostToolUse", None)];

/// The events the hook of the user being away runs on, with the tools they are limited to: the end
/// of a turn; each shell command, whatever the permission mode, to refuse what waits for the user;
/// each question Claude Code would ask, to answer it in their place.
const AWAY_EVENTS: [(&str, Option<&str>); 3] = [("Stop", None), ("PreToolUse", Some("Bash")), ("PermissionRequest", None)];

/// The events the wait for a message that wakes a session starts on: when it ends a turn, and when
/// it starts or starts again, so that a session that has not ended a turn yet waits too.
const WAKE_EVENTS: [(&str, Option<&str>); 2] = [("Stop", None), ("SessionStart", None)];

/// The event of the overview's questions: each question Claude Code would ask on the screen.
const PERMISSION_EVENTS: [(&str, Option<&str>); 1] = [("PermissionRequest", None)];

/// The event of the overview's instruction: when a session starts.
const START_EVENTS: [(&str, Option<&str>); 1] = [("SessionStart", None)];

/// The event of the task list: before each tool, whatever it is.
const TASK_EVENTS: [(&str, Option<&str>); 1] = [("PreToolUse", None)];
/// The events of the guard: before each shell command and each file a tool writes; before
/// each message of the user, for the reminders of the user's rules (decision 826); when a turn
/// ends, for the commands its reply gives the user.
const GUARD_EVENTS: [(&str, Option<&str>); 3] =
    [("PreToolUse", Some("Bash|Write|Edit|MultiEdit|NotebookEdit")), ("UserPromptSubmit", None), ("Stop", None)];

/// The event of the question a reply asks: when the turn ends.
const QUESTION_EVENTS: [(&str, Option<&str>); 1] = [("Stop", None)];

/// The event of the question about the files a turn made: when it ends.
const ARTIFACT_EVENTS: [(&str, Option<&str>); 1] = [("Stop", None)];

/// How long a session at rest waits for such a message, in seconds: a day. Claude Code stops the
/// wait after it; the next turn starts a new one.
const WAIT_SECONDS: u32 = 24 * 60 * 60;

/// The tool a session woken by a message calls first. Allowed, so that it reads without the user,
/// who is not there (264); sending a message stays asked.
const READ_MESSAGES_TOOL: &str = "mcp__kindric__read_messages";

/// The tools that find and add servers and plugins through kindric: the search only reads, and
/// what is added goes through kindric's own window (decisions 723, 724).
const ADD_TOOLS: [&str; 2] = ["mcp__kindric__search", "mcp__kindric__add"];

/// The tools that read the workflows and their runs (812). Launching and stopping one stay asked.
const WORKFLOW_READ_TOOLS: [&str; 2] = ["mcp__kindric__list_workflows", "mcp__kindric__read_run"];

/// The tool that shows the user a page to change: it opens kindric's window and changes nothing, the
/// user answers there.
const EDIT_TOOL: &str = "mcp__kindric__edit_page";

/// Allows `tool` without asking, after the user's own rules. Permissions that are not in Claude
/// Code's form are left as they are.
fn allow_tool(settings: &mut Map<String, Value>, tool: &str) {
    let permissions = settings.entry("permissions").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(permissions) = permissions else {
        return;
    };
    let allow = permissions.entry("allow").or_insert_with(|| Value::Array(Vec::new()));
    let Value::Array(allow) = allow else {
        return;
    };
    let tool = Value::from(tool);
    if !allow.contains(&tool) {
        allow.push(tool);
    }
}

/// Adds `hook` to the hooks of `events`, after the user's, limited to a tool when one is given.
/// Hooks that are not in Claude Code's form are left as they are, without this one.
fn add_hook(settings: &mut Map<String, Value>, events: &[(&str, Option<&str>)], hook: &Value) {
    let hooks = settings.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(hooks) = hooks else {
        return;
    };
    for &(event, tool) in events {
        let groups = hooks.entry(event).or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(groups) = groups {
            let mut group = serde_json::json!({ "hooks": [hook] });
            if let (Some(tool), Value::Object(fields)) = (tool, &mut group) {
                fields.insert("matcher".into(), Value::from(tool));
            }
            groups.push(group);
        }
    }
}

#[cfg(windows)]
const KINDRIC_NAMES: [&str; 2] = ["kindric.exe", "kindric"];
#[cfg(not(windows))]
const KINDRIC_NAMES: [&str; 1] = ["kindric"];

/// The `kindric` in `PATH`.
pub fn kindric_program() -> Option<PathBuf> {
    launch::find_in(&std::env::var_os("PATH").unwrap_or_default(), &KINDRIC_NAMES)
}

/// Whether `kindric` runs the messages server of a Codex or OpenCode account (`mcp --account`). An
/// older one answers with its usage and exit code 2: the agent would then fail to start the server.
/// With no input, a recent one stops at once and exits 0.
pub fn runs_mcp_for(kindric: &Path, account: &str) -> bool {
    let mut probe = Command::new(kindric);
    hide_console(&mut probe);
    probe.args(["mcp", "--account", account]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    probe.status().is_ok_and(|status| status.success())
}

/// kindric's hooks for a session: `"<kindric>" unread`, `away-hook`, `wait-message`,
/// `permission-hook`, `overview-start`, `question-check`, `artifact-check`, `task-check` and `guard-hook`, each when
/// the `kindric` in `PATH` has it. An older one would answer with its usage and exit code 2, which
/// Claude Code shows to Claude after every tool: each is tried once, with no input, and must exit 0.
pub fn kindric_hooks() -> KindricHooks {
    let Some(kindric) = kindric_program() else {
        return KindricHooks::default();
    };
    let answering = |subcommand: &str| {
        let mut probe = Command::new(&kindric);
        hide_console(&mut probe);
        probe.arg(subcommand).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let answers = probe.status().is_ok_and(|status| status.success());
        answers.then(|| format!("\"{}\" {subcommand}", kindric.display()))
    };
    KindricHooks {
        unread: answering("unread"),
        away: answering("away-hook"),
        wake: answering("wait-message"),
        permission: answering("permission-hook"),
        start: answering("overview-start"),
        artifacts: answering("artifact-check"),
        tasks: answering("task-check"),
        question: answering("question-check"),
        guard: answering("guard-hook"),
        kindric_tools: true,
        manage: answering("manage-start"),
    }
}

/// The settings file of a session of `name`, written to `.shared-settings/<name>.json`: `base`
/// (an isolated account's file, already written there) or else `~/.claude/settings.json`, with
/// the status line `wrapper` and kindric's `hooks`, each when given. `None` leaves the session as
/// before, with the reason in `warnings` when something went wrong.
pub fn settings_file(
    paths: &Paths,
    name: &str,
    base: Option<&Path>,
    wrapper: Option<&str>,
    hooks: &KindricHooks,
    warnings: &mut Vec<String>,
) -> Option<PathBuf> {
    if wrapper.is_none() && hooks.is_empty() {
        return None;
    }
    let source = base.map_or_else(|| paths.shared_root.join("settings.json"), Path::to_path_buf);
    let text = match std::fs::read_to_string(&source) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            warnings.push(format!("usage of {name} not followed: cannot read {}: {error}", source.display()));
            return None;
        },
    };
    let (content, problem) = with_additions(text.as_deref(), wrapper, hooks);
    if let Some(problem) = problem {
        warnings.push(format!("usage of {name} not followed: {}: {problem}", source.display()));
        return None;
    }
    let file = paths.shared_settings_file(name);
    let written = file.parent().map_or(Ok(()), files::create_private_dir).and_then(|()| files::write_atomic(&file, &content));
    match written {
        Ok(()) => Some(file),
        Err(error) => {
            warnings.push(format!("usage of {name} not followed: cannot write {}: {error}", file.display()));
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::files::test_dir;

    fn setup(label: &str, accounts: &[&str]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("usage-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home").join(".claude"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for account in accounts {
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        (root, paths)
    }

    const INPUT: &str = r#"{"model":{"id":"x"},"rate_limits":{"five_hour":{"used_percentage":34.5,"resets_at":1794409800},"seven_day":{"used_percentage":16,"resets_at":1794800000}}}"#;

    #[test]
    fn the_figures_are_read_from_the_status_line_input() {
        let usage = usage_of(INPUT.as_bytes(), 1_794_400_000).unwrap();
        assert_eq!(usage.five_hour, Some(Window { used_percentage: 34.5, resets_at: Some(1_794_409_800) }));
        assert_eq!(usage.seven_day, Some(Window { used_percentage: 16.0, resets_at: Some(1_794_800_000) }));
        assert_eq!(usage.updated_at, 1_794_400_000);
        let reset = usage_of(br#"{"rate_limits":{"seven_day":{"used_percentage":3}}}"#, 0).unwrap();
        assert_eq!((reset.five_hour, reset.seven_day.map(|window| window.used_percentage)), (None, Some(3.0)));
        assert_eq!(usage_of(br#"{"model":{}}"#, 0), None, "no limits: billed by API key");
        assert_eq!(usage_of(b"{broken", 0), None);
    }

    #[test]
    fn only_a_recent_kindric_accounts_gets_the_status_line() {
        assert_eq!(version_of("kindric-accounts 2.1.0\n"), Some((2, 1, 0)));
        assert!(version_of("kindric-accounts 2.0.0").is_some_and(|version| version < STATUSLINE_SINCE));
        assert!(version_of("kindric-accounts 2.10.3").is_some_and(|version| version >= STATUSLINE_SINCE));
        assert_eq!(version_of("claude 2.1.0"), None);
        assert_eq!(version_of("kindric-accounts 2.1"), None);
    }

    #[test]
    fn the_context_of_the_session_is_read_from_the_status_line_input() {
        let input = br#"{"session_id":"5af07e42-aa11","context_window":{"used_percentage":64.4,"context_window_size":200000}}"#;
        assert_eq!(context_of(input, 9), Some(("5af07e42-aa11".to_string(), Context { used_percentage: 64.4, updated_at: 9 })));
        assert_eq!(context_of(br#"{"session_id":"s1","context_window":{"context_window_size":200000}}"#, 0), None, "no answer yet");
        assert_eq!(context_of(br#"{"session_id":"../up","context_window":{"used_percentage":1}}"#, 0), None);
        assert_eq!(context_of(br#"{"context_window":{"used_percentage":1}}"#, 0), None);
    }

    #[test]
    fn the_context_is_written_per_session_and_old_ones_go() {
        let (root, paths) = setup("context", &["work"]);
        let work = paths.account_dir("work").into_os_string();
        let input = |session: &str, used: u32| format!(r#"{{"session_id":"{session}","context_window":{{"used_percentage":{used}}}}}"#);
        record(&paths, Some(&work), input("gone", 90).as_bytes(), 1_000).unwrap();
        let gone = context_file(&paths, "work", "gone").unwrap();
        let week_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        fs::OpenOptions::new().write(true).open(&gone).unwrap().set_modified(week_ago).unwrap();
        let later = 1_000 + CONTEXT_KEPT_SECONDS + 1;
        record(&paths, Some(&work), input("s1", 12).as_bytes(), later).unwrap();
        assert_eq!(read_context(&paths, "work", "s1"), Some(Context { used_percentage: 12.0, updated_at: later }));
        assert!(!gone.exists(), "a session untouched for a week is forgotten");
        assert_eq!(read(&paths, "work"), None, "no rate_limits: the limits are left alone");
        assert_eq!(read_context(&paths, "work", "../s1"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_window_counts_until_it_is_reset() {
        let window = Window { used_percentage: 34.0, resets_at: Some(100) };
        assert_eq!(percent(Some(&window), 99), 34.0);
        assert_eq!(percent(Some(&window), 100), 0.0);
        assert_eq!(percent(None, 0), 0.0);
    }

    #[test]
    fn figures_are_written_for_an_account_of_the_list_only() {
        let (root, paths) = setup("record", &["work"]);
        let work = paths.account_dir("work").into_os_string();
        record(&paths, Some(&work), INPUT.as_bytes(), 1_794_400_000).unwrap();
        assert_eq!(read(&paths, "work").and_then(|usage| usage.five_hour).map(|window| window.used_percentage), Some(34.5));

        let stranger = root.join("elsewhere").join("work").into_os_string();
        let other = paths.account_dir("other").into_os_string();
        for config_dir in [Some(stranger.as_os_str()), Some(other.as_os_str()), None] {
            record(&paths, config_dir, INPUT.as_bytes(), 1).unwrap();
        }
        assert_eq!(read(&paths, "work").map(|usage| usage.updated_at), Some(1_794_400_000));
        assert_eq!(read(&paths, "other"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_unread_hook_comes_after_the_users_own_hooks() {
        let settings = r#"{"hooks":{"PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"mine"}]}],"Stop":[]}}"#;
        let hooks = KindricHooks {
            unread: Some("\"/bin/kindric\" unread".into()),
            away: Some("\"/bin/kindric\" away-hook".into()),
            wake: Some("\"/bin/kindric\" wait-message".into()),
            ..KindricHooks::default()
        };
        let (text, problem) = with_additions(Some(settings), None, &hooks);
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(problem, None);
        assert_eq!(value["hooks"]["PostToolUse"][0]["hooks"][0]["command"], "mine");
        assert_eq!(value["hooks"]["PostToolUse"][1]["hooks"][0]["command"], "\"/bin/kindric\" unread");
        assert_eq!(value["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"], "\"/bin/kindric\" unread");
        assert_eq!(value["hooks"]["Stop"][0]["hooks"][0]["command"], "\"/bin/kindric\" away-hook");
        assert!(value["hooks"]["Stop"][0]["hooks"][0].get("asyncRewake").is_none(), "the away hook blocks the stop");
        let wait = &value["hooks"]["Stop"][1]["hooks"][0];
        assert_eq!(wait["command"], "\"/bin/kindric\" wait-message");
        assert_eq!(wait["asyncRewake"], true, "waits in the background");
        assert_eq!(wait["timeout"], 86_400);
        assert_eq!(value["hooks"]["Stop"].as_array().map(Vec::len), Some(2));
        assert_eq!(&value["hooks"]["SessionStart"][0]["hooks"][0], wait, "a session that has not ended a turn waits too");
        assert_eq!(value["hooks"]["PreToolUse"][0]["matcher"], "Bash", "only shell commands are looked at");
        assert_eq!(value["hooks"]["PreToolUse"][0]["hooks"][0]["command"], "\"/bin/kindric\" away-hook");
        assert_eq!(value["hooks"]["PermissionRequest"][0]["hooks"][0]["command"], "\"/bin/kindric\" away-hook");
        assert!(value["hooks"]["PermissionRequest"][0].get("matcher").is_none(), "every question");
        assert!(value["hooks"]["UserPromptSubmit"][0].get("matcher").is_none());
        assert!(value.get("statusLine").is_none(), "no status line asked");
        let (odd, _) = with_additions(Some(r#"{"hooks":"not hooks"}"#), None, &hooks);
        assert_eq!(serde_json::from_str::<Value>(&odd).unwrap()["hooks"], "not hooks", "left as it is");
    }

    /// The hook of absence answers at once while the user is away; the overview's waits for the
    /// user otherwise. Claude Code runs both on each question.
    #[test]
    fn the_overview_hooks_come_after_the_away_hook() {
        let hooks = KindricHooks {
            away: Some("k away-hook".into()),
            permission: Some("k permission-hook".into()),
            start: Some("k overview-start".into()),
            ..KindricHooks::default()
        };
        let settings = r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#;
        let (text, _) = with_additions(Some(settings), None, &hooks);
        let value: Value = serde_json::from_str(&text).unwrap();
        let asked = &value["hooks"]["PermissionRequest"];
        assert_eq!(asked[0]["hooks"][0]["command"], "k away-hook");
        assert_eq!(asked[1]["hooks"][0]["command"], "k permission-hook");
        assert_eq!(asked[1]["hooks"][0]["timeout"], 86_400, "waits for the user up to a day");
        assert!(asked[1].get("matcher").is_none(), "every question, AskUserQuestion included");
        assert_eq!(value["hooks"]["SessionStart"][0]["hooks"][0]["command"], "mine");
        assert_eq!(value["hooks"]["SessionStart"][1]["hooks"][0]["command"], "k overview-start");
        assert!(value.get("permissions").is_none(), "nothing allowed by them");
        let start_only = KindricHooks { start: Some("k overview-start".into()), ..KindricHooks::default() };
        assert!(!start_only.is_empty(), "enough for a settings file");
    }

    #[test]
    fn the_artifact_check_comes_after_the_other_stop_hooks() {
        let hooks = KindricHooks {
            away: Some("k away-hook".into()),
            artifacts: Some("k artifact-check".into()),
            ..KindricHooks::default()
        };
        let settings = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#;
        let (text, _) = with_additions(Some(settings), None, &hooks);
        let value: Value = serde_json::from_str(&text).unwrap();
        let stop = &value["hooks"]["Stop"];
        assert_eq!(stop[0]["hooks"][0]["command"], "mine");
        assert_eq!(stop[1]["hooks"][0]["command"], "k away-hook");
        assert_eq!(stop[2]["hooks"][0], serde_json::json!({ "type": "command", "command": "k artifact-check" }), "blocks the stop, in the foreground");
        assert!(stop[2].get("matcher").is_none());
        assert_eq!(value["hooks"].as_object().map(Map::len), Some(3), "Stop, and the away hook's own two");
        let alone = KindricHooks { artifacts: Some("k artifact-check".into()), ..KindricHooks::default() };
        assert!(!alone.is_empty(), "enough for a settings file");
    }

    #[test]
    fn the_task_check_runs_before_every_tool_after_the_user_s_hooks() {
        let hooks = KindricHooks { away: Some("k away-hook".into()), tasks: Some("k task-check".into()), ..KindricHooks::default() };
        let settings = r#"{"hooks":{"PreToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"mine"}]}]}}"#;
        let (text, _) = with_additions(Some(settings), None, &hooks);
        let pre = &serde_json::from_str::<Value>(&text).unwrap()["hooks"]["PreToolUse"];
        assert_eq!(pre[0]["hooks"][0]["command"], "mine");
        assert_eq!(pre[1]["matcher"], "Bash", "the away hook, shell commands only");
        assert_eq!(pre[2]["hooks"][0], serde_json::json!({ "type": "command", "command": "k task-check" }));
        assert!(pre[2].get("matcher").is_none(), "every tool");
        let alone = KindricHooks { tasks: Some("k task-check".into()), ..KindricHooks::default() };
        assert!(!alone.is_empty(), "enough for a settings file");
    }

    #[test]
    fn the_guard_runs_before_shell_commands_and_written_files_after_the_user_s_hooks() {
        let hooks = KindricHooks { away: Some("k away-hook".into()), guard: Some("k guard-hook".into()), ..KindricHooks::default() };
        let settings = r#"{"hooks":{"PreToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"mine"}]}]}}"#;
        let (text, _) = with_additions(Some(settings), None, &hooks);
        let pre = &serde_json::from_str::<Value>(&text).unwrap()["hooks"]["PreToolUse"];
        assert_eq!(pre[0]["hooks"][0]["command"], "mine");
        assert_eq!(pre[1]["hooks"][0]["command"], "k away-hook");
        assert_eq!(pre[2]["hooks"][0], serde_json::json!({ "type": "command", "command": "k guard-hook" }));
        assert_eq!(pre[2]["matcher"], "Bash|Write|Edit|MultiEdit|NotebookEdit");
        let stop = &serde_json::from_str::<Value>(&text).unwrap()["hooks"]["Stop"];
        assert_eq!(stop[0]["hooks"][0]["command"], "k away-hook");
        assert_eq!(stop[1]["hooks"][0]["command"], "k guard-hook", "the commands a reply gives the user");
        let prompt = &serde_json::from_str::<Value>(&text).unwrap()["hooks"]["UserPromptSubmit"];
        assert_eq!(prompt[0]["hooks"][0]["command"], "k guard-hook", "the reminders of the user's rules");
        assert!(prompt[0].get("matcher").is_none(), "every message");
        let alone = KindricHooks { guard: Some("k guard-hook".into()), ..KindricHooks::default() };
        assert!(!alone.is_empty(), "enough for a settings file");
    }

    #[test]
    fn the_question_check_comes_before_the_artifact_check() {
        let hooks = KindricHooks {
            question: Some("k question-check".into()),
            artifacts: Some("k artifact-check".into()),
            ..KindricHooks::default()
        };
        let settings = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#;
        let (text, _) = with_additions(Some(settings), None, &hooks);
        let stop = &serde_json::from_str::<Value>(&text).unwrap()["hooks"]["Stop"];
        assert_eq!(stop[0]["hooks"][0]["command"], "mine");
        assert_eq!(stop[1]["hooks"][0], serde_json::json!({ "type": "command", "command": "k question-check" }), "in the foreground, quick");
        assert_eq!(stop[2]["hooks"][0]["command"], "k artifact-check");
        let alone = KindricHooks { question: Some("k question-check".into()), ..KindricHooks::default() };
        assert!(!alone.is_empty(), "enough for a settings file");
    }

    #[test]
    fn a_session_that_can_be_woken_reads_its_messages_without_asking() {
        let wake = KindricHooks { wake: Some("k wait-message".into()), ..KindricHooks::default() };
        let settings = r#"{"permissions":{"allow":["Bash(ls)"],"deny":["Read(//secret/**)"],"defaultMode":"acceptEdits"}}"#;
        let (text, _) = with_additions(Some(settings), None, &wake);
        let permissions = &serde_json::from_str::<Value>(&text).unwrap()["permissions"];
        assert_eq!(permissions["allow"], serde_json::json!(["Bash(ls)", "mcp__kindric__read_messages"]), "after the user's rules");
        assert_eq!(permissions["deny"][0], "Read(//secret/**)");
        assert_eq!(permissions["defaultMode"], "acceptEdits");
        let (again, _) = with_additions(Some(&text), None, &wake);
        assert_eq!(serde_json::from_str::<Value>(&again).unwrap()["permissions"]["allow"].as_array().map(Vec::len), Some(2), "once");
        let (none, _) = with_additions(None, None, &wake);
        assert_eq!(serde_json::from_str::<Value>(&none).unwrap()["permissions"]["allow"][0], "mcp__kindric__read_messages");
    }

    #[test]
    fn a_session_is_told_at_its_start_how_kindric_adds() {
        let hooks = KindricHooks { start: Some("k overview-start".into()), manage: Some("k manage-start".into()), ..KindricHooks::default() };
        let (text, _) = with_additions(None, None, &hooks);
        let start = &serde_json::from_str::<Value>(&text).unwrap()["hooks"]["SessionStart"];
        assert_eq!(start[0]["hooks"][0]["command"], "k overview-start");
        assert_eq!(start[1]["hooks"][0]["command"], "k manage-start");
        assert!(!KindricHooks { manage: Some("k manage-start".into()), ..KindricHooks::default() }.is_empty());
    }

    #[test]
    fn a_session_searches_through_kindric_without_asking() {
        let adding = KindricHooks { kindric_tools: true, ..KindricHooks::default() };
        assert!(!adding.is_empty(), "enough for a settings file");
        let (text, _) = with_additions(Some(r#"{"permissions":{"allow":["Bash(ls)"]}}"#), None, &adding);
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["permissions"]["allow"], serde_json::json!([
                "Bash(ls)",
                "mcp__kindric__search",
                "mcp__kindric__add",
                "mcp__kindric__edit_page",
                "mcp__kindric__list_workflows",
                "mcp__kindric__read_run"
            ])
        );
        let allowed = serde_json::from_str::<Value>(&text).unwrap()["permissions"]["allow"].to_string();
        assert!(!allowed.contains("run_workflow") && !allowed.contains("stop_workflow"), "launching and stopping stay asked");
    }

    #[test]
    fn without_the_wake_nothing_is_allowed() {
        let hooks = KindricHooks { unread: Some("k unread".into()), away: Some("k away-hook".into()), ..KindricHooks::default() };
        let (text, _) = with_additions(None, None, &hooks);
        assert!(serde_json::from_str::<Value>(&text).unwrap().get("permissions").is_none());
        let wake = KindricHooks { wake: Some("k wait-message".into()), ..hooks };
        let (odd, _) = with_additions(Some(r#"{"permissions":{"allow":"all"}}"#), None, &wake);
        assert_eq!(serde_json::from_str::<Value>(&odd).unwrap()["permissions"]["allow"], "all", "left as it is");
    }

    #[test]
    fn the_hook_alone_is_enough_for_a_settings_file() {
        let (root, paths) = setup("hook-only", &["work"]);
        let mut warnings = Vec::new();
        let hooks = KindricHooks { unread: Some("k unread".into()), ..KindricHooks::default() };
        let file = settings_file(&paths, "work", None, None, &hooks, &mut warnings).unwrap();
        let value: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(value["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"], "k unread");
        assert!(value.get("statusLine").is_none());
        assert!(value["hooks"].get("Stop").is_none(), "no away hook given");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_status_line_is_replaced_and_the_rest_kept() {
        let settings = r#"{"model":"opus","statusLine":{"type":"command","command":"node hud.mjs","padding":0}}"#;
        let (text, problem) = with_statusline(Some(settings), "\"/bin/kindric-accounts\" statusline");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(problem, None);
        assert_eq!(value["model"], "opus");
        assert_eq!(value["statusLine"]["command"], "\"/bin/kindric-accounts\" statusline");
        assert_eq!(value["statusLine"]["padding"], 0);
        let (text, _) = with_statusline(None, "k statusline");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["statusLine"]["type"], "command");
        assert!(with_statusline(Some("{broken"), "k statusline").1.is_some());
    }

    #[test]
    fn a_session_gets_its_own_settings_file_with_the_wrapper() {
        let (root, paths) = setup("settings", &["work"]);
        let mut warnings = Vec::new();
        assert_eq!(settings_file(&paths, "work", None, None, &KindricHooks::default(), &mut warnings), None, "no wrapper, nothing written");
        assert!(!paths.shared_settings_file("work").exists());

        fs::create_dir_all(&paths.shared_root).unwrap();
        fs::write(paths.shared_root.join("settings.json"), r#"{"model":"opus"}"#).unwrap();
        let file = settings_file(&paths, "work", None, Some("k statusline"), &KindricHooks::default(), &mut warnings).unwrap();
        assert_eq!(file, paths.shared_settings_file("work"));
        let value: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((value["model"].as_str(), value["statusLine"]["command"].as_str()), (Some("opus"), Some("k statusline")));

        // An isolated account's file keeps its rules.
        fs::write(&file, r#"{"permissions":{"deny":["Read(//x/**)"]}}"#).unwrap();
        settings_file(&paths, "work", Some(&file), Some("k statusline"), &KindricHooks::default(), &mut warnings).unwrap();
        let value: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(value["permissions"]["deny"][0], "Read(//x/**)");
        assert_eq!(value["statusLine"]["command"], "k statusline");

        fs::write(paths.shared_root.join("settings.json"), "{broken").unwrap();
        assert_eq!(settings_file(&paths, "work", None, Some("k statusline"), &KindricHooks::default(), &mut warnings), None);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_user_status_line_gets_the_same_input() {
        let (root, paths) = setup("run", &[]);
        assert_eq!(run_user_statusline(&paths, b"x").unwrap(), None, "no status line of the user");
        fs::create_dir_all(&paths.shared_root).unwrap();
        fs::write(paths.shared_root.join("settings.json"), r#"{"statusLine":{"type":"command","command":"cat; printf ' seen'"}}"#).unwrap();
        assert_eq!(run_user_statusline(&paths, b"line").unwrap(), Some((b"line seen".to_vec(), 0)));
        fs::remove_dir_all(root).unwrap();
    }

    fn limits(five_hour: u32, week: u32) -> String {
        format!(r#"{{"session_id":"s1","context_window":{{"used_percentage":5}},"rate_limits":{{"five_hour":{{"used_percentage":{five_hour},"resets_at":1794409800}},"seven_day":{{"used_percentage":{week},"resets_at":1794800000}}}}}}"#)
    }

    fn noted_at(paths: &Paths, name: &str) -> Vec<i64> {
        read_history(paths, name).iter().map(|usage| usage.updated_at).collect()
    }

    fn costing(session: &str, total: &str) -> String {
        format!(r#"{{"session_id":"{session}","cost":{{"total_cost_usd":{total},"total_duration_ms":5}}}}"#)
    }

    fn paid_with(paths: &Paths, name: &str, kind: provider::Kind) {
        fs::create_dir_all(paths.account_dir(name)).unwrap();
        provider::write(&paths.account_dir(name), &provider::Provider { provider: kind, url: None, model: None }).unwrap();
    }

    fn costs_noted(paths: &Paths, name: &str) -> Vec<(String, f64)> {
        read_costs(paths, name).into_iter().map(|cost| (cost.session_id, cost.total_usd)).collect()
    }

    #[test]
    fn a_session_costs_what_claude_code_says() {
        let cost = cost_of(costing("s1", "0.012").as_bytes(), 7);
        assert_eq!(cost, Some(Cost { session_id: "s1".into(), total_usd: 0.012, updated_at: 7 }));
        assert_eq!(cost_of(costing("s1", "0").as_bytes(), 7), None, "nothing yet");
        assert_eq!(cost_of(costing("../up", "1").as_bytes(), 7), None);
        assert_eq!(cost_of(br#"{"session_id":"s1"}"#, 7), None);
    }

    #[test]
    fn the_cost_is_noted_when_it_grows_for_a_key_of_anthropic_only() {
        let (root, paths) = setup("cost", &["key", "login", "router"]);
        paid_with(&paths, "key", provider::Kind::Api);
        paid_with(&paths, "router", provider::Kind::OpenRouter);
        for name in ["key", "login", "router"] {
            let dir = paths.account_dir(name).into_os_string();
            for (at, session, total) in [(1, "s1", "0.01"), (2, "s1", "0.01"), (3, "s2", "0.5"), (4, "s1", "0.01"), (5, "s1", "0.02")] {
                record_asking(&paths, Some(&dir), costing(session, total).as_bytes(), at, |_| Some(false)).unwrap();
            }
        }
        assert_eq!(costs_noted(&paths, "key"), [("s1".into(), 0.01), ("s2".into(), 0.5), ("s1".into(), 0.02)]);
        assert_eq!(costs_noted(&paths, "login"), []);
        assert_eq!(costs_noted(&paths, "router"), [], "Claude Code does not know its prices");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_login_is_asked_how_it_is_billed_once_in_a_while() {
        let (root, paths) = setup("billing", &["console", "unknown", "plan"]);
        let asked = std::cell::Cell::new(0);
        let noted = |name: &str, input: &str, at: i64, answer: Option<bool>| {
            let dir = paths.account_dir(name).into_os_string();
            record_asking(&paths, Some(&dir), input.as_bytes(), at, |_| {
                asked.set(asked.get() + 1);
                answer
            })
            .unwrap();
        };
        noted("console", &costing("s1", "0.01"), 1_000, Some(true));
        noted("console", &costing("s1", "0.02"), 1_000 + BILLING_KEPT_SECONDS - 1, Some(false));
        assert_eq!((costs_noted(&paths, "console").len(), asked.get()), (2, 1));
        noted("console", &costing("s1", "0.03"), 1_000 + BILLING_KEPT_SECONDS, Some(false));
        assert_eq!((costs_noted(&paths, "console").len(), asked.get()), (2, 2), "a subscription since");
        noted("unknown", &costing("s1", "0.01"), 1, None);
        assert_eq!((costs_noted(&paths, "unknown").len(), asked.get()), (0, 3));
        noted("unknown", &costing("s1", "0.02"), 1 + BILLING_KEPT_SECONDS, Some(true));
        noted("unknown", &costing("s1", "0.03"), 1 + 2 * BILLING_KEPT_SECONDS, None);
        assert_eq!((costs_noted(&paths, "unknown").len(), asked.get()), (2, 5), "not told this time: as before");
        let plan = r#"{"session_id":"s1","cost":{"total_cost_usd":1.0},"rate_limits":{"five_hour":{"used_percentage":1,"resets_at":9}}}"#;
        noted("plan", plan, 1, Some(true));
        assert_eq!((costs_noted(&paths, "plan").len(), asked.get()), (0, 5), "limits: a subscription, not asked");
        noted("plan", &costing("s1", "0"), 2, Some(true));
        assert_eq!(asked.get(), 5, "nothing paid yet, not asked");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_costs_go_but_what_a_session_still_costs_counts_from_its_last_one() {
        let (root, paths) = setup("cost-cut", &["key"]);
        paid_with(&paths, "key", provider::Kind::Api);
        let now = 1_794_400_000;
        let old = now - HISTORY_KEPT_SECONDS - HISTORY_SLACK_SECONDS - 10;
        let file = cost_file(&paths, "key");
        files::create_private_dir(file.parent().unwrap()).unwrap();
        let line = |session: &str, total: f64, at: i64| format!(r#"{{"session_id":"{session}","total_usd":{total},"updated_at":{at}}}"#);
        fs::write(&file, [line("long", 1.0, old), line("gone", 3.0, old + 1), line("long", 2.0, old + 2), line("long", 2.5, now - 50)].join("\n") + "\n").unwrap();
        let dir = paths.account_dir("key").into_os_string();
        record(&paths, Some(&dir), costing("new", "0.1").as_bytes(), now).unwrap();
        assert_eq!(costs_noted(&paths, "key"), [("long".into(), 2.0), ("long".into(), 2.5), ("new".into(), 0.1)]);
        record(&paths, Some(&dir), costing("new", "0.2").as_bytes(), now + 1).unwrap();
        assert_eq!(costs_noted(&paths, "key").len(), 4, "what is kept as a start is not cut again");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_history_notes_a_change_at_once_and_the_same_figures_every_ten_minutes() {
        let (root, paths) = setup("history", &["work"]);
        let work = paths.account_dir("work").into_os_string();
        let start = 1_794_400_000;
        for (at, five_hour) in [(0, 10), (60, 10), (120, 11), (120 + HISTORY_EVERY_SECONDS - 1, 11), (120 + HISTORY_EVERY_SECONDS, 11)] {
            record(&paths, Some(&work), limits(five_hour, 3).as_bytes(), start + at).unwrap();
        }
        assert_eq!(noted_at(&paths, "work"), vec![start, start + 120, start + 120 + HISTORY_EVERY_SECONDS]);
        assert_eq!(read_history(&paths, "work")[1].five_hour.map(|window| window.used_percentage), Some(11.0));
        assert_eq!(read(&paths, "work").map(|usage| usage.updated_at), Some(start + 120 + HISTORY_EVERY_SECONDS), "the last figures are still written each time");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_history_drops_what_is_older_than_sixty_days_once_a_day_of_it_piles_up() {
        let (root, paths) = setup("history-cut", &["work"]);
        let work = paths.account_dir("work").into_os_string();
        let now = 1_794_400_000;
        let file = history_file(&paths, "work");
        files::create_private_dir(file.parent().unwrap()).unwrap();
        let line = |at: i64| format!(r#"{{"five_hour":null,"seven_day":null,"updated_at":{at}}}"#);
        let just_too_old = now - HISTORY_KEPT_SECONDS - 1;
        fs::write(&file, format!("{}\n{}\nbroken\n", line(just_too_old), line(now - 100))).unwrap();
        record(&paths, Some(&work), limits(1, 1).as_bytes(), now).unwrap();
        assert_eq!(noted_at(&paths, "work"), vec![just_too_old, now - 100, now], "less than a day too old: not cut yet");

        let older = now - HISTORY_KEPT_SECONDS - HISTORY_SLACK_SECONDS - 1;
        fs::write(&file, format!("{}\n{}\n{}\n", line(older), line(just_too_old), line(now - 100))).unwrap();
        record(&paths, Some(&work), limits(2, 1).as_bytes(), now).unwrap();
        assert_eq!(noted_at(&paths, "work"), vec![now - 100, now]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_history_that_cannot_be_written_leaves_the_rest_written() {
        let (root, paths) = setup("history-blocked", &["work"]);
        let work = paths.account_dir("work").into_os_string();
        let dir = history_file(&paths, "work").parent().unwrap().to_path_buf();
        files::create_private_dir(dir.parent().unwrap()).unwrap();
        fs::write(&dir, "a file where the directory goes").unwrap();
        let error = record(&paths, Some(&work), limits(7, 1).as_bytes(), 50).unwrap_err();
        assert!(error.to_string().contains("history of work"), "{error}");
        assert_eq!(read(&paths, "work").and_then(|usage| usage.five_hour).map(|window| window.used_percentage), Some(7.0));
        assert_eq!(read_context(&paths, "work", "s1").map(|context| context.used_percentage), Some(5.0));
        assert!(read_history(&paths, "work").is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
