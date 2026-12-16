mod menu;

use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use kindric_accounts::agent::{self, Agent};
use kindric_accounts::provider::{self, Kind, Provider};
use kindric_accounts::{Error, Paths, Result, account, groups, injection, launch, mcp, opencode_sandbox, registry, sandbox, secrets, status, usage};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
Usage:
  kindric-accounts                   menu: pick an account and start claude here
  kindric-accounts add <name>        create the account and its directory (700)
  kindric-accounts add <name> --provider api|openrouter|ollama|gateway [--url <address>] [--model <name>]
                                     create an account whose model comes from an API key or a gateway
  kindric-accounts add <name> --agent codex
                                     create an account that runs Codex instead of Claude Code
  kindric-accounts add <name> --agent opencode
                                     create an account that runs OpenCode, with a port of its own
  kindric-accounts token <name>      keep the key of a provider account (read from standard input)
  kindric-accounts list [--json]     list accounts
  kindric-accounts status [--json]   show login status, plan and active sessions of each account
  kindric-accounts remove <name> [--delete-dir|--keep-dir]
                                     remove the account (directory deleted only if confirmed)
  kindric-accounts run <name> [...]  start claude (or codex, opencode) with this account here (args passed to it)
  kindric-accounts groups [--json]   list groups of accounts and their members
  kindric-accounts group create <group> [--closed]
                                     create a group; a closed one keeps its members out of any other
  kindric-accounts group delete <group>
                                     delete an empty group (never all)
  kindric-accounts group add|remove <group> <account>
                                     put an account in a group, or take it out
  kindric-accounts group close|open <group>
                                     close a group (members share nothing with the others) or open it
  kindric-accounts statusline        status line of the sessions it starts (reads Claude Code's input)
  kindric-accounts sandbox-hook      keeps a session of a sandboxed project in it (reads Claude Code's input)
  kindric-accounts sandbox-shell <account> <directory> <args>
                                     runs a command of an OpenCode session in the project's sandbox
  kindric-accounts mcp-token <server> [--project <zone>]
                                     header with the token of an MCP server kindric signed in to
  kindric-accounts --version         print the version
";

/// What a command asks the process to do once it is done.
enum Exit {
    Success,
    Usage,
    /// Exit code of Claude Code, where it cannot replace this process (Windows).
    #[cfg_attr(unix, allow(dead_code))]
    Code(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirChoice {
    Ask,
    Delete,
    Keep,
}

fn wants_json(args: &[String]) -> Option<bool> {
    match args {
        [] => Some(false),
        [flag] if flag == "--json" => Some(true),
        _ => None,
    }
}

fn dir_choice(args: &[String]) -> Option<DirChoice> {
    match args {
        [] => Some(DirChoice::Ask),
        [flag] if flag == "--delete-dir" => Some(DirChoice::Delete),
        [flag] if flag == "--keep-dir" => Some(DirChoice::Keep),
        _ => None,
    }
}

fn print_warnings(warnings: &[String]) {
    for warning in warnings {
        eprintln!("kindric-accounts: {warning}");
    }
}

/// Asks on the terminal; without one, the answer is no.
fn confirm(prompt: &str) -> bool {
    if !io::stdin().is_terminal() {
        return false;
    }
    eprint!("{prompt} [y/N] ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    if io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim(), "y" | "Y" | "o" | "O")
}

/// `--provider <kind> [--url <address>] [--model <name>]`, in any order; `None` for a wrong option.
fn provider_options(args: &[String]) -> Option<Result<Option<Provider>>> {
    let (mut kind, mut url, mut model) = (None, None, None);
    let mut rest = args.iter();
    while let Some(option) = rest.next() {
        let value = rest.next()?;
        let slot = match option.as_str() {
            "--provider" => &mut kind,
            "--url" => &mut url,
            "--model" => &mut model,
            _ => return None,
        };
        if slot.replace(value.as_str()).is_some() {
            return None;
        }
    }
    let Some(kind) = kind else {
        return (url.is_none() && model.is_none()).then_some(Ok(None));
    };
    let Some(kind) = Kind::parse(kind) else {
        return Some(Err(Error(format!("unknown provider {kind:?}: use {}", Kind::NAMES.join(", ")))));
    };
    Some(Provider::new(kind, url, model).map(Some))
}

/// `--agent <name>` taken out of `args`, the rest left as it is; `None` for `--agent` without a
/// value or given twice.
fn agent_option(args: &[String]) -> Option<(Option<&str>, Vec<String>)> {
    let mut agent = None;
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--agent" {
            if agent.replace(args.next()?.as_str()).is_some() {
                return None;
            }
        } else {
            rest.push(arg.clone());
        }
    }
    Some((agent, rest))
}

fn cmd_add(paths: &Paths, name: &str, args: &[String]) -> Result<Exit> {
    let Some((agent, args)) = agent_option(args) else {
        return Ok(Exit::Usage);
    };
    match agent.map(|agent| (agent, Agent::parse(agent))) {
        Some((_, Some(Agent::Codex))) => return cmd_add_codex(paths, name, &args),
        Some((_, Some(Agent::OpenCode))) => return cmd_add_opencode(paths, name, &args),
        Some((_, Some(Agent::ClaudeCode))) | None => {},
        Some((unknown, None)) => {
            return Err(Error(format!("unknown agent {unknown:?}: use {}", Agent::NAMES.join(", "))));
        },
    }
    let Some(provider) = provider_options(&args) else {
        return Ok(Exit::Usage);
    };
    let provider = provider?;
    let created = account::add_with(paths, name, provider.as_ref())?;
    print_warnings(&created.warnings);
    println!("Account \"{name}\" created: {}", created.dir.display());
    match provider {
        None => println!("First launch: kindric-accounts run {name}, then /login"),
        Some(provider) if provider.provider.needs_token() => {
            println!("Give its {} key: kindric-accounts token {name}", provider.provider.name());
        },
        Some(_) => println!("Ready: kindric-accounts run {name}"),
    }
    Ok(Exit::Success)
}

fn cmd_add_codex(paths: &Paths, name: &str, args: &[String]) -> Result<Exit> {
    if !args.is_empty() {
        return Err(Error("a Codex account takes no --provider, --url or --model: it signs in with its ChatGPT login or an OpenAI key".into()));
    }
    let created = account::add_codex(paths, name)?;
    print_warnings(&created.warnings);
    println!("Codex account \"{name}\" created: {}", created.dir.display());
    println!("Sign in: kindric-accounts run {name} login");
    Ok(Exit::Success)
}

fn cmd_add_opencode(paths: &Paths, name: &str, args: &[String]) -> Result<Exit> {
    if !args.is_empty() {
        return Err(Error("an OpenCode account takes no --provider, --url or --model: OpenCode keeps its own providers".into()));
    }
    let created = account::add_opencode(paths, name)?;
    print_warnings(&created.warnings);
    println!("OpenCode account \"{name}\" created: {}", created.dir.display());
    println!("Sign in: kindric-accounts run {name} auth login");
    Ok(Exit::Success)
}

/// The provider of `name`, which must be a provider account.
fn require_provider(paths: &Paths, name: &str) -> Result<(PathBuf, Provider)> {
    let dir = launch::require_account(paths, name)?;
    match agent::read(&dir)? {
        Agent::Codex => {
            return Err(Error(format!("{name} is a Codex account: Codex keeps its own key, give it with kindric-accounts run {name} login --with-api-key")));
        },
        Agent::OpenCode => {
            return Err(Error(format!("{name} is an OpenCode account: OpenCode keeps its own keys, give them with kindric-accounts run {name} auth login")));
        },
        Agent::ClaudeCode => {},
    }
    match provider::read(&dir)? {
        Some(provider) => Ok((dir, provider)),
        None => Err(Error(format!("{name} is a Claude account: sign in with kindric-accounts run {name}, then /login"))),
    }
}

/// `token <name>`: keeps the key read on standard input, without echo on a terminal.
/// `token <name> --print`: prints it, for Claude Code's `apiKeyHelper`.
fn cmd_token(paths: &Paths, name: &str, args: &[String]) -> Result<Exit> {
    let print = match args {
        [] => false,
        [flag] if flag == "--print" => true,
        _ => return Ok(Exit::Usage),
    };
    let (dir, provider) = require_provider(paths, name)?;
    if print {
        println!("{}", provider::key_for_session(&dir, &provider, name)?);
        return Ok(Exit::Success);
    }
    let token = if io::stdin().is_terminal() {
        eprint!("{} key for {name} (not shown): ", provider.provider.name());
        dialoguer::console::Term::stderr().read_secure_line()?
    } else {
        let mut line = String::new();
        io::stdin().lock().read_line(&mut line)?;
        line
    };
    provider::save_token(&dir, &token)?;
    println!("Key of \"{name}\" kept in {}", provider::token_file(&dir).display());
    Ok(Exit::Success)
}

fn cmd_list(paths: &Paths, args: &[String]) -> Result<Exit> {
    let Some(json) = wants_json(args) else {
        return Ok(Exit::Usage);
    };
    let names = registry::list_accounts(paths)?;
    if json {
        println!("{}", to_json(&names)?);
    } else if names.is_empty() {
        eprintln!("No accounts. Create one: kindric-accounts add <name>");
    } else {
        for name in names {
            println!("{name}");
        }
    }
    Ok(Exit::Success)
}

fn cmd_remove(paths: &Paths, name: &str, args: &[String]) -> Result<Exit> {
    let Some(choice) = dir_choice(args) else {
        return Ok(Exit::Usage);
    };
    cmd_remove_with(paths, name, choice)
}

fn cmd_remove_with(paths: &Paths, name: &str, choice: DirChoice) -> Result<Exit> {
    account::forget(paths, name)?;
    println!("Account \"{name}\" removed from the list.");
    let dir = paths.account_dir(name);
    if !dir.is_dir() {
        return Ok(Exit::Success);
    }
    let delete = match choice {
        DirChoice::Delete => true,
        DirChoice::Keep => false,
        DirChoice::Ask => {
            confirm(&format!("Also delete {} (credentials and history of this account)?", dir.display()))
        },
    };
    if delete {
        account::delete_dir(paths, name)?;
        println!("Directory deleted.");
    } else {
        println!("Directory kept: {}", dir.display());
    }
    Ok(Exit::Success)
}

fn to_json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| kindric_accounts::Error(error.to_string()))
}

fn cmd_status(paths: &Paths, args: &[String]) -> Result<Exit> {
    let Some(json) = wants_json(args) else {
        return Ok(Exit::Usage);
    };
    let names = registry::list_accounts(paths)?;
    if names.is_empty() {
        if json {
            println!("[]");
            return Ok(Exit::Success);
        }
        return cmd_list(paths, &[]);
    }
    let statuses = status::collect(paths, &names)?;
    if json {
        println!("{}", to_json(&statuses)?);
    } else {
        for line in status::format_lines(&statuses) {
            println!("{line}");
        }
    }
    Ok(Exit::Success)
}

/// A group as `groups --json` shows it: its fields, then its folder.
#[derive(serde::Serialize)]
struct ListedGroup<'a> {
    name: &'a str,
    closed: bool,
    members: &'a [String],
}

