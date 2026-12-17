//! On Windows, a program started by a window opens a console of its own unless told not to. Every
//! launch in the sources hides it (`hide_console`) or says why not, in a `Console:` comment.

use std::fs;
use std::path::{Path, PathBuf};

const CRATES: [&str; 5] = ["accounts", "core", "desktop", "flows", "tui"];
/// What builds a program to start. The last ones give the command of Codex or OpenCode, shown or
/// not: their callers choose.
const LAUNCHES: [&str; 5] = ["Command::new(", "::command(&codex", "::command(&opencode", "command(codex, dir)", "command(opencode, dir)"];

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

fn is_fn(line: &str) -> bool {
    let line = line.trim_start();
    !line.starts_with("//") && (line.starts_with("fn ") || line.contains(" fn "))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Whether what is right above line `at` says what its console is, or keeps it to the tests.
fn says_console(lines: &[&str], at: usize) -> bool {
    lines[..at]
        .iter()
        .rev()
        .take_while(|line| line.trim_start().starts_with("//") || line.trim_start().starts_with("#["))
        .any(|line| line.contains("Console: ") || line.contains("#[cfg(test)]"))
}

/// The launches of `source` that neither hide their console nor say why, by line number.
fn forgotten(source: &str) -> Vec<usize> {
    // The tests of a module close it: what they start flashes for no one.
    let ends = ["\n#[cfg(test)]\nmod ", "\n#[cfg(test)]\npub(crate) mod ", "\n#[cfg(all(test"];
    let end = ends.iter().filter_map(|end| source.find(end)).min().unwrap_or(source.len());
    let lines: Vec<&str> = source[..end].lines().collect();
    let launches = |line: &str| !line.trim_start().starts_with("//") && !is_fn(line) && LAUNCHES.iter().any(|launch| line.contains(launch));
    (0..lines.len())
        .filter(|&at| launches(lines[at]))
        .filter(|&at| {
            let Some(start) = (0..at).rev().find(|&line| is_fn(lines[line]) && indent(lines[line]) < indent(lines[at])) else {
                return true;
            };
            let close = (at..lines.len()).find(|&line| lines[line].trim() == "}" && indent(lines[line]) == indent(lines[start]));
            let hidden = lines[start..close.unwrap_or(lines.len())].iter().any(|line| line.contains("hide_console("));
            !hidden && !says_console(&lines, at) && !says_console(&lines, start)
        })
        .map(|at| at + 1)
        .collect()
}

#[test]
fn every_launch_hides_its_console_or_says_why() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut seen = 0;
    let mut problems = Vec::new();
    for name in CRATES {
        let mut files = Vec::new();
        rust_files(&crates.join(name).join("src"), &mut files);
        for file in files {
            // A checkout on Windows may end its lines with \r\n.
            let source = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
            seen += source.matches("Command::new(").count();
            problems.extend(forgotten(&source).into_iter().map(|line| format!("{}:{line}", file.display())));
        }
    }
    assert!(seen > 30, "only {seen} launches found: the search is broken");
    assert!(
        problems.is_empty(),
        "a console window would flash on Windows. Call hide_console on the command, or say above it why not (`// Console: <reason>`):\n{}",
        problems.join("\n")
    );
}

#[test]
fn a_forgotten_launch_is_found() {
    assert_eq!(forgotten("fn a() {\n    Command::new(\"git\").output();\n}\n"), [2]);
    assert_eq!(forgotten("fn a() {\n    codex::command(&codex, dir).output();\n}\nfn b() {\n    hide_console(&mut c);\n}\n"), [2]);
    assert!(forgotten("fn a() {\n    let mut c = Command::new(\"git\");\n    hide_console(&mut c);\n}\n").is_empty());
    assert!(forgotten("fn a() {\n    // Console: the user types in it.\n    let c = Command::new(claude);\n}\n").is_empty());
    assert!(forgotten("fn a() {}\n\n#[cfg(test)]\nmod tests {\n    fn b() {\n        Command::new(\"git\");\n    }\n}\n").is_empty());
}
