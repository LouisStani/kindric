//! The rules the user asked for, kept as hooks rather than as lines of text (decision 826): the
//! file `regles-hooks.toml` of the memory's `global/` folder and of each zone that holds the
//! session's folder. A rule says what it watches (a shell command, a file written, a command given
//! to the user, the user's message), a pattern, the message the session gets, and examples that
//! must and must not set it off. `kindric guard-hook` applies the rules; `kindric rule check` runs
//! their examples through the same code, so that a rule written is a rule that works.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kindric_accounts::Paths;
use kindric_accounts::memory::{Memory, Reader};
use regex::{Regex, RegexBuilder};
use serde::Deserialize;

use crate::away::program;
use crate::guard::flattened;

/// The name of a file of rules, in `global/` and in a zone.
pub const FILE: &str = "regles-hooks.toml";

/// What a rule watches.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum On {
    /// Each simple command of a shell command, as its words separated by spaces: refused.
    Command,
    /// The path of each file a tool or a shell command writes: refused.
    Write,
    /// The user's message: the rule's message is added to what the session reads with it.
    Prompt,
    /// Each code block of the reply that ends a turn, whole: the session is told once to correct
    /// what it gives the user to run.
    Proposed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesFile {
    #[serde(default)]
    rule: Vec<RawRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    id: String,
    on: On,
    pattern: String,
    #[serde(default)]
    unless: Option<String>,
    #[serde(default)]
    max_words: Option<usize>,
    message: String,
    #[serde(default)]
    triggers: Vec<String>,
    #[serde(default)]
    ignores: Vec<String>,
}

/// A rule read from a file, its patterns compiled. Patterns ignore case.
#[derive(Debug)]
pub struct Rule {
    pub id: String,
    pub on: On,
    pattern: Regex,
    unless: Option<Regex>,
    max_words: Option<usize>,
    pub message: String,
    pub triggers: Vec<String>,
    pub ignores: Vec<String>,
    /// The file it comes from.
    pub source: PathBuf,
}

impl Rule {
    /// Whether one text the rule watches sets it off: a simple command, a path, a message or
    /// a code block.
    fn matches(&self, text: &str) -> bool {
        let text = text.trim();
        if self.max_words.is_some_and(|max| text.split_whitespace().count() > max) {
            return false;
        }
        if self.unless.as_ref().is_some_and(|unless| unless.is_match(text)) {
            return false;
        }
        self.pattern.is_match(text)
    }

    /// Whether the rule goes off for a whole shell command: one of its simple commands matches,
    /// with what `sh -c` and `eval` run read in their place.
    pub fn matches_command(&self, command: &str) -> bool {
        flattened(command, 0).iter().any(|words| self.matches(&command_text(words)))
    }

    /// Whether the rule goes off for `example`, read as what it watches: the hooks' own test.
    pub fn goes_off(&self, example: &str) -> bool {
        match self.on {
            On::Command => self.matches_command(example),
            On::Write | On::Prompt | On::Proposed => self.matches(example),
        }
    }

    /// The refusal or the reminder the session reads.
    pub fn notice(&self) -> String {
        format!("Rule `{}` of {}: {}", self.id, self.source.display(), self.message)
    }
}

/// A simple command as one line: its program and arguments, past the assignments and wrappers
/// (`env`, `sudo`, `command`…) the shell reader skips.
fn command_text(words: &[String]) -> String {
    match program(words) {
        Some((name, args)) => std::iter::once(name).chain(args.iter().map(String::as_str)).collect::<Vec<_>>().join(" "),
        None => words.join(" "),
    }
}

fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern).case_insensitive(true).build()
}

