# Messages between sessions

kindric's MCP server lets sessions leave each other short messages, across accounts, and keep the files they made. To set it up, see [Get started](../README.md#get-started).

## The tools

The server gives every session twelve tools:

| Tool | Effect |
| --- | --- |
| `list_sessions` | List the sessions of all accounts: title, account, state, id, directory |
| `send_message` | Leave a message for another session, by title or id. `wake` asks it to act now |
| `read_messages` | Return the unread messages of this session, once |
| `keep_artifact` | Keep a file it made, for you (`for=user`) or for later sessions of the project (`for=claude`), in a group if asked |
| `list_artifacts` | List the files kept for this project, with their paths |
| `search` | Search the MCP servers of the official MCP Registry and the plugins of the marketplace, and say which ones kindric can add. Adds nothing. Claude Code does not ask before it runs |
| `list_workflows`, `read_workflow` | List the workflows and read one as JSON |
| `write_workflow` | Save a workflow, new or changed. kindric checks it first: if it cannot run, nothing is saved and every problem comes back, one sentence each, for the session to mend. Never runs it: only you do, or the schedule you give it |
| `workflow_parts` | The accounts, agents and tools a workflow can use |
| `give_output` | Only for the session of an agent block of a workflow: give the block's output with the ticket its task gives, checked against the fields the block declares. Any other call is refused. Claude Code does not ask before it runs |
| `add` | Ask to add a server or a plugin found with `search`. kindric opens its own window where you pick where it goes and have it reviewed, or refuse; the call returns once it is added or refused. See [A session asks to add](desktop.md#a-session-asks-to-add) |

Sessions of Claude Code get them, and so do sessions of [Codex](desktop.md#codex-accounts) and [OpenCode](desktop.md#opencode-accounts) accounts: kindric-accounts gives the account the server itself.

## How a session learns of a message

A session reads its messages only when it calls `read_messages`. kindric does not type anything into it, but the sessions kindric-accounts starts get hooks that tell them:

- Before each prompt and after each tool, `kindric unread` tells the session, once per new message, that a message is waiting and who sent it.
- A message sent with `wake` also wakes a session at rest: after each turn, and each time the session starts, `kindric wait-message` waits in the background for such a message. A session at rest for more than a day is not woken until its next turn.

A Codex session gets the first hook, not the second: a message sent with `wake` reaches it at its next prompt or tool. An OpenCode session has no hooks: the server gives it the notice as a prompt, queued after the turn it runs, as soon as a message is sent. A session at rest wakes up to read it, with or without `wake`.

Details are in [Messages of kindric](../crates/accounts/README.md#messages-of-kindric), in the README of kindric-accounts. Sessions started some other way, or before kindric was installed, only see a message when they call `read_messages`.

## Information or request

Without `wake`, a message is information. The tools tell Claude to treat it as such, and to ask you before acting on a request it contains. In testing, a session that received "please create this file" did not create it and asked the user first.

With `wake`, the other session must act now: it wakes up and does what the message asks without waiting for you. The tools tell Claude to keep `wake` for that case, and never for answers, acknowledgements or information. Sending a message still asks for your permission, as any tool does; a woken session may read it without asking. A Codex session uses the tools of kindric without asking: otherwise every message would stop it on a permission prompt.

## Artifacts

`keep_artifact` copies the file into kindric's data folder, in `artifacts/<project>/user/` or `artifacts/<project>/claude/`, under its own name. A file of the same name already there gets a number (`name-2.png`). The desktop app shows those kept for you in its [artifacts window](desktop.md#artifacts), and the control center counts the new ones.

`list_artifacts` gives a later session the files kept for Claude in this project by default, or those kept for you.

At the end of a turn that made pages or images and kept none, kindric-accounts' hook asks the session once to keep those made for you. See [Artifacts, in kindric](../crates/accounts/README.md#artifacts-in-kindric).

## Isolated accounts

An isolated account, that is a member of a closed group of kindric-accounts (a work account for example, see [Groups](../crates/accounts/README.md#groups)), stays out of messages:

- its sessions never appear in `list_sessions`
- they cannot receive messages
- the MCP server gives them only `keep_artifact`, `give_output` and `list_artifacts` (no `search` nor `add`), for their group's own artifacts (`closed-artifacts/<group>/` in kindric's data), and copies no file from a folder the account may not read
- it also gives them the workflow tools, held to their group's workflows: those where every agent block names an account of the group and no block works in a folder the account may not read. They see and write no other workflow, cannot take the name of one, and `workflow_parts` lists their group's accounts alone, with the agents of the projects they may read

They can still be shown in a pane. Putting `default` in a closed group does the same for plain `~/.claude`.

## In the desktop app

`Ctrl+Shift+M` shows the messages the session of the active pane received and sent, oldest first, read or not. A click on the message count of a chip does the same for that session.

This view only reads: nothing is marked read, so the session still gets its messages from `read_messages`.

A paused session counts on its chip, in `Ctrl+P` and on its tab only the messages it received in the last day. Older ones, which it would never read, no longer bring it to the top. They are not removed: `Ctrl+Shift+M` shows them, and the session reads them once it starts again. A session that works or waits for you counts every message.

## Storage

Each message is one JSON file in `mailbox/<session id>/`, inside kindric's data folder: `~/.local/share/kindric/` on Linux and macOS (`$XDG_DATA_HOME/kindric/` if set), `%APPDATA%\kindric\` on Windows. The directories are readable only by you. A message that has been read moves to `read/`.
