//! The skill that tells agents how to build kindric's workflows with the user (decisions 751, 752):
//! written at each start where Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`, which
//! OpenCode reads too) find skills, as `ui_skill` does for the page.

use std::path::{Path, PathBuf};

use kindric_core::workflow::{DEFAULT_MAX_PARALLEL, DEFAULT_MAX_RUNS, MIN_EVERY_MINUTES};

use crate::ui_skill;

pub const NAME: &str = "kindric-workflows";

/// Where agents look for skills, under `home`.
pub fn folders(home: &Path) -> [PathBuf; 2] {
    [home.join(".claude").join("skills").join(NAME), home.join(".agents").join("skills").join(NAME)]
}

/// The skill.
pub fn text() -> String {
    format!(
        r#"---
name: {NAME}
description: Build or change a kindric workflow with the user, a graph of agent and tool blocks that kindric runs (like n8n), through the kindric MCP tools list_workflows, read_workflow, write_workflow and workflow_parts. Use when the user asks for a workflow, a pipeline or a chain of agents and tools, or to change one.
---

# Building kindric workflows

A workflow is a graph. Each block is an **agent** (it runs in its own session and gives back the fields its block declares) or a **tool** that kindric runs itself, without AI: a **script**, an **http** call, a **page** read. Links carry a block's output to the next ones.

## How to work

1. Ask what the workflow is for, what starts it (by hand, with the text typed at run as `{{{{input}}}}`; on its own every so often, or when a session of the project finishes a turn, or when a pull request opens: `schedule`) and what should come out, if the user did not say.
2. Call `workflow_parts`: the accounts an agent block can run on, the agents a block can hand its task to, what tools give back. Ask the user which account when it matters.
3. Write the whole workflow with `write_workflow`. If kindric refuses it, every problem comes back in one sentence: mend them all and write it again. Change an existing one with `read_workflow` first: the user may have moved or changed blocks in the page.
4. Tell the user it is in kindric's workflows page. **Never run it, and never ask to**: running opens sessions and spends the user's usage, the user starts it or gives it a schedule.

## Rules for a good workflow

- **A tool before an agent**: whenever a step can be done without AI (run tests, call an API, read a page, compute), make it a tool block. Agents are for what needs judgment.
- Give each agent block a precise task and a short output: few fields, each with a description. A `yes_no` field is what conditions read best.
- Keep `max_runs` low (default {DEFAULT_MAX_RUNS}): a loop that never succeeds stops there and asks the user.
- Blocks that do not depend on each other run at the same time (at most `max_parallel` sessions, default {DEFAULT_MAX_PARALLEL}).

## Format

```json
{{
  "name": "Review a PR",
  "blocks": [
    {{ "id": "tests", "title": "Run the tests", "kind": {{ "type": "script", "command": "cargo test --workspace", "directory": "~/Dev/Proj/app" }} }},
    {{ "id": "fix", "kind": {{ "type": "agent", "account": "louis", "agent": "fixer", "directory": "~/Dev/Proj/app",
        "prompt": "Fix the failing tests of PR {{{{input}}}}. The last run said: {{{{tests.output}}}}",
        "output": [ {{ "name": "done", "kind": "yes_no", "description": "the tests should pass now" }} ] }}, "max_runs": 3 }},
    {{ "id": "post", "kind": {{ "type": "http", "method": "POST", "url": "https://example.org/pr/{{{{input}}}}/ok", "body": "" }} }}
  ],
  "links": [
    {{ "from": "tests", "to": "fix", "condition": {{ "field": "ok", "op": "is", "value": "false" }} }},
    {{ "from": "fix", "to": "tests" }},
    {{ "from": "tests", "to": "post", "condition": {{ "field": "ok", "op": "is", "value": "true" }} }}
  ]
}}
```

- `id`: letters, digits, `_`, `-`; it is how links and `{{{{…}}}}` name the block. `title` is optional.
- **agent**: `directory` and `prompt` required; `output` lists its fields (`text`, `yes_no` or `number`); `account` (else the project's account) and `agent` (one of `workflow_parts`) are optional. kindric adds to the prompt how to give the output.
- **script**: `command` run by the system's shell in `directory`; gives `ok`, `code`, `output`. A script never takes `{{{{…}}}}`: it reads the input and the other blocks' fields from its environment, `$KINDRIC_INPUT` and `$KINDRIC_<BLOCK>_<FIELD>` (upper case, `-` as `_`, for example `$KINDRIC_TESTS_OUTPUT`).
- **http**: `method` (GET, POST, PUT, PATCH, DELETE), `url`, `body`; gives `ok` (2xx), `status`, `body`. A status that is not 2xx is an output, not a failure.
- **page**: `url`; gives `ok` and `text`, the words of the page. It only reads.
- `{{{{input}}}}` and `{{{{block.field}}}}` go in a prompt, a URL (encoded there) or a body. A block reads only blocks some links lead from to it, loops included, and its own last output.
- `position`: `[x, y]` on the page's canvas; leave it out, kindric places new blocks and keeps the user's places.
- `max_runs` per block, `max_parallel` per workflow: optional.
- `folder`, optional: the project folder the workflow belongs to: the page starts its new blocks there, and a pass started on its own shows in that project's tab. A workflow written again without it keeps the one it had. A new workflow made for a project: give that project's folder.
- `schedule`, optional: `{{ "every_minutes": 60, "input": "main" }}` and kindric starts the workflow on its own every 60 minutes (at least {MIN_EVERY_MINUTES}) while the app runs, never twice at once, with that text as `{{{{input}}}}`. Or `{{ "on": "session_done" }}`: a session of the workflow's project (its `folder` or its blocks') that finishes a turn starts it, `{{{{input}}}}` being the session's name, folder and last reply; the sessions of its passes start nothing. Or `{{ "on": "pr_opened" }}`: each pull request opened in the repository of its first folder starts it (kindric asks `gh` every 5 minutes), `{{{{input}}}}` being its number, title, branch and link. An event needs a folder. A workflow is an automation: no one watches it, its sessions ask no permission.

## Links, conditions, loops

- A link without `condition` always carries on. `condition`: `field` of the block it starts from, `op` among `is`, `is_not`, `contains` (texts, ignoring case), `value` (`true` or `false` for a yes_no field, a number for a number field).
- The first block always starts, and so does every block no link leads to.
- A block with several links coming in waits for each of them; a link whose condition is false, or whose block was skipped, counts as skipped. A block all of whose links are skipped is skipped.
- A link that goes back to an earlier block is a **loop**: that block runs again, in the same session for an agent, then what follows it. In the example, `fix` → `tests` runs the tests again until they pass, at most 3 times for `fix`.
- A workflow never waits for the user. A block that fails (a tool that cannot run, a session that stops without its output) runs again while its `max_runs` allows, then fails, and the blocks only it leads to are skipped; the rest goes on. A loop ends when its block has run `max_runs` times.
"#
    )
}

