//! « try it » under an agent in the settings (decisions 674, 681): which agent a session would
//! hand each of a few typical requests to. kindric writes the list of agents itself, as the Agent
//! tool of Claude Code shows them (`- name: description (Tools: …)`): Claude Code's own agents,
//! those of all sessions and of the project, the agent being written in place of its saved
//! version. haiku reads it with no tool at all, so nothing runs, and answers in a fixed form. It
//! is a signal, not a proof: the model of the real sessions may choose otherwise.

use std::fs;
use std::io;
use std::time::Duration;

use kindric_accounts::Paths;
use kindric_accounts::agents::{self, AgentInput, AgentView, Previous};
use serde::Serialize;
use serde_json::Value;

use crate::marketplace::claude_json;

const TIMEOUT: Duration = Duration::from_secs(180);
/// At most this many requests, and this many characters each.
pub const MAX_REQUESTS: usize = 6;
const MAX_REQUEST: usize = 500;

/// Claude Code's own agents, with the words its Agent tool gives them (Claude Code 2.1, read in a
/// session on 2026-12-07).
const BUILT_IN: [(&str, &str, &str); 3] = [
    (
        "general-purpose",
        "General-purpose agent for researching complex questions, searching for code, and executing multi-step tasks. When you are searching for a keyword or file and are not confident that you will find the right match in the first few tries use this agent to perform the search for you.",
        "*",
    ),
    (
        "Explore",
        "Read-only search agent for broad fan-out searches, when answering means sweeping many files, directories, or naming conventions and you only need the conclusion, not the file dumps.",
        "All tools except Agent, Edit, Write, NotebookEdit",
    ),
    (
        "Plan",
        "Software architect agent for designing implementation plans. Use this when you need to plan the implementation strategy for a task.",
        "All tools except Agent, Edit, Write, NotebookEdit",
    ),
];

const INSTRUCTIONS: &str = "You are the main session of Claude Code. Your Agent tool can hand a task to one of the agent types listed below. For each numbered request the user gives, say which agent type you would hand it to with the Agent tool, exactly as it is named in the list, or null if you would do it yourself. Do not do the requests. Answer only in the form asked.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub request: String,
    /// The agent type chosen, or none: the session would do it itself.
    pub agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TryResult {
    /// The name the agent being written has in the list (`project:reviewer`).
    pub expected: String,
    pub choices: Vec<Choice>,
    pub account: String,
    pub cost_usd: Option<f64>,
}

/// The name a session sees for an agent of the project `zone`, or of all sessions.
fn listed_name(zone: Option<&str>, name: &str) -> String {
    format!("{}:{name}", if zone.is_some() { kindric_accounts::projects::PLUGIN_NAME } else { kindric_accounts::projects::GLOBAL_PLUGIN_NAME })
}

/// An agent as the list gives it: its place (a project, or none), name, description and tools.
struct Listed<'a> {
    zone: Option<&'a str>,
    name: &'a str,
    description: &'a str,
    tools: Option<&'a [String]>,
}

/// The agent types a session of the project `zone` (or of no project) would see, with the draft
/// in place of `previous`; a project's agent hides one of all sessions of the same name.
pub fn agent_list(saved: &[AgentView], zone: Option<&str>, previous: Option<&Previous>, draft: &AgentInput) -> String {
    let is_previous = |agent: &AgentView| previous.is_some_and(|previous| previous.zone == agent.zone && previous.file == agent.file);
    let mut given: Vec<Listed> = saved
        .iter()
        .filter(|agent| !is_previous(agent) && (agent.zone.is_none() || agent.zone.as_deref() == zone))
        .map(|agent| Listed { zone: agent.zone.as_deref(), name: &agent.name, description: &agent.description, tools: agent.tools.as_deref() })
        .collect();
    given.push(Listed { zone, name: &draft.name, description: &draft.description, tools: draft.tools.as_deref() });
    let project_names: Vec<&str> = given.iter().filter(|agent| agent.zone.is_some()).map(|agent| agent.name).collect();
    given.retain(|agent| agent.zone.is_some() || !project_names.contains(&agent.name));
    let line = |name: &str, description: &str, tools: &str| format!("- {name}: {} (Tools: {tools})\n", description.trim().replace('\n', " "));
    let mut text: String = BUILT_IN.iter().map(|(name, description, tools)| line(name, description, tools)).collect();
    for agent in given {
        let tools = agent.tools.map_or_else(|| "*".to_string(), |tools| tools.join(", "));
        text.push_str(&line(&listed_name(agent.zone, agent.name), agent.description, &tools));
    }
    text
}

