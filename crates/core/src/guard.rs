//! `kindric guard-hook`: refuses, before it runs, what a rule of the user forbids and a program can
//! tell: changing the environment (packages, tools, virtual environments), writing over a decision
//! of the memory that already exists, git commands that write, a model server started outside its
//! systemd unit. Claude Code runs it before each shell command and each file written; its refusal
//! goes back to the session, which goes on with the rest. These checks are off until the user turns
//! them on (see `is_on`). The rules the user asked for, in `regles-hooks.toml` (rules.rs), apply
//! whenever their file is there: a command or a file they forbid is refused the same way, and
//! before each message of the user the session reads the reminders that fit it, and how to make a
//! rule a hook when the message asks for one. They also send back once the reply that gives
//! the user a command they forbid. Isolated accounts do not get it.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use kindric_accounts::Paths;
use kindric_accounts::memory::Memory;
use serde_json::Value;

use crate::away::{self, SHELL_DEPTH, git_subcommand, program, shell_script, simple_commands};
use crate::rules::{self, On, Rule};
use crate::turn_question::code_blocks;

/// The tools of Claude Code that write the file they name.
const FILE_WRITERS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// What the guard knows of the session: where the memory and the home are, whether the user is
/// away from it (git is then left to `away-hook`, decision 249), and whether it is a workflow's
/// agent node, which may do anything in its run's worktree but write with git or start a model
/// server.
pub struct Guard {
    pub memory: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub away: bool,
    pub node: bool,
    /// Whether kindric's own checks run (`is_on`); the user's rules run either way.
    pub builtin: bool,
    /// The rules the user asked for, for the session's folder.
    pub rules: Vec<Rule>,
    /// Where a new rule goes: the file of the deepest zone holding the folder, or `global/`'s.
    pub rule_file: Option<PathBuf>,
}

impl Guard {
    /// Why the tool call `input` (Claude Code's hook input) is refused, if it is.
    pub fn refusal(&self, input: &Value) -> Option<String> {
        let tool = input.get("tool_name")?.as_str()?;
        let tool_input = input.get("tool_input")?;
        let cwd = input.get("cwd").and_then(Value::as_str).map(PathBuf::from);
        if FILE_WRITERS.contains(&tool) {
            let file = tool_input.get("file_path").or_else(|| tool_input.get("notebook_path"))?.as_str()?;
            let path = self.resolve(file, cwd.as_deref());
            let decision = if self.builtin { self.existing_decision(&path).map(|decision| decision_refusal(&decision)) } else { None };
            return decision.or_else(|| self.written_by_a_rule(&path));
        }
        if tool != "Bash" {
            return None;
        }
        let command = tool_input.get("command")?.as_str()?;
        let builtin = if self.builtin { self.command_refusal(command, cwd.clone()) } else { None };
        builtin.or_else(|| self.rules_refusal(command, cwd))
    }

    /// What sends back the reply that ends the turn of `input`, a Stop: the rules its code blocks
    /// break, each once. Only at the first stop of a turn, so that the session can end it.
    pub fn reply_refusal(&self, input: &Value) -> Option<String> {
        if input.get("stop_hook_active").and_then(Value::as_bool) != Some(false) {
            return None;
        }
        let blocks = code_blocks(input.get("last_assistant_message")?.as_str()?);
        let broken: Vec<String> = self
            .rules
            .iter()
            .filter(|rule| rule.on == On::Proposed && blocks.iter().any(|block| rule.goes_off(block)))
            .map(Rule::notice)
            .collect();
        (!broken.is_empty()).then(|| {
            format!(
                "A code block of your reply breaks a rule of the user.\n\n{}\n\nGive the user the corrected block, in a short reply, then stop: \
                 this is asked once per turn. If the rule does not fit here, say why in one line.",
                broken.join("\n\n")
            )
        })
    }

    /// The refusal of the user's first rule that forbids writing `path`.
    fn written_by_a_rule(&self, path: &Path) -> Option<String> {
        let text = slashed(path);
        self.rules.iter().find(|rule| rule.on == On::Write && rule.goes_off(&text)).map(rule_refusal)
    }