/// The rules of `text`, read from `source`, or what is wrong with it.
pub fn parse(text: &str, source: &Path) -> Result<Vec<Rule>, String> {
    let file: RulesFile = toml::from_str(text).map_err(|error| error.to_string())?;
    let mut rules = Vec::new();
    for raw in file.rule {
        let pattern = compile(&raw.pattern).map_err(|error| format!("rule `{}`: pattern: {error}", raw.id))?;
        let unless = match raw.unless.as_deref().map(compile) {
            Some(Ok(unless)) => Some(unless),
            Some(Err(error)) => return Err(format!("rule `{}`: unless: {error}", raw.id)),
            None => None,
        };
        if raw.id.trim().is_empty() || raw.message.trim().is_empty() {
            return Err("a rule needs an id and a message".into());
        }
        rules.push(Rule {
            id: raw.id,
            on: raw.on,
            pattern,
            unless,
            max_words: raw.max_words,
            message: raw.message,
            triggers: raw.triggers,
            ignores: raw.ignores,
            source: source.to_path_buf(),
        });
    }
    Ok(rules)
}

/// The files of rules for a session in `directory`, the first to write a new rule in first: those
/// of the zones that hold it, the deepest first, then `global/`'s.
pub fn files_for(memory: &Path, directory: &Path, home: &Path) -> Vec<PathBuf> {
    let store = Memory::at(memory.to_path_buf());
    let reader = Reader { account: "", closed: false };
    let zones = store.zones_holding(directory, home, reader).map(|(zones, _)| zones).unwrap_or_default();
    let mut files: Vec<PathBuf> = zones.iter().map(|zone| store.projects_dir().join(zone).join(FILE)).collect();
    files.push(store.global_dir().join(FILE));
    files
}