fn cmd_groups(paths: &Paths, args: &[String]) -> Result<Exit> {
    let Some(json) = wants_json(args) else {
        return Ok(Exit::Usage);
    };
    let groups = groups::load(paths)?;
    if json {
        let listed: Vec<ListedGroup> = groups
            .groups
            .iter()
            .map(|group| ListedGroup { name: &group.name, closed: group.closed, members: &group.members })
            .collect();
        println!("{}", to_json(&listed)?);
    } else {
        for group in &groups.groups {
            let closed = if group.closed { " (closed)" } else { "" };
            println!("{}{closed}: {}", group.name, group.members.join(", "));
        }
    }
    Ok(Exit::Success)
}

const APPLY: &str = "Restart the sessions already running, on this account and on the others, to apply it.";

fn cmd_group(paths: &Paths, args: &[String]) -> Result<Exit> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["create", name] | ["create", name, "--closed"] => {
            let closed = words.len() == 3;
            groups::create_group(paths, name, closed)?;
            let kind = if closed { "closed: its members are kept apart from the other accounts" } else { "open" };
            println!("Group \"{name}\" created, {kind}.");
        },
        ["delete", name] => {
            match groups::delete_group(paths, name)? {
                None => println!("Group \"{name}\" deleted."),
                Some(dir) => println!("Group \"{name}\" deleted. Its files stay in {}: delete them yourself if you no longer need them.", dir.display()),
            }
        },
        ["add", name, account] => {
            groups::require_member(paths, account)?;
            let (before, after) = groups::update(paths, |groups| groups.add(name, account))?;
            if before == after {
                println!("Account \"{account}\" is already in group \"{name}\".");
            } else if after.is_closed_member(account) {
                println!("Account \"{account}\" joined the closed group \"{name}\": it is kept apart from the other accounts.");
                println!("{APPLY}");
            } else {
                println!("Account \"{account}\" joined group \"{name}\".");
            }
        },
        ["remove", name, account] => {
            let (before, after) = groups::update(paths, |groups| groups.remove(name, account))?;
            if before == after {
                println!("Account \"{account}\" is not in group \"{name}\".");
            } else if before.is_closed_member(account) && !after.is_closed_member(account) {
                println!("Account \"{account}\" left the closed group \"{name}\": it is no longer kept apart from its next launch.");
                println!("{APPLY}");
            } else {
                println!("Account \"{account}\" left group \"{name}\".");
            }
        },
        ["close", name] | ["open", name] => {
            let closed = words[0] == "close";
            let (before, after) = groups::update(paths, |groups| groups.set_closed(name, closed))?;
            if before == after {
                println!("Group \"{name}\" is already {}.", words[0].replace("close", "closed"));
            } else if closed {
                println!("Group \"{name}\" closed: its members are kept apart from the other accounts.");
                println!("{APPLY}");
            } else {
                println!("Group \"{name}\" opened: its members are no longer kept apart from their next launch.");
                println!("{APPLY}");
            }
        },
        _ => return Ok(Exit::Usage),
    }
    Ok(Exit::Success)
}