fn schema() -> String {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["choices"],
        "properties": {"choices": {"type": "array", "items": {
            "type": "object", "additionalProperties": false, "required": ["request", "agent"],
            "properties": {"request": {"type": "integer"}, "agent": {"type": ["string", "null"]}}
        }}}
    })
    .to_string()
}

/// The requests kept: not empty, at most `MAX_REQUESTS`, each cut to `MAX_REQUEST` characters.
pub fn requests_of(lines: &[String]) -> Vec<String> {
    lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty()).take(MAX_REQUESTS).map(|line| line.chars().take(MAX_REQUEST).collect()).collect()
}

/// The choices in `output`, the JSON of `claude -p`, request by request; an error when it failed
/// or did not answer in the form asked.
pub fn choices_of(output: &str, requests: &[String]) -> io::Result<(Vec<Choice>, Option<f64>)> {
    let value: Value = serde_json::from_str(output.trim()).map_err(|_| io::Error::other("the try gave no answer kindric could read"))?;
    let cost = value.get("total_cost_usd").and_then(Value::as_f64);
    if value.get("is_error").and_then(Value::as_bool).unwrap_or(true) {
        let why = value.get("result").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(io::Error::other(format!("the try failed: {why}")));
    }
    let answered = value.pointer("/structured_output/choices").and_then(Value::as_array).ok_or_else(|| io::Error::other("the try did not answer in the form asked"))?;
    let choices = requests
        .iter()
        .enumerate()
        .map(|(index, request)| {
            let agent = answered
                .iter()
                .find(|choice| choice.get("request").and_then(Value::as_u64) == Some(index as u64 + 1))
                .and_then(|choice| choice.get("agent").and_then(Value::as_str))
                .map(String::from);
            Choice { request: request.clone(), agent }
        })
        .collect();
    Ok((choices, cost))
}