    /// The refusal of the user's first rule that forbids `command` or a file it writes.
    fn rules_refusal(&self, command: &str, cwd: Option<PathBuf>) -> Option<String> {
        if let Some(rule) = self.rules.iter().find(|rule| rule.on == On::Command && rule.matches_command(command)) {
            return Some(rule_refusal(rule));
        }
        if !self.rules.iter().any(|rule| rule.on == On::Write) {
            return None;
        }
        let mut cwd = cwd;
        for words in flattened(command, 0) {
            let Some((name, args)) = program(&words) else {
                continue;
            };
            if matches!(name, "cd" | "pushd") {
                cwd = args.iter().find(|arg| !arg.starts_with('-')).map(|dir| self.resolve(dir, cwd.as_deref()));
                continue;
            }
            for target in written_files(name, args) {
                if let Some(refusal) = self.written_by_a_rule(&self.resolve(&target, cwd.as_deref())) {
                    return Some(refusal);
                }
            }
        }
        None
    }

    /// What the session reads with the user's message `input`: the reminders of the rules that
    /// fit it, and how to make a rule a hook when it may ask for one.
    pub fn prompt_context(&self, input: &Value) -> Option<String> {
        let message = input.get("prompt")?.as_str()?;
        let mut notices: Vec<String> =
            self.rules.iter().filter(|rule| rule.on == On::Prompt && rule.goes_off(message)).map(Rule::notice).collect();
        if let Some(file) = self.rule_file.as_deref().filter(|_| rules::asks_for_a_rule(message)) {
            notices.push(rules::rule_request_notice(file));
        }
        (!notices.is_empty()).then(|| notices.join("\n\n"))
    }

    fn command_refusal(&self, command: &str, cwd: Option<PathBuf>) -> Option<String> {
        let mut cwd = cwd;
        for words in flattened(command, 0) {
            let Some((name, args)) = program(&words) else {
                continue;
            };
            if let Some(server) = model_server(name, args) {
                return Some(format!(
                    "Refused by kindric's guard: {server} is started only by its systemd unit, which loads one model at a time. \
                     Start it with systemctl, or ask the user."
                ));
            }
            if self.node {
                if name == "git"
                    && let Some(sub) = git_writes(args)
                {
                    return Some(format!(
                        "Refused by kindric: `git {sub}` writes, and a workflow's agent leaves git to the workflow. \
                         Leave your changes in the folder: a node of the workflow commits them."
                    ));
                }
                continue;
            }
            if matches!(name, "cd" | "pushd") {
                cwd = args.iter().find(|arg| !arg.starts_with('-')).map(|dir| self.resolve(dir, cwd.as_deref()));
                continue;
            }
            if let Some(what) = changes_environment(name, args) {
                return Some(format!(
                    "Refused by kindric's guard: {what} changes the environment (packages, tools or a virtual environment). \
                     Do not run it: give the user the exact command, they run it themselves."
                ));
            }
            if name == "git"
                && !self.away
                && let Some(sub) = git_writes(args)
            {
                return Some(format!(
                    "Refused by kindric's guard: `git {sub}` writes, and a session runs only the git commands that read. \
                     Give the user the command (a commit command holds its `git add -A`; one that switches branch \
                     ends with `git switch main`, so the copy stays on main)."
                ));
            }
            for target in written_files(name, args) {
                let path = self.resolve(&target, cwd.as_deref());
                if let Some(decision) = self.existing_decision(&path) {
                    return Some(decision_refusal(&decision));
                }
            }
        }
        None
    }

    /// `word` as a path: `~`, `$HOME` and `${HOME}` stand for the home, a relative path starts in `cwd`.
    fn resolve(&self, word: &str, cwd: Option<&Path>) -> PathBuf {
        for prefix in ["~/", "$HOME/", "${HOME}/"] {
            if let (Some(rest), Some(home)) = (word.strip_prefix(prefix), &self.home) {
                return home.join(rest);
            }
        }
        let path = PathBuf::from(word);
        match cwd {
            Some(cwd) if path.is_relative() => cwd.join(path),
            _ => path,
        }
    }

    /// `path` when it is a decision of the memory that exists: `projets/<zone>/decisions/<file>`.
    fn existing_decision(&self, path: &Path) -> Option<PathBuf> {
        let memory = fs::canonicalize(self.memory.as_ref()?).ok()?;
        let real = fs::canonicalize(path).ok().filter(|real| real.is_file())?;
        let rest = real.strip_prefix(&memory).ok()?;
        let parts: Vec<_> = rest.components().collect();
        let is_decision = matches!(
            parts.as_slice(),
            [Component::Normal(projects), Component::Normal(_), Component::Normal(decisions), Component::Normal(_)]
                if *projects == "projets" && *decisions == "decisions"
        );
        is_decision.then_some(real)
    }
}