/// Where the conversation `claude <args>` opens starts, so it gets the memory of its zone; none
/// for a subcommand. A current directory that cannot be read only costs the memory.
fn conversation_dir(claude_args: &[OsString]) -> Option<PathBuf> {
    if !injection::opens_conversation(claude_args) {
        return None;
    }
    match std::env::current_dir() {
        Ok(directory) => Some(directory),
        Err(error) => {
            print_warnings(&[format!("memory not loaded: current directory: {error}")]);
            None
        },
    }
}

/// Replaces this process with `prepared`, or waits for it where that cannot be done (Windows).
fn start(prepared: launch::Launch) -> Result<Exit> {
    print_warnings(&prepared.warnings);
    #[cfg(unix)]
    return Err(launch::exec(prepared.command));
    #[cfg(windows)]
    return launch::run_and_wait(prepared.command).map(Exit::Code);
}

fn cmd_run(paths: &Paths, name: &str, claude_args: &[OsString]) -> Result<Exit> {
    let dir = launch::require_account(paths, name)?;
    match agent::read(&dir)? {
        Agent::Codex => return start(launch::prepare_codex(paths, name, claude_args)?),
        Agent::OpenCode => return start(launch::prepare_opencode(paths, name, claude_args)?),
        Agent::ClaudeCode => {},
    }
    launch::require_claude()?;
    if injection::opens_conversation(claude_args)
        && let Some(provider) = provider::read(&dir)?
        && !provider::is_ready(&dir, &provider)
    {
        return Err(Error(format!("{name} has no {} key yet: kindric-accounts token {name}", provider.provider.name())));
    }
    let shared_mcp = mcp::prepare(paths, name, mcp::messages_program(name).as_deref())?;
    print_warnings(&shared_mcp.warnings);
    let conversation_dir = conversation_dir(claude_args);
    let prepared = launch::prepare(paths, name, shared_mcp.file.as_deref(), claude_args, conversation_dir.as_deref(), None)?;
    start(prepared)
}