/// Asks a session of haiku on `account` which agent it would hand each of `requests` to, the draft
/// being an agent of the project `zone`, or of all sessions.
pub fn try_agent(paths: &Paths, account: &str, zone: Option<&str>, previous: Option<&Previous>, draft: &AgentInput, requests: &[String]) -> io::Result<TryResult> {
    let requests = requests_of(requests);
    if requests.is_empty() {
        return Err(io::Error::other("write at least one request to try"));
    }
    let saved = agents::list(paths).map_err(|error| io::Error::other(error.to_string()))?;
    let instructions = format!("{INSTRUCTIONS}\n\nAgent types:\n{}", agent_list(&saved, zone, previous, draft));
    let input: String = requests.iter().enumerate().map(|(index, request)| format!("{}. {request}\n", index + 1)).collect();
    let cwd = paths.kindric_data_dir().ok_or_else(|| io::Error::other("kindric has no data folder"))?.join("agent-try");
    fs::create_dir_all(&cwd)?;
    let output = claude_json(paths, account, &instructions, &schema(), input, &cwd, TIMEOUT)?.ok_or_else(|| io::Error::other("the try took more than 3 minutes and was stopped"))?;
    let (choices, cost_usd) = choices_of(&output, &requests)?;
    Ok(TryResult { expected: listed_name(zone, &draft.name), choices, account: account.to_string(), cost_usd })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(name: &str, zone: Option<&str>, description: &str) -> AgentView {
        AgentView { name: name.into(), file: name.into(), zone: zone.map(String::from), description: description.into(), tools: None, model: None, others: Vec::new(), instructions: String::new() }
    }

    fn draft(name: &str) -> AgentInput {
        AgentInput { name: name.into(), description: "Reviews a diff.\nUse it after a change.".into(), tools: Some(vec!["Read".into(), "Grep".into()]), model: None, instructions: String::new() }
    }

    #[test]
    fn the_list_has_the_built_in_agents_those_of_the_place_and_the_draft_in_place_of_its_version() {
        let saved = [view("explainer", None, "Explains."), view("reviewer", Some("api"), "old"), view("tester", Some("web"), "Tests."), view("helper", None, "global helper"), view("helper", Some("api"), "api helper")];
        let previous = Previous { zone: Some("api".into()), file: "reviewer".into() };
        let list = agent_list(&saved, Some("api"), Some(&previous), &draft("reviewer"));
        assert!(list.starts_with("- general-purpose: "));
        assert!(list.contains("- global:explainer: Explains. (Tools: *)\n"));
        assert!(list.contains("- project:reviewer: Reviews a diff. Use it after a change. (Tools: Read, Grep)\n"), "{list}");
        assert!(!list.contains(": old"), "the saved version is replaced");
        assert!(!list.contains("tester"), "another project's agent is not there");
        assert!(list.contains("- project:helper: api helper") && !list.contains("global:helper"), "the project's wins");
        let global = agent_list(&saved, None, None, &draft("new"));
        assert!(global.contains("- global:new: ") && !global.contains("project:"), "{global}");
    }

    #[test]
    fn the_answer_is_read_request_by_request_and_anything_else_is_an_error() {
        let requests = vec!["review my commit".to_string(), "is it right?".to_string()];
        let output = r#"{"is_error": false, "total_cost_usd": 0.002, "structured_output": {"choices": [{"request": 2, "agent": null}, {"request": 1, "agent": "project:reviewer"}]}}"#;
        let (choices, cost) = choices_of(output, &requests).unwrap();
        assert_eq!(choices, [Choice { request: "review my commit".into(), agent: Some("project:reviewer".into()) }, Choice { request: "is it right?".into(), agent: None }]);
        assert_eq!(cost, Some(0.002));
        assert!(choices_of(r#"{"is_error": true, "result": "limit"}"#, &requests).unwrap_err().to_string().contains("limit"));
        assert!(choices_of(r#"{"is_error": false}"#, &requests).is_err());
        assert!(choices_of("not json", &requests).is_err());
    }

    #[test]
    fn empty_requests_are_dropped_and_long_ones_cut() {
        let kept = requests_of(&["  ".into(), "a".into(), "x".repeat(900), "b".into(), "c".into(), "d".into(), "e".into(), "f".into()]);
        assert_eq!(kept.len(), MAX_REQUESTS);
        assert_eq!(kept[1].chars().count(), MAX_REQUEST);
    }

    /// `KINDRIC_TRY_ACCOUNT=<account> cargo test -p kindric-core real_try -- --ignored --nocapture`
    #[test]
    #[ignore = "runs haiku on a real account"]
    fn real_try_picks_the_agent_for_its_requests() {
        let account = std::env::var("KINDRIC_TRY_ACCOUNT").expect("KINDRIC_TRY_ACCOUNT names the account the try runs on");
        let paths = Paths::from_env().unwrap();
        let draft = AgentInput {
            name: "migrations".into(),
            description: "Writes and checks SQL migrations for the database: use it whenever a table, column or index has to change.".into(),
            tools: Some(vec!["Read".into(), "Edit".into(), "Write".into()]),
            model: None,
            instructions: "Write the migration.".into(),
        };
        let requests = ["add a column email to the users table".to_string(), "what is the capital of France?".to_string()];
        let result = try_agent(&paths, &account, None, None, &draft, &requests).unwrap();
        println!("{}", serde_json::to_string_pretty(&result).unwrap());
        assert_eq!(result.choices[0].agent.as_deref(), Some("global:migrations"));
    }
}