/// `path` as a `write` rule reads it: with `/` between folders on every system, so one rule fits Windows too.
fn slashed(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) { text.replace('\\', "/") } else { text.into_owned() }
}

fn rule_refusal(rule: &Rule) -> String {
    format!("Refused by kindric. {}", rule.notice())
}

fn decision_refusal(decision: &Path) -> String {
    format!(
        "Refused by kindric's guard: {} is a decision that exists, and a decision is never changed. \
         List the folder again and write a new one with the next number, with `supersedes: <file>` if it replaces this one.",
        decision.display()
    )
}

/// The simple commands of `command`, with what `sh -c` and `eval` run read again in their place.
pub(crate) fn flattened(command: &str, depth: usize) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for words in simple_commands(command) {
        let inner = match program(&words) {
            Some(("sh" | "bash" | "zsh" | "dash" | "ksh", args)) if depth < SHELL_DEPTH => shell_script(args).map(str::to_string),
            Some(("eval", args)) if depth < SHELL_DEPTH => Some(args.join(" ")),
            _ => None,
        };
        match inner {
            Some(script) => found.extend(flattened(&script, depth + 1)),
            None => found.push(words),
        }
    }
    found
}

/// The first argument that is not an option.
fn first_word(args: &[String]) -> Option<&str> {
    args.iter().find(|arg| !arg.starts_with('-')).map(String::as_str)
}

/// What installs, removes or updates packages, tools or a virtual environment, by its program and
/// arguments.
fn changes_environment(name: &str, args: &[String]) -> Option<&'static str> {
    let has = |word: &str| args.iter().any(|arg| arg == word);
    let first = first_word(args);
    let module = args.windows(2).find(|pair| pair[0] == "-m").map(|pair| pair[1].as_str());
    match name {
        "pacman" | "yay" | "paru" if changes_packages(name, args) => Some("a package manager that installs or removes"),
        "pip" | "pip3" if matches!(first, Some("install" | "uninstall")) => Some("pip install"),
        python if python.starts_with("python") => match module {
            Some("pip" | "pip3") if has("install") || has("uninstall") => Some("pip install"),
            Some("venv" | "virtualenv" | "ensurepip") => Some("a virtual environment"),
            _ => None,
        },
        "virtualenv" => Some("a virtual environment"),
        "uv" => match first {
            Some("sync" | "venv" | "add" | "remove") => Some("uv"),
            Some("pip" | "tool") if has("install") || has("uninstall") || has("sync") => Some("uv"),
            _ => None,
        },
        "npm" | "pnpm" if (has("-g") || has("--global")) && matches!(first, Some("i" | "install" | "add" | "uninstall" | "un" | "rm" | "remove" | "update" | "up")) => {
            Some("a global npm package")
        },
        "yarn" if first == Some("global") => Some("a global yarn package"),
        "mise" if matches!(first, Some("use" | "u" | "install" | "i" | "uninstall" | "rm" | "remove" | "upgrade" | "up")) => Some("mise"),
        "cargo" if matches!(first, Some("install" | "uninstall")) => Some("cargo install"),
        "rustup" if args.iter().any(|arg| matches!(arg.as_str(), "install" | "uninstall" | "update" | "add" | "remove" | "default" | "self")) => {
            Some("rustup")
        },
        "omarchy" if has("pkg") && (has("add") || has("install") || has("remove")) => Some("omarchy pkg"),
        _ => None,
    }
}

/// Whether pacman (or yay, paru) installs, removes or upgrades: `-S` but its queries (`-Ss`,
/// `-Si`, `-Sl`, `-Sg`, `-Sp`), `-R`, `-U`, `-D`, their long forms; yay and paru alone, or with a
/// word to search and install.
fn changes_packages(name: &str, args: &[String]) -> bool {
    let changes = |arg: &str| match arg {
        "--sync" | "--remove" | "--upgrade" | "--database" => true,
        short if short.starts_with('-') && !short.starts_with("--") => {
            let letters = &short[1..];
            match letters.chars().next() {
                Some('S') => !letters[1..].chars().any(|letter| matches!(letter, 's' | 'i' | 'l' | 'g' | 'p')),
                Some('R' | 'U' | 'D') => true,
                _ => false,
            }
        },
        _ => false,
    };
    let helper = name != "pacman";
    args.iter().any(|arg| changes(arg)) || (helper && !args.iter().any(|arg| arg.starts_with('-')))
}