/// Run by Claude Code, as the `headersHelper` of a server kindric signed in to, each time it
/// connects to it: prints the header with its token, renewed first when it is about to end.
fn cmd_mcp_token(args: &[String]) -> Result<Exit> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (name, zone) = match words.as_slice() {
        [name] => (*name, None),
        [name, "--project", zone] => (*name, Some(*zone)),
        _ => return Ok(Exit::Usage),
    };
    let header = secrets::token_header(&secrets::SystemVault, zone, name, MCP_TOKEN_TIMEOUT)?;
    println!("{header}");
    Ok(Exit::Success)
}

/// How long `mcp-token` waits for the server that renews a token.
const MCP_TOKEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Run by Claude Code for the status line of a session kindric-accounts started: writes down how
/// much of its limits the account used, then shows the user's own status line. Writing down
/// fails without hiding the status line.
fn cmd_statusline(paths: &Paths) -> Result<Exit> {
    let mut input = Vec::new();
    if let Err(error) = std::io::stdin().read_to_end(&mut input) {
        eprintln!("kindric-accounts statusline: {error}");
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR");
    if let Err(error) = usage::record(paths, config_dir.as_deref(), &input, now) {
        eprintln!("kindric-accounts statusline: usage not written: {error}");
    }
    match usage::run_user_statusline(paths, &input) {
        Ok(Some((output, code))) => {
            let mut stdout = std::io::stdout();
            if stdout.write_all(&output).and_then(|()| stdout.flush()).is_err() {
                return Ok(Exit::Code(1));
            }
            Ok(if code == 0 { Exit::Success } else { Exit::Code(code) })
        },
        Ok(None) => Ok(Exit::Success),
        Err(error) => Err(Error(format!("your status line could not run: {error}"))),
    }
}

/// Run by Claude Code in a session of a sandboxed project: when it starts, and before a tool writes
/// a file.
fn cmd_sandbox_hook(paths: &Paths) -> Result<Exit> {
    let mut input = Vec::new();
    let input = match io::stdin().read_to_end(&mut input) {
        Ok(_) => String::from_utf8_lossy(&input).into_owned(),
        Err(error) => format!("not read: {error}"),
    };
    let (settings, job) = (std::env::var_os(sandbox::FILE_VARIABLE), std::env::var_os("CLAUDE_JOB_DIR"));
    if let Some(answer) = sandbox::hook_answer(paths, &input, settings.as_deref(), job.as_deref()) {
        println!("{answer}");
    }
    Ok(Exit::Success)
}

/// Run by the plugin of an OpenCode account: to ask what holds a folder, and as the shell of the
/// commands of a sandboxed project. A command that cannot be sandboxed does not run.
fn cmd_sandbox_shell(paths: &Paths, args: &[OsString]) -> Result<Exit> {
    let mut command = match opencode_sandbox::asked(paths, args)? {
        opencode_sandbox::Asked::Answer(answer) => {
            println!("{answer}");
            return Ok(Exit::Success);
        },
        opencode_sandbox::Asked::Run(command) => command,
    };
    let error = replace_process(&mut command);
    Err(Error(format!("the command did not run, its sandbox does not start ({}): {error}", command.get_program().to_string_lossy())))
}

/// Becomes `command`: OpenCode stops a command by its process. Returns only when it cannot.
#[cfg(unix)]
fn replace_process(command: &mut std::process::Command) -> io::Error {
    std::os::unix::process::CommandExt::exec(command)
}

#[cfg(not(unix))]
fn replace_process(_command: &mut std::process::Command) -> io::Error {
    io::Error::from(io::ErrorKind::Unsupported)
}

fn dispatch(args: &[String], raw_args: &[OsString]) -> Result<Exit> {
    let command = args.first().map(String::as_str).unwrap_or("");
    match command {
        "-V" | "--version" => {
            println!("kindric-accounts {VERSION}");
            return Ok(Exit::Success);
        },
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            return Ok(Exit::Success);
        },
        _ => {},
    }
    let paths = Paths::from_env()?;
    let name = args.get(1).filter(|name| !name.is_empty());
    match (command, name) {
        ("", _) => menu::run(&paths),
        ("add", Some(name)) if name == "--help" || name == "-h" => {
            print!("{USAGE}");
            Ok(Exit::Success)
        },
        ("add", Some(name)) => cmd_add(&paths, name, &args[2..]),
        ("token", Some(name)) => cmd_token(&paths, name, &args[2..]),
        ("list", _) => cmd_list(&paths, &args[1..]),
        ("status", _) => cmd_status(&paths, &args[1..]),
        ("remove", Some(name)) => cmd_remove(&paths, name, &args[2..]),
        ("run", Some(name)) => cmd_run(&paths, name, &raw_args[2..]),
        ("groups", _) => cmd_groups(&paths, &args[1..]),
        ("group", _) => cmd_group(&paths, &args[1..]),
        (usage::SUBCOMMAND, _) => cmd_statusline(&paths),
        (sandbox::SUBCOMMAND, _) => cmd_sandbox_hook(&paths),
        (opencode_sandbox::SUBCOMMAND, _) => cmd_sandbox_shell(&paths, &raw_args[1..]),
        ("mcp-token", _) => cmd_mcp_token(&args[1..]),
        _ => Ok(Exit::Usage),
    }
}

fn main() -> ExitCode {
    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<String> = raw_args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
    match dispatch(&args, &raw_args) {
        Ok(Exit::Success) => ExitCode::SUCCESS,
        Ok(Exit::Code(code)) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Ok(Exit::Usage) => {
            eprint!("{USAGE}");
            ExitCode::FAILURE
        },
        Err(error) => {
            eprintln!("kindric-accounts: {error}");
            ExitCode::FAILURE
        },
    }
}