/// Writes the skill for this version; what could not be written comes back for the user.
pub fn write(home: &Path) -> Vec<String> {
    ui_skill::write_named(&folders(home), &text(), NAME, "kindric's workflows")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kindric_core::workflow::{Run, Workflow};

    #[test]
    fn the_example_of_the_skill_is_a_workflow_kindric_accepts() {
        let text = text();
        assert!(text.starts_with(&format!("---\nname: {NAME}\ndescription: ")));
        let start = text.find("```json\n").unwrap() + "```json\n".len();
        let end = start + text[start..].find("```").unwrap();
        let workflow: Workflow = serde_json::from_str(&text[start..end]).unwrap();
        assert!(Run::new(workflow, "118").is_ok(), "the skill shows a workflow that runs");
        assert!(text.contains("`{{input}}`") && text.contains("$KINDRIC_TESTS_OUTPUT"));
    }

    #[test]
    fn the_skill_is_written_where_agents_look_and_not_over_a_folder_of_someone_else() {
        let home = std::env::temp_dir().join(format!("kindric-workflow-skill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let [claude, agents] = folders(&home);
        std::fs::create_dir_all(&agents).unwrap();
        let problems = write(&home);
        assert_eq!(std::fs::read_to_string(claude.join("SKILL.md")).unwrap(), text());
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("agents there do not learn about kindric's workflows"), "{problems:?}");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