/// The model server a command starts by hand, if it does.
fn model_server(name: &str, args: &[String]) -> Option<&'static str> {
    match name {
        "ollama" if first_word(args) == Some("serve") => Some("ollama serve"),
        "llama-server" => Some("llama-server"),
        "qwen4-server" => Some("qwen4-server"),
        _ => None,
    }
}

/// git's subcommand when it writes: everything but what reads (decision 715).
fn git_writes(args: &[String]) -> Option<String> {
    let (sub, rest) = git_subcommand(args)?;
    (!git_reads(sub, rest)).then(|| sub.to_string())
}

fn git_reads(sub: &str, args: &[String]) -> bool {
    let has_any = |words: &[&str]| args.iter().any(|arg| words.contains(&arg.as_str()));
    let positional = args.iter().any(|arg| !arg.starts_with('-'));
    let first = first_word(args);
    match sub {
        "status" | "log" | "diff" | "show" | "blame" | "shortlog" | "describe" | "grep" | "ls-files" | "ls-tree" | "ls-remote"
        | "cat-file" | "rev-parse" | "rev-list" | "merge-base" | "fetch" | "help" | "version" | "whatchanged" | "check-ignore" => true,
        "reflog" => matches!(first, None | Some("show")),
        "branch" => {
            let writes = has_any(&[
                "-d", "-D", "--delete", "-m", "-M", "--move", "-c", "-C", "--copy", "-u", "--unset-upstream", "--edit-description", "-f",
                "--force", "-t", "--track", "--no-track",
            ]) || args.iter().any(|arg| arg.starts_with("--set-upstream-to"));
            let lists = has_any(&["-l", "--list", "--contains", "--no-contains", "--merged", "--no-merged", "--points-at"]);
            !writes && (lists || !positional)
        },
        "tag" => {
            let writes = has_any(&["-d", "--delete", "-a", "--annotate", "-s", "--sign", "-u", "-f", "--force", "-m", "-F"]);
            let lists = has_any(&["-l", "--list", "--contains", "--no-contains", "--merged", "--no-merged", "--points-at"]);
            !writes && (lists || !positional)
        },
        "stash" => matches!(first, Some("list" | "show")),
        "worktree" => first == Some("list"),
        "remote" => matches!(first, None | Some("show" | "get-url")),
        "config" => has_any(&["--get", "--get-all", "--get-regexp", "--list", "-l"]) || matches!(first, Some("get" | "list")),
        _ => false,
    }
}

/// The files a simple command writes over: after `>` (not `>>`), with `tee` without `-a`, with
/// `sed -i`, and the destination of `mv` or `cp` (a folder takes the file's name).
fn written_files(name: &str, args: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut words = args.iter().peekable();
    while let Some(word) = words.next() {
        let redirect = word.trim_start_matches(['1', '2', '&']);
        if let Some(target) = redirect.strip_prefix('>') {
            if target.starts_with('>') {
                continue;
            }
            let target = target.trim_start_matches('|');
            match (target.is_empty(), words.peek()) {
                (false, _) => found.push(target.to_string()),
                (true, Some(next)) => found.push((*next).clone()),
                (true, None) => {},
            }
        }
    }
    let positional: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-') && !arg.contains('>')).collect();
    match name {
        "tee" if !args.iter().any(|arg| arg == "-a" || arg == "--append") => found.extend(positional.into_iter().cloned()),
        "sed" if args.iter().any(|arg| arg.starts_with("--in-place") || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('i'))) => {
            found.extend(positional.into_iter().cloned());
        },
        "mv" | "cp" => {
            if let [sources @ .., destination] = positional.as_slice() {
                found.push((*destination).clone());
                for source in sources {
                    if let Some(file) = Path::new(source.as_str()).file_name() {
                        found.push(Path::new(destination.as_str()).join(file).to_string_lossy().into_owned());
                    }
                }
            }
        },
        _ => {},
    }
    found
}

/// What `kindric guard-hook` prints for `input`, in Claude Code's form: a refusal before a tool,
/// what the session reads with a message of the user, what sends back a reply, or nothing.
pub fn hook_answer(guard: &Guard, input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(input).ok()?;
    let answer = match input.get("hook_event_name").and_then(Value::as_str)? {
        "PreToolUse" => serde_json::json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": guard.refusal(&input)? } }),
        "UserPromptSubmit" => serde_json::json!({ "hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit", "additionalContext": guard.prompt_context(&input)? } }),
        "Stop" => serde_json::json!({ "decision": "block", "reason": guard.reply_refusal(&input)? }),
        _ => return None,
    };
    Some(answer.to_string())
}

