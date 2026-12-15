//! Stands for Claude Code and for GitHub's `gh` in `tests/flows_e2e.rs`: the test copies it as
//! `claude` and `gh` in a folder of its `PATH`, and it acts as the name it was started under. It
//! keeps what it is asked in `FAKE_TOOLS_DIR`, where the test reads it, and answers from files the
//! test writes there. Nothing in it reaches a network or an account.
//!
//! - `claude -p --output-format json [--resume <id>]`: reads the message on stdin, answers in the
//!   format of Claude Code (a JSON line of type `result`) in the session resumed or a new one. A
//!   line `fake-gives: <JSON object>` of the message becomes the JSON block of the reply, with
//!   `%SESSION%` and `%TURN%` replaced by the session and the count of its turns.
//! - `claude agents --json`: `agents.json`, else `[]`. `claude auth status --json`: logged in.
//! - `gh pr list …`: `prs.json`, else `[]`. `gh pr create …`: a pull request's URL.
//!
//! Each call is a JSON line in `calls.jsonl`: the name, the arguments, the folder, the session.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

/// The URL `gh pr create` answers.
const PR_URL: &str = "https://github.com/kindric-tests/app/pull/12";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("fake-tools: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<ExitCode> {
    let dir = std::env::var_os("FAKE_TOOLS_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("FAKE_TOOLS_DIR is not set"))?;
    let program = std::env::current_exe()?
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match (program.as_str(), words.as_slice()) {
        ("claude", ["--version"]) => println!("9.9.9 (Claude Code)"),
        ("claude", ["auth", "status", ..]) => {
            println!(r#"{{"loggedIn": true, "authMethod": "claude.ai"}}"#);
        }
        ("claude", ["agents", ..]) => {
            log(&dir, &program, &args, None)?;
            print!("{}", read_or(&dir.join("agents.json"), "[]"));
        }
        ("claude", ["-p", ..]) => turn(&dir, &args)?,
        ("gh", ["pr", "list", ..]) => {
            log(&dir, &program, &args, None)?;
            print!("{}", read_or(&dir.join("prs.json"), "[]"));
        }
        ("gh", ["pr", "create", ..]) => {
            log(&dir, &program, &args, None)?;
            println!("{PR_URL}");
        }
        _ => {
            log(&dir, &program, &args, None)?;
            eprintln!("fake-tools: {program} does not know {args:?}");
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// One turn of `claude -p`: the message on stdin, the reply as Claude Code gives it.
fn turn(dir: &Path, args: &[String]) -> io::Result<()> {
    let mut message = String::new();
    io::stdin().read_to_string(&mut message)?;
    let sessions = dir.join("sessions");
    fs::create_dir_all(&sessions)?;
    let resumed = args
        .iter()
        .position(|arg| arg == "--resume")
        .and_then(|at| args.get(at + 1))
        .cloned();
    let session = match resumed {
        Some(session) => session,
        None => format!("00000000-0000-4000-8000-{:012}", fs::read_dir(&sessions)?.count() + 1),
    };
    let file = sessions.join(format!("{session}.txt"));
    let before = read_or(&file, "");
    let turns = before.matches("\n--- turn\n").count() + 1;
    fs::write(&file, format!("{before}\n--- turn\n{message}"))?;
    log(dir, "claude", args, Some(&session))?;
    let reply = match message.lines().find_map(|line| line.trim().strip_prefix("fake-gives:")) {
        Some(gives) => {
            let gives = gives
                .trim()
                .replace("%SESSION%", &session)
                .replace("%TURN%", &turns.to_string());
            format!("Done.\n```json\n{gives}\n```")
        }
        None => "Done.".to_owned(),
    };
    let result = json!({
        "type": "result",
        "subtype": "success",
        "is_error": false,
        "result": reply,
        "session_id": session,
    });
    println!("{result}");
    Ok(())
}

/// The text of `file`, or `default` when it is not there.
fn read_or(file: &Path, default: &str) -> String {
    fs::read_to_string(file).unwrap_or_else(|_| default.to_owned())
}

/// Keeps the call in `calls.jsonl`.
fn log(dir: &Path, program: &str, args: &[String], session: Option<&str>) -> io::Result<()> {
    let folder = std::env::current_dir().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
    let line: Value = json!({ "program": program, "args": args, "folder": folder, "session": session });
    let mut calls = OpenOptions::new().create(true).append(true).open(dir.join("calls.jsonl"))?;
    writeln!(calls, "{line}")
}