/// The rules of `files`, and what could not be read. A missing file holds no rule.
pub fn load(files: &[PathBuf]) -> (Vec<Rule>, Vec<String>) {
    let mut rules = Vec::new();
    let mut problems = Vec::new();
    for file in files {
        match fs::read_to_string(file) {
            Ok(text) => match parse(&text, file) {
                Ok(found) => rules.extend(found),
                Err(problem) => problems.push(format!("{}: {problem}", file.display())),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {},
            Err(error) => problems.push(format!("{}: {error}", file.display())),
        }
    }
    (rules, problems)
}

/// What is wrong with `rule`: an example that does not do what it says, or no example that sets
/// it off.
pub fn failures(rule: &Rule) -> Vec<String> {
    let mut found = Vec::new();
    if rule.triggers.is_empty() {
        found.push("no example in `triggers`: nothing shows that it goes off".to_string());
    }
    for example in &rule.triggers {
        if !rule.goes_off(example) {
            found.push(format!("`{example}` should set it off, and does not"));
        }
    }
    for example in &rule.ignores {
        if rule.goes_off(example) {
            found.push(format!("`{example}` should not set it off, and does"));
        }
    }
    found
}

/// Words of a message that may ask for a new rule: `kindric guard-hook` then tells the session
/// how to make it a hook.
const RULE_REQUEST: &str = r"\bnouvelle r[eè]gle\b|\b(ajoute|cr[ée]e|fais|mets)[- ](moi )?(une|la|cette|en) r[eè]gle\b|\br[eè]gle\s*:|\bretiens\b|\bd[ée]sormais\b|\bdor[ée]navant\b|à partir de maintenant|\bnew rule\b|\bfrom now on\b";

/// Whether `message` may ask for a new rule.
pub fn asks_for_a_rule(message: &str) -> bool {
    compile(RULE_REQUEST).is_ok_and(|request| request.is_match(message))
}

/// What a session reads when the user's message may ask for a rule: how to make it a hook, in
/// `file`.
pub fn rule_request_notice(file: &Path) -> String {
    format!(
        "The user's message may ask for a new rule. If it does, make it a hook that works, not only a line of text: \
         add a [[rule]] to {} with `id`, `on` (\"command\" refuses a shell command, \"write\" refuses a file written, \
         \"proposed\" sends back a reply whose code block gives the user a wrong command, \
         \"prompt\" reminds the session when the user's message fits), `pattern` (a regular expression, case ignored; \
         `unless` and `max_words` narrow it), `message` (what the session reads), and examples: `triggers` that must set \
         it off, `ignores` that must not. Then run `kindric rule check` and fix the rule until it passes. A rule that a \
         program cannot check (how to answer, what to think) can only be a \"prompt\" reminder: tell the user so.",
        file.display()
    )
}

/// `kindric rule check [<folder>]`: the rules of a session in `folder` (the current one when none
/// is given), each with its examples run. Exits 1 when one fails or a file cannot be read.
pub fn run_check(folder: Option<&Path>) -> ExitCode {
    let directory = match folder.map(Path::to_path_buf).map_or_else(std::env::current_dir, Ok) {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("kindric rule check: cannot read the current folder: {error}");
            return ExitCode::FAILURE;
        },
    };
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("kindric rule check: {error}");
            return ExitCode::FAILURE;
        },
    };
    let (memory, home) = match (Memory::default_root_for(&paths), paths.home()) {
        (Ok(memory), Some(home)) => (memory, home.to_path_buf()),
        _ => {
            eprintln!("kindric rule check: no memory folder or no home folder: there are no rules to check");
            return ExitCode::FAILURE;
        },
    };
    let files = files_for(&memory, &directory, &home);
    let (report, ok) = check_report(&files);
    print!("{report}");
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// The report of `kindric rule check` on `files`, and whether every rule passes.
pub fn check_report(files: &[PathBuf]) -> (String, bool) {
    let (rules, problems) = load(files);
    let mut report = String::new();
    let mut ok = problems.is_empty();
    for problem in &problems {
        let _ = writeln!(report, "cannot read {problem}");
    }
    for rule in &rules {
        let failed = failures(rule);
        if failed.is_empty() {
            let _ = writeln!(report, "ok    {} ({})", rule.id, rule.source.display());
        } else {
            ok = false;
            let _ = writeln!(report, "FAIL  {} ({})", rule.id, rule.source.display());
            for failure in failed {
                let _ = writeln!(report, "      {failure}");
            }
        }
    }
    if rules.is_empty() && problems.is_empty() {
        let names: Vec<String> = files.iter().map(|file| file.display().to_string()).collect();
        let _ = writeln!(report, "no rules: none of {} exists or holds one", names.join(", "));
    }
    (report, ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-rules-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn one(text: &str) -> Rule {
        parse(text, Path::new("/m/regles-hooks.toml")).unwrap().remove(0)
    }

    const NO_PUSH: &str = r#"
[[rule]]
id = "no-push"
on = "command"
pattern = '^git( -C \S+)? push\b'
message = "No push: give the user the command."
triggers = ["git push origin main", "cd x && git -C y push", "sh -c 'git push'"]
ignores = ["git status", "echo git push"]
"#;

    #[test]
    fn a_command_rule_reads_each_simple_command_of_the_line() {
        let rule = one(NO_PUSH);
        assert_eq!(rule.on, On::Command);
        assert!(rule.goes_off("ls && git push"));
        assert!(rule.goes_off("sudo git push"), "past the wrapper");
        assert!(rule.goes_off("GIT_TRACE=1 git push"), "past the assignment");
        assert!(rule.goes_off("bash -c \"git push --force\""), "what bash -c runs");
        assert!(!rule.goes_off("git status; echo push"));
        assert!(failures(&rule).is_empty(), "{:?}", failures(&rule));
    }

    #[test]
    fn a_prompt_rule_keeps_to_its_words_and_its_exceptions() {
        let rule = one(
            r#"
[[rule]]
id = "short"
on = "prompt"
pattern = '\S'
max_words = 3
unless = '^(oui|go)\b'
message = "Say what you understood."
triggers = ["note le projet"]
ignores = ["oui fais le", "un message de plus de trois mots", "   "]
"#,
        );
        assert!(rule.goes_off("ajoute coderabbit"));
        assert!(!rule.goes_off("GO"), "case ignored");
        assert!(failures(&rule).is_empty(), "{:?}", failures(&rule));
    }

    #[test]
    fn the_check_names_each_example_that_does_not_do_what_it_says() {
        let rule = one(
            r#"
[[rule]]
id = "wrong"
on = "write"
pattern = '/decisions/'
message = "m"
triggers = ["/m/decisions/1.md", "/m/status/a.md"]
ignores = ["/m/decisions/2.md"]
"#,
        );
        let failed = failures(&rule);
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(failed[0].contains("/m/status/a.md") && failed[0].contains("should set it off"));
        assert!(failed[1].contains("/m/decisions/2.md") && failed[1].contains("should not"));
        let alone = one("[[rule]]\nid = \"a\"\non = \"write\"\npattern = \"x\"\nmessage = \"m\"\n");
        assert!(failures(&alone)[0].contains("no example"), "a rule nothing shows working fails");
    }

    #[test]
    fn a_file_that_cannot_be_read_as_rules_says_why() {
        let source = Path::new("/m/regles-hooks.toml");
        assert!(parse("[[rule]]\nid = \"a\"\non = \"shell\"\npattern = \"x\"\nmessage = \"m\"\n", source).is_err(), "unknown watch");
        assert!(parse("[[rule]]\nid = \"a\"\non = \"write\"\npattern = \"(\"\nmessage = \"m\"\n", source).unwrap_err().contains("pattern"));
        assert!(parse("[[rule]]\nid = \"a\"\non = \"write\"\npattern = \"x\"\nmessage = \"m\"\ntrigger = []\n", source).is_err(), "misspelt key");
        assert!(parse("", source).unwrap().is_empty());
    }

    #[test]
    fn the_rules_come_from_the_zones_that_hold_the_folder_then_from_global() {
        let root = scratch("files");
        let home = root.join("home");
        let memory = root.join("memory");
        let project = home.join("Dev/app");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(memory.join("projets/app")).unwrap();
        fs::create_dir_all(memory.join("projets/other")).unwrap();
        fs::create_dir_all(memory.join("global")).unwrap();
        fs::write(memory.join("projets/app/claude.md"), "---\ndirectory: ~/Dev/app\n---\n").unwrap();
        fs::write(memory.join("projets/other/claude.md"), "---\ndirectory: ~/Elsewhere\n---\n").unwrap();
        let files = files_for(&memory, &project.join("src"), &home);
        assert_eq!(files, vec![memory.join("projets/app").join(FILE), memory.join("global").join(FILE)]);
        assert_eq!(files_for(&memory, &home, &home), vec![memory.join("global").join(FILE)], "no zone: global alone");

        fs::write(memory.join("projets/app").join(FILE), NO_PUSH).unwrap();
        fs::write(memory.join("global").join(FILE), "not toml [").unwrap();
        let (rules, problems) = load(&files);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].source, memory.join("projets/app").join(FILE));
        assert_eq!(problems.len(), 1, "{problems:?}");
        let (report, ok) = check_report(&files);
        assert!(!ok && report.contains("ok    no-push") && report.contains("cannot read"), "{report}");

        fs::remove_file(memory.join("global").join(FILE)).unwrap();
        assert!(check_report(&files).1, "a missing file holds no rule");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_message_that_asks_for_a_rule_is_told_how_to_make_it_a_hook() {
        for message in [
            "nouvelle règle : jamais de push",
            "ajoute une règle pour ça",
            "retiens que joe est pro",
            "désormais tu reformules",
            "à partir de maintenant, pas de flou",
            "from now on, no push",
        ] {
            assert!(asks_for_a_rule(message), "{message}");
        }
        for message in ["règle le bug du popup", "ça marche toujours pas", "oui", "la règle de trois"] {
            assert!(!asks_for_a_rule(message), "{message}");
        }
        let notice = rule_request_notice(Path::new("/m/projets/app/regles-hooks.toml"));
        assert!(notice.contains("/m/projets/app/regles-hooks.toml") && notice.contains("kindric rule check"));
    }
}