/// Whether the session of `input` is one the user is away from.
fn is_away(input: &str) -> bool {
    let session = serde_json::from_str::<Value>(input).ok().and_then(|input| input.get("session_id")?.as_str().map(str::to_string));
    let Some(session) = session else {
        return false;
    };
    away::default_root().ok().and_then(|root| away::until(&root, &session)).is_some_and(|until| until > away::now())
}

/// Whether the guard refuses anything: the user turned it on with the file `guard` of
/// kindric-accounts' configuration folder, or it runs for a workflow's agent node, whose git
/// belongs to the workflow.
pub fn is_on(paths: Option<&Paths>, node: bool) -> bool {
    node || paths.is_some_and(|paths| paths.guard_file().exists())
}

/// `kindric guard-hook`: reads Claude Code's input and prints the refusal; `node` says it runs for
/// a workflow's agent node. Nothing that goes wrong may disturb the session: it prints nothing
/// then, and the tool runs.
pub fn run_hook(node: bool) {
    let mut input = String::new();
    if io::Read::read_to_string(&mut io::stdin(), &mut input).is_err() {
        return;
    }
    let paths = Paths::from_env().ok();
    let memory = paths.as_ref().and_then(|paths| Memory::default_root_for(paths).ok());
    let home = paths.as_ref().and_then(|paths| paths.home().map(Path::to_path_buf));
    let cwd = serde_json::from_str::<Value>(&input).ok().and_then(|input| input.get("cwd")?.as_str().map(PathBuf::from));
    // A workflow's agent node has no user writing to it: it keeps to its own checks.
    let files = match (&memory, &home, cwd) {
        (Some(memory), Some(home), Some(cwd)) if !node => rules::files_for(memory, &cwd, home),
        _ => Vec::new(),
    };
    let (found, _) = rules::load(&files);
    let builtin = is_on(paths.as_ref(), node);
    if !builtin && found.is_empty() && files.is_empty() {
        return;
    }
    let guard = Guard { memory, home, away: is_away(&input), node, builtin, rules: found, rule_file: files.first().cloned() };
    if let Some(answer) = hook_answer(&guard, &input) {
        println!("{answer}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-guard-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn guard(away: bool) -> Guard {
        Guard { memory: None, home: None, away, node: false, builtin: true, rules: Vec::new(), rule_file: None }
    }

    fn bash(command: &str) -> Value {
        json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": command } })
    }

    fn refused(guard: &Guard, command: &str) -> bool {
        guard.refusal(&bash(command)).is_some()
    }

    const PROPOSED_RULES: &str = r#"
[[rule]]
id = "back-to-main"
on = "proposed"
pattern = 'git switch -c'
unless = 'git switch main'
message = "End with git switch main."
triggers = ["git switch -c x && git push"]
ignores = ["git switch -c x && git push && git switch main"]
"#;

    fn proposed_guard() -> Guard {
        let rules = rules::parse(PROPOSED_RULES, Path::new("/m/regles-hooks.toml")).unwrap();
        assert!(rules.iter().all(|rule| rules::failures(rule).is_empty()));
        Guard { builtin: false, rules, ..guard(false) }
    }

    #[test]
    fn a_reply_that_gives_a_forbidden_command_is_sent_back_once() {
        let guard = proposed_guard();
        let answer = |reply: &str, again: bool| {
            hook_answer(&guard, &json!({ "hook_event_name": "Stop", "stop_hook_active": again, "last_assistant_message": reply }).to_string())
        };
        let wrong = "Run:\n\n```sh\ngit switch -c x &&\n  git push\n```\n";
        let sent_back: Value = serde_json::from_str(&answer(wrong, false).unwrap()).unwrap();
        assert_eq!(sent_back["decision"], "block");
        assert!(sent_back["reason"].as_str().unwrap().contains("End with git switch main."));
        assert!(answer(wrong, true).is_none(), "once per turn");
        assert!(answer("```sh\ngit switch -c x &&\n  git switch main\n```", false).is_none(), "the block is read whole");
        assert!(answer("`git switch -c x` makes a branch.", false).is_none(), "text is not a command to run");
        assert!(answer(&format!("```\ngit switch main\n```\n{wrong}"), false).is_some(), "each block on its own");
        assert!(hook_answer(&guard, r#"{"hook_event_name":"Stop","stop_hook_active":false}"#).is_none(), "no reply given");
        assert!(guard.refusal(&bash("git switch -c x")).is_none(), "what the session runs is for `command` rules");
    }

    #[test]
    fn the_text_of_a_here_document_is_not_a_command_unless_a_shell_reads_it() {
        let guard = guard(false);
        for command in [
            "cat > note.md <<'EOF'\ngit push\npip install x\nEOF",
            "cat <<EOF > note.md\n- give the user:\ngit push\nEOF\nls",
            "cat <<-\"END\" | tee a.md\n\tgit push\n\tEND\nls",
            "cat <<A > a <<\\B\ngit push\nA\ngit push\nB\nls",
            "python3 - <<'PY'\nx = \"\"\"\ngit push\n\"\"\"\nPY",
        ] {
            assert!(!refused(&guard, command), "{command}");
        }
        for command in [
            "cat > note.md <<'EOF'\nx\nEOF\ngit push",
            "cat > note.md <<'EOF'\ndon't\nEOF\ngit push",
            "cat <<'EOF' > a && git push\nx\nEOF",
            "bash <<'EOF'\ngit push\nEOF",
            "sudo /bin/sh -s <<EOF\ngit push\nEOF",
            "cat <<'EOF' | bash\ngit push\nEOF",
            "cat <<'EOF' |\ngit push\nEOF\nbash",
            "ssh host <<'EOF'\ngit push\nEOF",
            "while read -r line; do eval \"$line\"; done <<'EOF'\ngit push\nEOF",
            "cat <<EOF\n$(git push)\nEOF",
            "cat <<EOF\n`git push`\nEOF",
            "echo $((1 << 2))\ngit push",
            "cat <<'EOF'\ngit push",
            "cat <<< x\ngit push",
            "bash -c \"cat <<'EOF'\nx\nEOF\ngit push\"",
        ] {
            assert!(refused(&guard, command), "{command}");
        }
    }

    #[test]
    fn the_guard_is_off_until_its_file_is_there_but_for_a_workflows_agent() {
        let root = scratch("on");
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.clone());
        assert!(!is_on(Some(&paths), false), "no file");
        assert!(!is_on(None, false), "no configuration folder");
        assert!(is_on(Some(&paths), true), "a workflow's agent never writes with git");
        fs::create_dir_all(&paths.config_dir).unwrap();
        fs::write(paths.guard_file(), "").unwrap();
        assert!(is_on(Some(&paths), false));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn commands_that_change_the_environment_are_refused_and_their_reads_pass() {
        let guard = guard(false);
        for command in [
            "pacman -S ripgrep",
            "sudo pacman -Syu",
            "pacman -Rns old",
            "yay",
            "yay ripgrep",
            "pip install requests",
            "python3 -m pip install x",
            "python -m venv .venv",
            "bash -c \"pip install x\"",
            "cd /tmp && uv sync",
            "uv venv",
            "uv pip install x",
            "npm i -g typescript",
            "npm install --global x",
            "mise use node@22",
            "mise install",
            "cargo install ripgrep",
            "rustup target add x86_64-pc-windows-gnu",
            "omarchy pkg add foo",
            "eval 'pacman -S x'",
        ] {
            assert!(refused(&guard, command), "{command} must be refused");
        }
        for command in [
            "pacman -Q",
            "pacman -Ss ripgrep",
            "pacman -Si ripgrep",
            "yay -Ss foo",
            "pip list",
            "npm i",
            "npm install",
            "uv run pytest",
            "mise ls",
            "cargo add serde",
            "cargo build",
            "rustup show",
            "echo 'pacman -S x'",
            "grep -r 'pip install' docs",
        ] {
            assert!(!refused(&guard, command), "{command} must pass");
        }
    }

    #[test]
    fn git_that_writes_is_refused_and_git_that_reads_passes() {
        let guard = guard(false);
        for command in [
            "git commit -m x",
            "git add -A",
            "git status && git add -A",
            "git push",
            "git checkout -- file",
            "git branch new",
            "git branch -D old",
            "git -C dir stash",
            "git stash pop",
            "git tag v1",
            "git worktree add ../x",
            "git remote add o url",
            "git config user.name x",
            "git some-unknown-thing",
            "cd x && git -c core.pager=cat merge main",
        ] {
            assert!(refused(&guard, command), "{command} must be refused");
        }
        for command in [
            "git status",
            "git log --oneline -3",
            "git diff HEAD~1",
            "git -C /x show abc",
            "git --no-pager log",
            "git fetch",
            "git branch",
            "git branch -a",
            "git branch --list 'f*'",
            "git tag -l",
            "git stash list",
            "git worktree list",
            "git remote -v",
            "git config --get user.name",
            "git rev-parse HEAD",
            "git --version",
        ] {
            assert!(!refused(&guard, command), "{command} must pass");
        }
    }

    #[test]
    fn while_the_user_is_away_git_is_left_to_the_away_hook() {
        let away = guard(true);
        assert!(!refused(&away, "git commit -m x"));
        assert!(!refused(&away, "git push"), "away-hook refuses it, not the guard");
        assert!(refused(&away, "pip install x"), "the environment stays refused");
    }

    #[test]
    fn a_workflow_agent_may_do_anything_in_its_worktree_but_write_with_git() {
        let node = Guard { node: true, ..guard(false) };
        for command in ["git commit -m x", "cd sub && git add -A", "git push", "git update-ref refs/heads/main HEAD"] {
            assert!(refused(&node, command), "{command} is left to a node of the workflow");
        }
        let reason = node.command_refusal("git commit -m x", None).unwrap();
        assert!(reason.contains("a node of the workflow commits them"), "{reason}");
        for command in ["git status", "git diff", "pip install x", "npm install"] {
            assert!(!refused(&node, command), "{command} is the sandbox's business in a node");
        }
        assert!(refused(&node, "ollama serve"), "a model server stays with its unit");
    }

    #[test]
    fn model_servers_start_only_through_their_unit() {
        let guard = guard(false);
        for command in ["ollama serve", "OLLAMA_MAX_LOADED_MODELS=1 nohup ollama serve", "llama-server -m x.gguf", "~/.local/bin/qwen4-server -c 4096"] {
            assert!(refused(&guard, command), "{command} must be refused");
        }
        for command in ["systemctl start ollama", "systemctl --user start qwen4-server", "ollama list", "ollama ps", "ollama run gemma4"] {
            assert!(!refused(&guard, command), "{command} must pass");
        }
    }

    /// A memory with one decision, `projets/app/decisions/2026-12-08-1.md`, and a note beside it.
    fn memory(label: &str) -> (PathBuf, Guard) {
        let root = scratch(label);
        let memory = root.join("memory");
        fs::create_dir_all(memory.join("projets/app/decisions")).unwrap();
        fs::create_dir_all(memory.join("projets/app/knowledge")).unwrap();
        fs::write(memory.join("projets/app/decisions/2026-12-08-1.md"), "decided").unwrap();
        fs::write(memory.join("projets/app/knowledge/note.md"), "note").unwrap();
        let guard = Guard { memory: Some(memory), home: Some(root.clone()), ..guard(false) };
        (root, guard)
    }

    fn file_tool(tool: &str, path: &Path) -> Value {
        json!({ "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": { "file_path": path.to_string_lossy(), "content": "x" } })
    }

    #[test]
    fn a_decision_that_exists_is_never_written_over_by_a_file_tool() {
        let (root, guard) = memory("file-tool");
        let decisions = root.join("memory/projets/app/decisions");
        let existing = decisions.join("2026-12-08-1.md");
        for tool in ["Write", "Edit", "MultiEdit"] {
            assert!(guard.refusal(&file_tool(tool, &existing)).is_some(), "{tool} on an existing decision");
        }
        assert_eq!(guard.refusal(&file_tool("Write", &decisions.join("2026-12-08-2.md"))), None, "a new decision");
        assert_eq!(guard.refusal(&file_tool("Edit", &root.join("memory/projets/app/knowledge/note.md"))), None, "another note");
        assert_eq!(guard.refusal(&file_tool("Read", &existing)), None, "reading");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_decision_that_exists_is_never_written_over_by_a_command() {
        let (root, guard) = memory("command");
        let decisions = root.join("memory/projets/app/decisions");
        let existing = decisions.join("2026-12-08-1.md").display().to_string();
        let cwd = |command: &str, dir: &Path| {
            let input = json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "cwd": dir.to_string_lossy(), "tool_input": { "command": command } });
            guard.refusal(&input).is_some()
        };
        for command in [
            format!("echo x > {existing}"),
            format!("echo x >{existing}"),
            format!("cat <<'EOF' > \"{existing}\"\nx\nEOF"),
            format!("echo x | tee {existing}"),
            format!("sed -i 's/a/b/' {existing}"),
            format!("mv /tmp/x {existing}"),
            format!("cp /tmp/2026-12-08-1.md {}", decisions.display()),
            "echo x > ~/memory/projets/app/decisions/2026-12-08-1.md".to_string(),
        ] {
            assert!(refused(&guard, &command), "{command} must be refused");
        }
        assert!(cwd("echo x > 2026-12-08-1.md", &decisions), "a path relative to the session's folder");
        assert!(cwd("cd projets/app/decisions && echo x > 2026-12-08-1.md", &root.join("memory")), "after cd");
        for command in [
            format!("cat {existing}"),
            format!("echo x >> {existing}"),
            format!("echo x | tee -a {existing}"),
            format!("echo x > {}", decisions.join("2026-12-08-2.md").display()),
            format!("grep -l x {}", decisions.display()),
        ] {
            assert!(!refused(&guard, &command), "{command} must pass");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_answer_is_a_refusal_in_claude_codes_form_and_nothing_else_is_said() {
        let guard = guard(false);
        let answer = hook_answer(&guard, &bash("git commit -m x").to_string()).unwrap();
        let value: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(value["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(value["hookSpecificOutput"]["permissionDecision"], "deny");
        assert!(value["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().contains("git commit"));
        let reason = guard.command_refusal("git switch -c fix", None).unwrap();
        assert!(reason.contains("ends with `git switch main`"), "a branch command leaves the copy on main: {reason}");
        assert_eq!(hook_answer(&guard, &bash("git status").to_string()), None);
        assert_eq!(hook_answer(&guard, "not json"), None);
        let other = json!({ "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": { "command": "git commit" } });
        assert_eq!(hook_answer(&guard, &other.to_string()), None, "only before a tool");
    }

    fn with_rules(text: &str) -> Guard {
        let rules = rules::parse(text, Path::new("/m/regles-hooks.toml")).unwrap();
        Guard { builtin: false, rules, rule_file: Some(PathBuf::from("/m/projets/app/regles-hooks.toml")), ..guard(false) }
    }

    const RULES: &str = r#"
[[rule]]
id = "no-push"
on = "command"
pattern = '^git push\b'
message = "Give the user the command."

[[rule]]
id = "no-env"
on = "write"
pattern = '/\.env$'
message = "Never write a .env."

[[rule]]
id = "short"
on = "prompt"
pattern = '\S'
max_words = 4
unless = '^(oui|go)\b'
message = "Say in one line what you understood."
"#;

    #[test]
    fn the_users_rules_refuse_their_commands_and_files_with_kindrics_own_checks_off() {
        let guard = with_rules(RULES);
        let refusal = guard.refusal(&bash("cd /p && git push origin main")).unwrap();
        assert!(refusal.contains("no-push") && refusal.contains("Give the user the command"), "{refusal}");
        assert!(refused(&guard, "echo x > /p/.env"), "a file the shell writes");
        assert!(refused(&guard, "cd /p && cp a .env"), "past cd");
        assert!(guard.refusal(&file_tool("Write", Path::new("/p/.env"))).is_some(), "a file a tool writes");
        assert!(guard.refusal(&file_tool("Write", Path::new("/p/env.md"))).is_none());
        assert!(!refused(&guard, "git commit -m x"), "kindric's own git check is off");
        assert!(!refused(&guard, "sudo pacman -S x"), "and so is the environment's");
    }

    #[test]
    fn the_users_message_gets_the_reminders_that_fit_it_and_how_to_make_a_rule() {
        let guard = with_rules(RULES);
        let prompt = |message: &str| json!({ "hook_event_name": "UserPromptSubmit", "prompt": message, "cwd": "/p" });
        let short = guard.prompt_context(&prompt("ajoute coderabbit a kindric")).unwrap();
        assert!(short.contains("`short`") && short.contains("one line"), "{short}");
        assert_eq!(guard.prompt_context(&prompt("go")), None);
        assert_eq!(guard.prompt_context(&prompt("un message bien plus long que quatre mots")), None);
        let rule = guard.prompt_context(&prompt("nouvelle règle : jamais de push, tu donnes la commande")).unwrap();
        assert!(rule.contains("/m/projets/app/regles-hooks.toml") && rule.contains("kindric rule check"), "{rule}");

        let answer: Value = serde_json::from_str(&hook_answer(&guard, &prompt("note le projet").to_string()).unwrap()).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        assert!(answer["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("`short`"));
        assert_eq!(hook_answer(&guard, &prompt("oui").to_string()), None, "nothing to say");
    }
}
