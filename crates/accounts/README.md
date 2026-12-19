# kindric-accounts

<img src="assets/header.svg" alt="kindric-accounts: several claude code accounts side by side, one shared setup. no logout, no login." width="100%">

kindric-accounts lives in the [kindric](https://github.com/LouisStani/kindric) repository, in `crates/accounts`. Its binaries are attached to that repository's releases.

Run several Claude Code accounts side by side, each in its own terminal, with a single shared setup.

No more `/logout` and `/login` every time you switch between your personal and work accounts. Pick an account and Claude starts. Your `CLAUDE.md`, skills, agents, plugins and settings come with it.

## Why

Claude Code keeps one login per configuration directory. Switching accounts means logging out and back in, and you cannot keep two accounts open at once.

kindric-accounts gives each account its own directory and links the shared parts back to `~/.claude`. You configure Claude once and every account uses that configuration.

- Keep two accounts open at the same time, in two terminals.
- Share one `CLAUDE.md` and one set of skills, agents, commands, plugins and themes across all accounts.
- Create a shared directory later and existing accounts pick it up on their next launch.
- An account can also take its model from an Anthropic API key, OpenRouter, a local Ollama or any gateway that speaks Anthropic's API. See [Accounts without a Claude login](#accounts-without-a-claude-login).
- An account can run OpenAI's Codex instead of Claude Code. See [Codex accounts](#codex-accounts).
- An account can run OpenCode instead of Claude Code. See [OpenCode accounts](#opencode-accounts).
- kindric-accounts never reads, copies or sends your Claude, Codex or OpenCode credentials. The key of an API or gateway account stays in that account's directory and only goes to Claude Code. It makes no network requests: it only talks to the local daemon of a Codex account.
- One self-contained binary for Linux, macOS and Windows. Nothing else to install.

## Installation

You need [Claude Code](https://docs.anthropic.com/en/docs/claude-code) on your `PATH`.

**Linux and macOS.** Download the binary for your system from the latest release:

```sh
# x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu, x86_64-apple-darwin or aarch64-apple-darwin
target=x86_64-unknown-linux-gnu
curl -fLo "$HOME/.local/bin/kindric-accounts" --create-dirs \
  "https://github.com/LouisStani/kindric/releases/latest/download/kindric-accounts-$target"
chmod +x "$HOME/.local/bin/kindric-accounts"
kindric-accounts --version
```

Make sure `~/.local/bin` is on your `PATH`. Run the same commands again to update.

**Windows** (PowerShell):

```powershell
$dir = "$env:LOCALAPPDATA\Programs\kindric-accounts"
New-Item -ItemType Directory -Force $dir | Out-Null
Invoke-WebRequest -OutFile "$dir\kindric-accounts.exe" `
  https://github.com/LouisStani/kindric/releases/latest/download/kindric-accounts-x86_64-pc-windows-msvc.exe
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
[Environment]::SetEnvironmentVariable('Path', "$userPath;$dir", 'User')
```

Open a new terminal, then run `kindric-accounts --version`. Windows support is new: it passes the automated tests but has not been used day to day yet. Please report any problem.

**From source**, with Rust installed:

```sh
cargo install --locked --git https://github.com/LouisStani/kindric kindric-accounts
```

**Upgrading from claude-accounts.** kindric-accounts is claude-accounts under a new name, and its folders are now called `kindric-accounts` too. Move them once, and your accounts keep their logins:

1. Close every Claude Code session started by claude-accounts, background sessions included.
2. Remove the old command (`cargo uninstall claude-accounts`, or the 1.x Bash script), then install this one. Bash, `jq` and `gum` are no longer needed.
3. Move the folders. On Linux and macOS (use your `XDG_CONFIG_HOME` and `XDG_DATA_HOME` if you set them):

   ```sh
   mv ~/.config/claude-accounts ~/.config/kindric-accounts
   mv ~/.local/share/claude-accounts ~/.local/share/kindric-accounts
   ```

   On Windows, in PowerShell:

   ```powershell
   Rename-Item "$env:APPDATA\claude-accounts" kindric-accounts
   ```

4. Plugins installed from an account session are recorded with the old path. Fix it on Linux and macOS with:

   ```sh
   sed -i.bak 's|/claude-accounts/|/kindric-accounts/|g' ~/.claude/plugins/installed_plugins.json ~/.claude/plugins/known_marketplaces.json
   ```

   On Windows, replace `claude-accounts` with `kindric-accounts` in the paths of these two files.

## Quick start

```sh
kindric-accounts add personal
kindric-accounts add work

kindric-accounts run personal   # first launch: run /login inside Claude
```

Each later launch reuses the account you logged in with. Open a second terminal and run the other account at the same time:

```sh
kindric-accounts run work
```

Or just run `kindric-accounts` to open the menu. It shows whether each account is logged in, its plan and how many Claude sessions are open on it. Type to filter, use the arrow keys and Enter to launch, add or remove an account. Escape cancels.

## Commands

| Command | Effect |
| --- | --- |
| `kindric-accounts` | Opens the menu and starts Claude in the current terminal. |
| `kindric-accounts add <name>` | Creates an account and its private directory. The name has 1 to 32 characters among a-z 0-9 _ -, and does not start with a dash. |
| `kindric-accounts add <name> --provider <provider> [--url <address>] [--model <name>]` | Creates an account whose model comes from an API key or a gateway. See [Accounts without a Claude login](#accounts-without-a-claude-login). |
| `kindric-accounts add <name> --agent codex` | Creates an account that runs Codex instead of Claude Code. See [Codex accounts](#codex-accounts). |
| `kindric-accounts add <name> --agent opencode` | Creates an account that runs OpenCode, with a port of its own. See [OpenCode accounts](#opencode-accounts). |
| `kindric-accounts token <name>` | Keeps the key of such an account, read from standard input (hidden on a terminal). |
| `kindric-accounts list [--json]` | Prints account names, one per line. |
| `kindric-accounts status [--json]` | Shows whether each account is logged in, its plan (`pro`, `max`…) and its active sessions. |
| `kindric-accounts remove <name> [--delete-dir \| --keep-dir]` | Removes an account from the list. Its directory is deleted only after you confirm, or as the option says. |
| `kindric-accounts run <name> [args]` | Starts Claude with this account, or Codex, or OpenCode, on an account of those. Extra arguments go to `claude` (or `codex`, `opencode`), for example `--resume`. |
| `kindric-accounts groups [--json]` | Lists the groups of accounts and their members. See [Groups](#groups). |
| `kindric-accounts group create <group> [--closed]` | Creates an empty group. The members of a closed group can be in no other group. |
| `kindric-accounts group delete <group>` | Deletes a group without members. `all` is never deleted. |
| `kindric-accounts group add <group> <account>` | Puts an account, or `default`, in a group. |
| `kindric-accounts group remove <group> <account>` | Takes an account out of a group. |
| `kindric-accounts group close <group>` | Closes a group: its members are kept apart from the other accounts. Refused while one of them is in another group. |
| `kindric-accounts group open <group>` | Opens a closed group again. |
| `kindric-accounts statusline` | The status line of the sessions it starts. Claude Code runs it; it notes how much of its limits the account used, then shows your own status line. See [Usage of the limits](#usage-of-the-limits). |
| `kindric-accounts sandbox-hook` | Keeps a session of a sandboxed project in it. Claude Code runs it; see [Sandbox of a project](#sandbox-of-a-project). |
| `kindric-accounts sandbox-shell` | Runs a shell command of an OpenCode session in the sandbox of its project. The plugin kindric gives OpenCode runs it; see [Sandbox of a project](#sandbox-of-a-project). |
| `kindric-accounts mcp-token <server> [--project <zone>]` | The header with the token of an MCP server kindric signed in to. Claude Code runs it; see [Projects](#projects). |
| `kindric-accounts --version` | Prints the installed version. |

Names use 1 to 32 characters among `a-z`, `0-9`, `_` and `-`, and do not start with `-`. `default` is reserved: kindric uses it for Claude Code's own configuration, `~/.claude`.

`add`, `list`, `remove` and `run` work without the menu, so you can use them in scripts and aliases:

```sh
alias cw='kindric-accounts run work'
```

## Scripting

Other programs can drive kindric-accounts through the commands below. Their output stays stable across all 4.x versions: new fields may be added, existing ones are not renamed or removed. 3.0.0 removed `isolate`, `unisolate` and `isolated`: see [Groups](#groups). 4.0.0 removed `dir` from `groups --json`: a group has no folder any more.

[kindric](https://github.com/LouisStani/kindric) uses them to show the Claude sessions of all your accounts side by side in one window, and to let them send each other messages.

| Command | Output |
| --- | --- |
| `list` | Account names only, one per line. Nothing on stdout when there are no accounts. |
| `list --json` | `["personal","work"]`, or `[]` |
| `status --json` | An array of accounts, see below. `[]` when there are no accounts. |
| `remove <name> --delete-dir` | Removes the account and deletes its directory, without asking. |
| `remove <name> --keep-dir` | Removes the account and keeps its directory, without asking. |
| `run <name> [args]` | Replaces itself with `claude` running on this account. |
| `groups --json` | `[{"name":"all","closed":false,"members":["default","personal"]},{"name":"work","closed":true,"members":["work"]}]` |
| `token <name> --print` | The key of a provider account, for Claude Code's `apiKeyHelper`. `no-key` for Ollama without a key. Exit code 1 when a needed key is missing. |
| `mcp-token <server> [--project <zone>]` | `{"Authorization":"Bearer <token>"}`, for Claude Code's `headersHelper`: the sign-in to the server kindric added to the project, or to all sessions without `--project`, renewed first when it is about to end. Exit code 1 when kindric has no sign-in to it, or the keychain refuses. |
| `--version` | `kindric-accounts 4.1.1` |

```json
[
  {"name": "personal", "state": "logged-in", "sessions": 1, "plan": "pro", "dir": "/home/me/.local/share/kindric-accounts/personal", "isolated": false, "login_expires": "2026-11-13T15:45:31.701Z", "provider": "claude", "model": null, "agent": "claude-code"},
  {"name": "work", "state": "logged-out", "sessions": 0, "plan": null, "dir": "/home/me/.local/share/kindric-accounts/work", "isolated": true, "login_expires": null, "provider": "claude", "model": null, "agent": "claude-code"},
  {"name": "router", "state": "logged-in", "sessions": 0, "plan": null, "dir": "/home/me/.local/share/kindric-accounts/router", "isolated": false, "login_expires": null, "provider": "openrouter", "model": "qwen/qwen3-coder", "agent": "claude-code"},
  {"name": "cx", "state": "logged-in", "sessions": 2, "plan": null, "dir": "/home/me/.local/share/kindric-accounts/cx", "isolated": false, "login_expires": null, "provider": "openai", "model": null, "agent": "codex"}
]
```

- `state` is `logged-in`, `logged-out` or `unknown` (Claude Code did not answer).
- `sessions` is the number of running Claude sessions on the account; for a Codex account, the sessions loaded in its daemon (always `0` on Windows for now); for an OpenCode account, those running a turn in its service (`0` while it is stopped).
- `plan` is the subscription type reported by Claude Code, or `null`.
- `dir` is the account's `CLAUDE_CONFIG_DIR`, the `CODEX_HOME` of a Codex account, or the folder that holds the XDG directories of an OpenCode account.
- `isolated` is `true` for a member of a closed group (since 1.2.0; an isolated account before 3.0.0).
- `login_expires` is when the login must be renewed, in ISO UTC as Claude Code gives it, or `null` (since 2.1.0).
- `provider` is where the model comes from: `claude` for a Claude login, else `api`, `openrouter`, `ollama` or `gateway` (since 2.2.0), `openai` for a Codex account (since 2.3.0) and `opencode` for an OpenCode account (since 2.4.0). For `api`, `openrouter`, `ollama` and `gateway`, `state` is `logged-in` once the account has the key it needs.
- `model` is the model of a provider account, as the provider names it, or `null` (since 2.2.0).
- `agent` is the program the account runs: `claude-code`, `codex` (since 2.3.0) or `opencode` (since 2.4.0).

On error, the exit code is not 0 and stderr explains why: one line starting with `kindric-accounts:`, or the usage text for an unknown command or option. `jq` is not needed.

## How it works

Each account gets its own `CLAUDE_CONFIG_DIR`.

| Data | Where it lives |
| --- | --- |
| Credentials, sessions, history, project memory | Private to each account |
| Provider, address and model of an API or gateway account | `kindric-provider.json` in the account's directory |
| Key of an API or gateway account | `kindric-token` in the account's directory, `600` on Linux and macOS |
| `CLAUDE.md`, `skills/`, `agents/`, `commands/`, `plugins/`, `themes/` | Symbolic links to `~/.claude` (see Windows below) |
| `settings.json` | Read from `~/.claude/settings.json`, copied at launch to `~/.local/share/kindric-accounts/.shared-settings/<name>.json` with the status line of kindric-accounts, and passed with `--settings`. Your file is never written. |
| Groups of accounts | `~/.config/kindric-accounts/groups.json` (since 3.0.0), see [Groups](#groups) |
| Messages server of each session | `~/.local/share/kindric-accounts/.shared-mcp/<name>.json`, see [kindric's messages server](#kindrics-messages-server) |
| MCP servers of the other accounts | Merged at launch and passed with `--mcp-config` |
| Read rules of an isolated account | Added to the same `.shared-settings/<name>.json` |
| Usage of the limits | `~/.local/share/kindric-accounts/.usage/<name>.json`, written by `kindric-accounts statusline` |
| History of the usage of the limits | `~/.local/share/kindric-accounts/.usage/history/<name>.jsonl`, written by `kindric-accounts statusline` |
| How a login is billed | `~/.local/share/kindric-accounts/.usage/billing/<name>.json`, written by `kindric-accounts statusline` (since 2.5.0) |
| Cost of the sessions paid by use | `~/.local/share/kindric-accounts/.usage/cost/<name>.jsonl`, written by `kindric-accounts statusline` (since 2.5.0) |
| Context used by each session | `~/.local/share/kindric-accounts/.usage/context/<name>/<session id>.json`, written by `kindric-accounts statusline` |
| Unread messages of kindric | Hooks added to the same `.shared-settings/<name>.json`, see below |
| The user away, in kindric | Hooks added to the same `.shared-settings/<name>.json`, see below |
| The overview and the artifacts of kindric | Hooks added to the same `.shared-settings/<name>.json`, see below |
| The memory of kindric | `CLAUDE.md` and `AGENTS.md` written in the project, the rest passed with `--append-system-prompt-file` and `--plugin-dir`, see [Memory of kindric](#memory-of-kindric) |
| Sandbox of a project | On while `~/.config/kindric-accounts/projects/<zone>/sandbox` exists; the settings with the sandbox are in `.shared-settings/sandbox/<name>/<zone>.json`, see [Sandbox of a project](#sandbox-of-a-project) |
| Claude Code theme of the sessions kindric starts | A copy of that file with `"theme": "custom:<theme>"`, `.shared-settings/<name>.<theme>.json`; `run` never writes it |

Links are checked on every launch. On Linux and macOS, account directories use `700` permissions and the account list uses `600`.

On Windows, a symbolic link needs developer mode. Without it, folders are shared through junctions and `CLAUDE.md` is copied, then refreshed from `~/.claude` at each launch. If you edit that copy inside an account, it is no longer refreshed and kindric-accounts warns you: copy your changes to `~/.claude/CLAUDE.md`. Accounts live in `%APPDATA%\kindric-accounts`.

## Accounts without a Claude login

An account can take its model from somewhere else than a Claude subscription. Claude Code still runs, unmodified, with all its features and kindric's. Only where its requests go and which key they carry change.

```sh
kindric-accounts add router --provider openrouter --model qwen/qwen3-coder
kindric-accounts token router          # paste the OpenRouter key, then Enter
kindric-accounts run router

kindric-accounts add local --provider ollama --model qwen3.5:9b
kindric-accounts run local             # Ollama needs no key
```

| Provider | Address used when `--url` is not given | Model | Key |
| --- | --- | --- | --- |
| `api` | Anthropic's API | optional | an Anthropic API key |
| `openrouter` | `https://openrouter.ai/api` | required | an OpenRouter key |
| `ollama` | `http://localhost:11434` | required | none |
| `gateway` | none: `--url` is required | required | the gateway's key |

An API key from the Claude Console can also be used without `--provider`: create a plain account and choose "Anthropic Console account" in `/login`. Claude Code then keeps the key itself.

How it works:

- At each launch, kindric-accounts writes `.shared-settings/provider/<name>.json`: the settings the session would get, plus `ANTHROPIC_BASE_URL`, the model in `ANTHROPIC_MODEL` and the variables of the other model slots (`ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL`, `CLAUDE_CODE_SUBAGENT_MODEL`), and `apiKeyHelper`. A base address or key helper of your own `settings.json` is replaced for this account. If this file cannot be written, the session does not start, rather than go to Anthropic.
- The key never goes into a settings file nor into the environment. Claude Code runs `kindric-accounts token <name> --print` when it needs it.
- `run` refuses to open a conversation on an account that still needs its key, and says the command to give it.
- These accounts have no five-hour or weekly limits: the status line notes the context used, not limits.

Limits:

- Anthropic documents gateways for Claude Code, but Claude Code is built for Claude models: running it with other models is not supported by Anthropic ([claude-code#5577](https://github.com/anthropics/claude-code/issues/5577)). Tools, long contexts and some features may work less well.
- Claude Code turns Remote Control off when `ANTHROPIC_BASE_URL` is not an Anthropic host. Background sessions, which kindric uses, keep working.
- A local model gets Claude Code's whole system prompt, tens of thousands of tokens: give Ollama a model and a context large enough, and expect the first answer to take time.

## Codex accounts

An account can run [Codex](https://github.com/openai/codex), OpenAI's coding agent, instead of Claude Code. `codex` must be in your `PATH`.

```sh
kindric-accounts add cx --agent codex
kindric-accounts run cx login          # sign in with ChatGPT, in the browser
kindric-accounts run cx                # start Codex on this account
```

How it works:

- The account's directory is its `CODEX_HOME`: Codex keeps its login, sessions and `config.toml` there. `kindric-agent.json` in it says the account runs Codex.
- `AGENTS.md` and `prompts/` are linked to `~/.codex`, like the shared parts of a Claude account. `~/.codex` is never written, and it is not an account of its own.
- `skills/` is a folder of links, made again before each session (since 3.0.0): one per skill of `~/.codex/skills`. A file or folder you put there yourself is kept, and so is the `.system` folder Codex writes. The links to the skills of groups (3.x) are taken out. Before 3.0.0, `skills/` was a link to `~/.codex/skills`: it gives way to the folder.
- The MCP servers of groups that 3.x declared through Codex, `mcp_servers.<group>-<server>`, are taken out before the next session (since 4.0.0).
- `run` starts `codex` with `CODEX_HOME` set to the account's directory, without `OPENAI_API_KEY` and `CODEX_API_KEY`, and without the variables of a Claude Code or Codex session (`CLAUDE_CODE_*`, `CLAUDE_CONFIG_DIR`, `CLAUDE_JOB_DIR`, `CODEX_THREAD_ID`): the daemon keeps the environment it starts with and hands it to every command of every session. To use an OpenAI key instead of ChatGPT: `printenv OPENAI_API_KEY | kindric-accounts run cx login --with-api-key`. Codex keeps that key itself.
- Before a session, kindric-accounts declares kindric's MCP server in the account through Codex (`config/batchWrite`, never by writing `config.toml`): `mcp_servers.kindric` runs `kindric mcp --account <name>`, with `XDG_CONFIG_HOME` and `XDG_DATA_HOME` passed on and its tools allowed without asking. Only when the `kindric` in `PATH` can run it. `.kindric-mcp` in the account's directory remembers what was declared, so that Codex is asked again only when it changes.
- Before a session, kindric-accounts also adds kindric's overview folder (`overview` next to kindric's data) to the account's `sandbox_workspace_write.writable_roots`, through Codex, after the folders already there: `kindric ask` writes its question there from Codex's sandbox. `.kindric-overview` in the account's directory remembers it.
- `status` asks `codex login status` whether the account is signed in. Its sessions are those loaded in the account's Codex daemon, asked over its socket, `<CODEX_HOME>/app-server-control/app-server-control.sock`.
- [kindric](../../docs/desktop.md#codex-accounts) lists, opens, starts and stops the sessions of a Codex account through the same daemon.

Limits:

- A Unix socket path cannot be longer than 103 bytes on every system, so `add` refuses a name that would make it longer. Take a shorter name.
- On Windows, the sessions of a Codex account are not counted yet.
- `--provider` and `token` do not apply to a Codex account yet.

## OpenCode accounts

An account can run [OpenCode](https://opencode.ai) instead of Claude Code (since 2.4.0). `opencode` must be in your `PATH`. Not on Windows yet.

```sh
kindric-accounts add oc --agent opencode
kindric-accounts run oc auth login     # pick a provider and sign in
kindric-accounts run oc                # start OpenCode on this account
```

How it works:

- OpenCode keeps everything under the four XDG base directories. The account's directory holds `config/`, `data/`, `state/` and `cache/`, and `run` starts `opencode` with `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME` pointing at them. `HOME` stays yours. `kindric-agent.json` says the account runs OpenCode.
- The commands of its sessions would inherit those variables too, and git would no longer read `~/.config/git/config`. So `add` writes `kindric-shell` in the account's directory and names it as the shell in `config/opencode/opencode.json`: OpenCode runs each command with `kindric-shell -c <command>`, which gives the command your own XDG directories back, then runs your `$SHELL`. The same file declares kindric's MCP server, `mcp.kindric`, started through `kindric-shell` as `kindric mcp --account <name>`, when the `kindric` in `PATH` can run it and the account is not isolated. `opencode.json` is written again only while it holds nothing but what kindric-accounts writes; once you change it, `run` leaves it alone and warns when it names another shell or lacks the server, with the block to add.
- When the `opencode` in your `PATH` is a [mise](https://mise.jdx.dev) shim, mise keeps your own folders: `run` sets `MISE_CONFIG_DIR`, `MISE_DATA_DIR`, `MISE_STATE_DIR` and `MISE_CACHE_DIR` from your XDG directories (else their defaults under `HOME`), unless you set them yourself. With the account's folders, mise would not find the configurations you trusted and would refuse to start.
- `AGENTS.md`, `agents/`, `agent/`, `commands/` and `command/` are linked to your own OpenCode configuration (`$XDG_CONFIG_HOME/opencode`, else `~/.config/opencode`), like the shared parts of a Claude account. That folder is never written.
- The links to the skills of groups that 3.x made in `config/opencode/skills/` of the account, and the MCP servers of groups it wrote in `opencode.json`, are taken out before the next session (since 4.0.0).
- OpenCode keeps the sessions of an account in a background service on 127.0.0.1, and every service takes the port 49374 unless told otherwise. `add` gives each OpenCode account the first free port from 49375, with `opencode service set port`, so that two accounts and your own OpenCode run at the same time.
- `run` starts `opencode` without `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` and `OPENCODE_API_KEY`, and without the variables of a Claude Code or Codex session (`CLAUDE_CODE_*`, `CLAUDE_CONFIG_DIR`, `CLAUDE_JOB_DIR`, `CODEX_HOME`, `CODEX_THREAD_ID`): the service keeps the environment it starts with and hands it to every command of every session. OpenCode keeps its keys itself.
- `status` asks only while the account's service runs, since asking would start it: `opencode auth list` for the login, the running sessions from its API. While the service is stopped, the state is `unknown` and `sessions` is `0`.

Limits:

- kindric lists, opens and starts the sessions of an OpenCode account through its service, which kindric itself asks: kindric-accounts makes no request to it.
- `--provider` and `token` do not apply to an OpenCode account: OpenCode keeps its own providers.

## kindric's messages server

Accounts share no MCP servers with each other (since 4.0.0). An MCP server you add with `claude mcp add -s user` in an account stays in that account.

The sessions of an account still get kindric's messages server, without adding it anywhere. At each launch, kindric-accounts writes `~/.local/share/kindric-accounts/.shared-mcp/<name>.json` with the server `kindric`, run as `kindric mcp` with a `timeout` of a day for each call (its `add` and `edit_page` wait for you), and passes it with `--mcp-config`. It never writes to Claude Code's files.

- Only when the `kindric` in `PATH` can run the server. Without kindric, nothing is passed.
- An account that declares a server named `kindric` itself, at any scope, keeps its own.
- A member of a closed group gets the server too, with the same tools, kept to its group: its messages, its artifacts and its workflow runs stay among the accounts of the group. Without kindric, it gets an empty file.

Before 4.0.0, the user-scope servers of every account went to the accounts that shared a group with it, and kindric's server reached them that way. A `kindric` you added in an account before 4.0.0 still works, in that account only.

## Usage of the limits

Claude Code tells how much of its limits an account used, over five hours and over the week, only to the command of its status line. So the sessions kindric-accounts starts get `kindric-accounts statusline` as their status line. It notes the two figures in `~/.local/share/kindric-accounts/.usage/<name>.json`, then runs the status line of your `~/.claude/settings.json` with the same input and shows what it prints. You see the same status line as before.

- Only sessions started by kindric-accounts, or by kindric, note figures. A `claude` started some other way does not.
- An account billed by API key has no limits: it notes none.
- It also keeps a history in `~/.local/share/kindric-accounts/.usage/history/<name>.jsonl`: one line per note, with the same fields as `<name>.json`. A line is added when a figure or a reset time changes, or when the last line is 10 minutes old. Lines older than 60 days are removed about once a day. kindric uses it for its statistics.
- It also notes how full the context window of each session is, once the session has answered: `~/.local/share/kindric-accounts/.usage/context/<name>/<session id>.json`, with `used_percentage` and `updated_at`. A file untouched for 7 days is removed when the account writes a new one.
- For an account billed by use, it notes what each session cost (since 2.5.0). That is an account of the provider `api`, or one logged in with an Anthropic Console key in `/login`. The file is `~/.local/share/kindric-accounts/.usage/cost/<name>.jsonl`: one line each time the cost grew, with `session_id`, `total_usd` (the session's cost since it started, which goes on when it is resumed, as Claude Code gives it) and `updated_at`. Lines older than 60 days are removed about once a day, except the last one of a session that has some after. Not for the other providers: Claude Code gives the models it does not know the price of another. To tell a Console key from a subscription, it asks `claude auth status --json`, only when a session costs something without giving limits, and keeps the answer 10 minutes in `.usage/billing/<name>.json`. The credentials are not read.
- If kindric-accounts cannot be found in `PATH` at launch, sessions start with your settings as before, without figures.

## Messages of kindric

When `kindric` is installed, sessions can send each other messages through its MCP server. A session only reads them when it calls `read_messages`, so kindric-accounts adds a hook to the sessions it starts: before each prompt and after each tool, `kindric unread` tells the session, once per new message, that a message is waiting and who sent it. The message itself stays to be read with the tool.

- The hook comes after your own hooks for these events; your `settings.json` is never written.
- An isolated account gets them too: its messages are those of its group.
- It is added only when the `kindric` in `PATH` knows `unread`. An older one is left out.
- A session waiting for you sees the notice with your next prompt, unless the message asks it to act now (below).

A message sent with `wake` asks the other session to act now. kindric-accounts adds a hook for it on Stop and on SessionStart, run in the background (`asyncRewake`, timeout 24 h): after each turn, and each time the session starts or starts again, `kindric wait-message` waits for such a message and exits with code 2, which wakes the session with the notice. A session that has not ended a turn yet waits too. Only the latest wait of a session stays; an older one ends without a word. A session at rest for more than a day wakes no more until its next turn.

- It is added only when the `kindric` in `PATH` knows `wait-message`.
- `claude -p` ends with its answer: no wait starts there, since Claude Code would not exit before it.
- With it, `mcp__kindric__read_messages` is allowed in the same file, after your own rules: a session woken while you are not there can read the message. Sending one still asks.

## Away, in kindric

In kindric, you can say you are away for a while from a session. kindric-accounts adds `kindric away-hook` to the sessions it starts, on three events. Until that time:

- Stop: it refuses the end of a turn and tells the session to keep working without waiting for your approval. That instruction says what it may do alone and what it must not do: no push, merge, deletion, installation or other account.
- PreToolUse, shell commands only: it refuses a command that pushes, merges, deletes, installs or uses another account, and tells the session why, so that it goes on with the rest. Claude Code runs this hook in every permission mode. The command is read word by word, not run in a shell. It looks past `sudo`, `timeout 60`, `nice -n 10`, `xargs` and the like, into `( … )`, `$( … )`, backquotes, `sh -c "…"` and `eval`. Pulling counts as merging; `git reset --hard`, `git stash drop`, `git restore`, `find -exec rm` and `rsync --delete` as deleting; `cargo add`, `npm ci`, `go get` and `python -m pip install` as installing. A command built at run time (a variable that holds `push`, a script file) is not seen.
- PermissionRequest: it answers yes to the questions Claude Code would ask you, and no to those same commands.

A session that has finished runs `kindric away done <session id>` and stops. A session that cannot go on without you runs `kindric away blocked <session id> "<what it needs>"`: what it needs goes to the overview, and Stop lets it end its turns until you answer. Stop also lets a session stop when, relaunched by the hook, it ran no tool: that turn goes to the overview with its last words, and the session is not relaunched in a loop. Stop lets a session end its turn, too, while a command, an agent or a Monitor it started in the background still runs and showed a sign of life (its launch, new output, a Monitor event) in the last 30 minutes: Claude Code wakes the session when it ends. Only a session that `kindric wait-message` waits for (not one of an isolated account), since that hook also wakes it after 30 minutes asleep if the task still runs: a server that keeps logging never ends. Commands are still checked until you are back.

- The hook comes after your own hooks, and does nothing for a session you are not away from: Claude Code decides and asks as usual.
- An isolated account gets this hook too: it reads only kindric's marks of absence, nothing of another account.
- It is added only when the `kindric` in `PATH` knows `away-hook`.
- Claude Code reads the settings when a session starts: only sessions started after kindric is installed have it.

## Overview, in kindric

kindric shows what your sessions are doing on one page, where you answer their questions without opening them. kindric-accounts adds three hooks for it to the sessions it starts:

- PermissionRequest, `kindric permission-hook` (timeout 24 h): each question Claude Code would ask on the screen of a session, whether a tool may run or a question of AskUserQuestion, is also put in the overview. Your answer there is given back to Claude Code. The question stays on the session's screen meanwhile: answer it there and the hook ends without a word.
- SessionStart, `kindric overview-start`: tells the session to ask you with `kindric ask "<question>" "<context>"` rather than AskUserQuestion. That command puts the question in the overview and does not stop the session, which goes on with what does not depend on your answer. The answer comes later as a message from you.
- PreToolUse, `kindric task-check`: the page shows what a session is doing, how far it is and the time left from its task list (Claude Code's TaskCreate and TaskUpdate), which sessions seldom make on their own. Once a turn has run 8 tools with no task made in it and none left to do, the hook refuses the next tool and tells the session to make its list and keep it up to date. Each list costs a few calls to the model: to stop only longer turns, write a number of tools from 1 to 1000 in `~/.config/kindric-accounts/task-check`; a file with anything else counts as absent. A short turn is never stopped; ToolSearch, which loads TaskCreate, the Task tools and the tools of a subagent always pass.
- Stop, `kindric question-check`: a session often asks in its reply instead. At the end of each turn of a background session, Claude Code writes in `jobs/<id>/timeline.jsonl` whether the turn waits for you (`blocked`), with a short line that is often the question itself. When it does and the reply ends with a question mark, the hook puts that question in the overview, with the end of the reply, as a `kindric ask`; nothing when the session already waits there for a `kindric ask` of its own or a permission. The question of an earlier reply of the session leaves at each of its stops, replaced by the new one if there is one. These files are not documented: if they change, the hook asks nothing.

- The hooks come after your own hooks, and after the hook of absence: while you are away from a session, that one answers and the overview stays out of it.
- An isolated account gets them too: they put its questions before you and give back your answers, nothing of another account.
- Each is added only when the `kindric` in `PATH` knows it (`permission-hook`, `overview-start`, `question-check`, `task-check`).
- SessionStart, `kindric manage-start`, Claude Code and Codex: tells the session that kindric manages its MCP servers, skills and mods, and that it adds one with the `search` and `add` tools of kindric's MCP server, never `claude mcp add` or the config files. The server says the same in its instructions, which OpenCode passes on to the model.
- Claude Code reads the settings when a session starts: only sessions started after kindric is installed have them.

## Guard, in kindric

The guard keeps git, packages and tools in your hands: the session gives you the command instead of running it. It is off until you make an empty file `guard` in kindric-accounts' configuration folder (`touch ~/.config/kindric-accounts/guard`); remove the file to turn it off. Both apply at once, to the sessions already running too.

kindric-accounts adds `kindric guard-hook` to the sessions it starts, on PreToolUse for `Bash`, `Write`, `Edit`, `MultiEdit` and `NotebookEdit`, and for [your own rules](#your-rules-as-hooks) also on UserPromptSubmit and on Stop. Once on, it refuses before it runs, and tells the session why and what to do instead:

- a command that changes the environment: pacman, yay or paru installing or removing, pip install, `python -m venv`, uv sync, venv or add, a global npm or yarn package, mise use or install, cargo install, rustup install or add, omarchy pkg add. Their reads pass (`pacman -Q`, `pip list`, `npm install` in a project, `cargo add`).
- writing over a decision that exists, `projets/<zone>/decisions/<file>` in the memory: with a tool, or with `>`, `tee`, `sed -i`, `mv` or `cp`. A new decision passes, and so does `>>`.
- git that writes. What reads passes: status, log, diff, show, fetch, `branch` and `tag` that list, `stash list`, `worktree list`, `remote -v`, `config --get`, and a few more. While you are away from a session, git is left to the hook of absence.
- `ollama serve`, `llama-server` and `qwen4-server` started by hand: they start through their systemd unit.

- It reads commands through `sudo`, `env`, `timeout`, `sh -c` and `eval`, as the hook of absence does. It is not a shell: a command built at run time is not seen. The text of a here-document is data, not commands, unless its line names a shell (`bash <<EOF`) or the shell expands a `$(…)` in it.
- An isolated account does not get it: the rules are yours, not those of a closed group.
- It is added only when the `kindric` in `PATH` knows `guard-hook`.
- The agents of a [workflow](../../docs/workflows.md) never write with git, whether the guard is on or not: a node of the workflow does.
- A Codex account gets it too, in its `hooks.json`: Codex gives its shell commands to PreToolUse as `Bash`. Its edits through `apply_patch` are not seen.

### Your rules as hooks

A rule you ask a session for is kept as a hook, not as a line of text it may forget. It goes in `regles-hooks.toml`, in the memory's `global/` folder for every project, or in a zone (`projets/<zone>/`) for the sessions in its folders. These rules apply whether the guard is on or not.

```toml
[[rule]]
id = "no-push"
on = "command"                 # "command", "write", "proposed" or "prompt"
pattern = '^git push\b'        # a regular expression, case ignored
message = "Do not push: give the user the command."
triggers = ["git push origin main", "cd app && git push"]
ignores = ["git status"]

[[rule]]
id = "say-what-you-understood"
on = "prompt"
pattern = '\S'
max_words = 12                 # only short messages
unless = '^(yes|go|ok)\b'      # and not these
message = "If a word can mean two things, say in one line what you understood before acting."
triggers = ["add coderabbit to kindric"]
ignores = ["go"]

[[rule]]
id = "back-to-main"
on = "proposed"
pattern = '\bgit switch -c\b'
unless = '\bgit switch main\b'
message = "A command that makes a branch ends with `git switch main`."
triggers = ["git switch -c fix && git commit -am Fix"]
ignores = ["git switch -c fix && git commit -am Fix && git switch main"]
```

- `command` refuses a shell command when one of its simple commands matches, read as its words through `sudo`, `env`, `sh -c` and `eval`. `write` refuses a file written, by its full path with `/` between folders on every system, with a tool or with `>`, `tee`, `sed -i`, `mv` or `cp`. `prompt` adds the message to what the session reads with your message.
- `proposed` reads each code block of the reply that ends a turn, whole. When one matches, the session is told to correct it, once per turn: you see a second, short reply. Text outside code blocks is not read.
- `proposed` needs a session started after kindric is updated: Claude Code reads its hooks when a session starts.
- `triggers` must set the rule off and `ignores` must not. `kindric rule check [<folder>]` runs every example of the rules a session in that folder gets (the current folder by default) and exits 1 when one fails or a file cannot be read. A rule with no example in `triggers` fails.
- When your message may ask for a new rule (« nouvelle règle », « retiens », « désormais », "new rule", "from now on"…), the session is told to write it in the file of the deepest zone that holds its folder (or `global/`'s), with its examples, and to run `kindric rule check` until it passes. What a program cannot check, such as how to answer, can only be a `prompt` reminder: the session tells you so.
- A file that cannot be read holds no rule for the hook; `kindric rule check` says why.

## Artifacts, in kindric

kindric keeps the files a session made for you (a page, an image, a PDF) when the session calls `keep_artifact`. kindric-accounts adds `kindric artifact-check` to the sessions it starts, on Stop. When a turn made such files and kept none of them for you, the hook refuses the end of the turn once, with their names: the session keeps those made for you, or says that they only checked its own work, and stops.

- A file counts when the session wrote it with Write, or when a shell command names it as its output (`-o`, `--output=`, `--screenshot=`, `>`), with one of the extensions `.html`, `.svg`, `.png`, `.jpg`, `.gif`, `.webp`, `.pdf`, `.mp4` and a few more. A path the shell still has to expand (`$OUT/a.png`) and a file a script writes on its own are not seen.
- It asks once per turn: at the second stop, Claude Code says the hook refused already (`stop_hook_active`), and the hook lets it stop.
- The hook comes after your own Stop hooks and kindric's others.
- An isolated account gets it too.
- It is added only when the `kindric` in `PATH` knows `artifact-check`.
- Claude Code reads the settings when a session starts: only sessions started after kindric is installed have it.

## Memory of kindric

`~/.kindric/memory` (or the folder named by `KINDRIC_MEMORY_DIR`) holds what sessions remember from one to the next. kindric-accounts reads it when it starts a conversation. Without that folder, nothing changes.

| Folder | What it holds |
| --- | --- |
| `global/` | Rules for every session |
| `setup/` | Notes about this machine, for every session |
| `perso/` | Personal notes, never given at startup |
| `skills/<name>/SKILL.md` | Skills a project can ask for |
| `projets/<zone>/` | One zone per project: `claude.md`, `INDEX.md`, `skills.md`, and the folders `status/`, `decisions/`, `lessons/`, `knowledge/` |

A zone names its folders in the header of its `claude.md`, for example `directory: ~/Dev/api, ~/Dev/api-docs`. A session started in one of them, or below, belongs to that zone; the deepest folder wins. It then receives:

- the files of `global/` and `setup/`, then the rules of its mode if it has one (below), then the `INDEX.md` of the zone, as startup text, followed by a line on keeping files with `keep_artifact`
- the skills listed in `skills.md`, one name per line, as `memory:<name>`
- `CLAUDE.md` and `AGENTS.md`, written in the zone's folder from its `claude.md`, so that the project still works without kindric

Each file is written only for an agent that has an account: `CLAUDE.md` when there is a Claude account (`~/.claude` counts as one), `AGENTS.md` when there is a Codex or OpenCode account. A file written earlier stays when its agent no longer has an account. A session of Codex or OpenCode writes them too, with the same rules for the zone, and receives nothing else from the memory. It writes them when it starts from kindric's window, or from `kindric-accounts run` with no argument other than options.

A generated `CLAUDE.md` or `AGENTS.md` starts with a mark that holds the fingerprint of its text. A file without that mark, or edited by hand since, is never overwritten: the session starts with a warning instead. A session outside every zone receives `global/` and `setup/` only, and a line that offers to create a zone.

A zone can name how you work in it with a line of its header, for example `mode: apprendre`. Its sessions then receive `modes/apprendre.md` of the memory, and no other file of `modes/`: rules that would contradict each other from one project to another live in one mode each. A mode whose file is missing, or whose name is not a plain file name, is a warning of the session, which starts without it. A closed group receives no mode.

A zone can be reserved to some accounts with a second line of its header, for example `accounts: pro`. Only these accounts receive it, and only in its folders. Another account that starts in them receives the zone above it if there is one, else what a session outside every zone does, without the offer to create a zone. A zone without `accounts:` never goes to an isolated account, see below.

kindric-accounts warns when what a session opens at startup is above 30 KB. Nothing is cut. To change that size, write a number of KB from 1 to 1024 in `~/.config/kindric-accounts/memory-warning`, or use the settings of kindric. Subcommands of Claude Code that open no conversation (`claude mcp`, `claude agents`…) receive nothing.

## Projects

A project is a zone of kindric's memory (see above). What it gives its sessions, besides the memory, lives in `~/.config/kindric-accounts/projects/<zone>/`: skills in `skills/<skill>/`, MCP servers in `.mcp.json` (the format of a plugin, `${CLAUDE_PLUGIN_ROOT}` standing for that folder), agents in `agents/<agent>.md` (Claude Code's format), mods in `plugins/<mod>/`. kindric-accounts does not create that folder.

A conversation of Claude Code started in the folders of a zone receives what the project of that zone gives, and what the projects of the zones above it give: a session in a game of `~/Dev/Roblox` gets the game's and Roblox's. Skills, agents and MCP servers come as one plugin named `project`, put together at each launch in kindric's data folder: the skills are linked, not copied, and appear as `project:<skill>`; the agents are copied and appear as `project:<agent>`; the tools of a server appear as `mcp__plugin_project_<server>__<tool>`. Each mod is passed on its own. When two levels have a skill, an agent, a server or a mod of the same name, the deepest one wins and the session starts with a warning.

An isolated account receives only the projects whose zone names it (`accounts:`), and its sessions may not read the folders of the others.

Mods and agents for every session live in `~/.config/kindric-accounts/global/`: mods in `plugins/<mod>/`, agents in `agents/<agent>.md`. Every conversation of Claude Code receives them, whatever its account, closed groups included, and whatever its folder, after what its projects give. The agents come as one plugin named `global`, put together at each launch in kindric's data folder, and appear as `global:<agent>`; the MCP servers kindric added to all sessions from the registry (`global/.kindric-mcp.json`) come in that plugin too. A project's mod, agent or server of the same name is the one given. kindric-accounts does not create that folder. Codex and OpenCode do not receive the global mods.

Some servers kindric adds from the registry need an account: kindric signs in to them itself and keeps the sign-in in the keychain of the system, never in a file. At each launch, such a server is asked again with that sign-in, as the others are. Claude Code gets it with `kindric-accounts mcp-token <server> [--project <zone>]` as its `headersHelper`, which it runs when it connects to the server: the token is renewed there when it is about to end, and is in no file. A server whose sign-in is gone or refused is held back, with a warning that says to sign in again from kindric's window. Codex and OpenCode do not receive these servers for now.

A session of Codex receives the MCP servers of the projects, those of their plugins included (see below). One Codex daemon serves all the sessions of an account whatever their folder, so the servers go where Codex reads them in the project itself: kindric writes them in Codex's format in its data folder, and links them from `<folder of the zone>/.codex/config.toml`. The link is added to `.git/info/exclude` of the repository, so that git does not show it; the keys of the servers stay out of the repository. Codex reads these files, from the root of the repository down to the session's folder, only in a project the account trusts, and trusting a project also lets Codex write in it: kindric never trusts one for you, and a session in a project its account does not trust starts with a warning. Every Codex account working in the folder reads the link, so kindric lays it only when the zone admits every Codex account, as the memory admits its readers: no link while a Codex account of a closed group is not named by the zone, or while a zone reserved to some accounts leaves a Codex account out. A `.codex/config.toml` kindric did not lay is never touched. kindric lays the links when a Codex session starts from its window, or from `kindric-accounts run` with no argument other than options. A session of OpenCode receives the MCP servers of the projects the same way, through a link `<folder of the zone>/.opencode/opencode.json` to a file kindric writes in its data folder, added to `.git/info/exclude`. OpenCode reads it beside a repository's own `opencode.json`, which kindric never touches, from the root of the repository down to the session's folder, with no trust to give. A `${VAR}` of `.mcp.json` becomes `{env:VAR}`, as OpenCode reads a variable of the environment. The link is laid only when the zone admits every OpenCode account. On Windows without developer mode, where a link to a file is refused, kindric lays a copy of the file instead and refreshes it at each launch while it is unchanged; once you edit the copy, kindric leaves it alone and warns, as for a file it did not lay.

A session of Codex or OpenCode receives the agents of the projects, converted from Claude Code's format. For Codex, kindric writes each in its data folder as `name`, `description` and `developer_instructions`, and links it from `<folder of the zone>/.codex/agents/<agent>.toml`; Codex reads it only in a project the account trusts. Its model is not carried, nor its list of tools, Codex having none: a list with no tool that writes (`Write`, `Edit`, `MultiEdit`, `NotebookEdit`) and no `Bash` makes the role `sandbox_mode = "read-only"`, any other list gives it every tool. For OpenCode, kindric links it from `<folder of the zone>/.opencode/agent/<agent>.md` as a subagent with its description and instructions; a list of tools with no tool that writes turns `write` and `edit` off, one without `Bash` turns `bash` off, and its model is not carried. Both links are added to `.git/info/exclude`, laid only when the zone admits every account of that agent, and taken back when the agent leaves the project. A file kindric did not lay is never touched. The global agents go to every Codex and OpenCode account too, converted the same way, when a session starts: kindric links each from `<account>/agents/<agent>.toml` for Codex, which reads them in any folder, and from `<account>/config/opencode/agent/<agent>.md` for OpenCode, without touching git. A project of the session's folder that has an agent of the same name gives its own instead. An OpenCode account whose `agent/` is a link to the user's own `~/.config/opencode/agent` gets none: kindric does not write in the user's folder, and says so.

A session of Codex or OpenCode receives the skills of the projects: kindric links each one from `<folder of the zone>/.agents/skills/<skill>`, where both read them from the root of the repository down to the session's folder, and adds each link to `.git/info/exclude`. A skill of yours in that folder is never touched, and a skill of a project with the same name is left out with a warning; kindric takes back only its own links, when a skill leaves the project. As for the servers, the links are laid only when the zone admits every Codex and OpenCode account. Codex reads these skills even in a project it does not trust.

The plugins of a project (`plugins/<plugin>/`) give Codex and OpenCode their skills, agents and MCP servers, after the project's own and in the order of their folders: the first of a name wins, and one left out says so at launch. A plugin's servers are those of its `.mcp.json` and of `mcpServers` in its `.claude-plugin/plugin.json`, written there or as the paths of files inside the plugin; `${CLAUDE_PLUGIN_ROOT}` is the plugin's folder. They go the same way as the project's own. The rest of a plugin (hooks, commands, output styles) is for Claude Code only.

The plugins of all sessions (`global/plugins/<plugin>/`) give every Codex and OpenCode account their skills and agents, at each launch. Their skills are linked in the account's own `skills/` (`<account>/skills/` for Codex, after those of `~/.codex/skills`; `config/opencode/skills/` for OpenCode), the first of a name winning. Their agents come after those of `global/agents/` and go the way the agents of all sessions go. Their MCP servers go in the account's own configuration, which serves every folder: for Codex, declared through Codex (`config/batchWrite`) and remembered in `.kindric-mcp`, so that one leaving the plugins is taken out at the next launch; a server the account declares itself under the same name keeps its place, and a project's server of that name then gives way, as Codex would mix the two. For OpenCode, written in the account's `opencode.json` beside kindric's own server while that file is kindric-accounts' (`.kindric-global-servers` remembers them); a project's `opencode.json` with a server of the same name wins in its folder, as OpenCode reads it over the account's. The MCP servers kindric added to all sessions from the registry (`global/.kindric-mcp.json`) go the same way, before those of the plugins; adding one is refused when a plugin of all sessions has a server of that name.

### Sandbox of a project

While the file `~/.config/kindric-accounts/projects/<zone>/sandbox` exists, the sessions started in the folders of that zone write only in the project. Off by default; the switch is in kindric's window (`F5`, **projects**). The deepest zone of the folder decides.

They may write in:

- the folders of the zone, and the zone's notes in kindric's memory;
- the temporary folder;
- the caches of build tools that exist: `~/.cache`, cargo's folder (not its programs nor its settings), npm, Gradle, Bun, pnpm, Go;
- the two folders of kindric behind `kindric ask` and `kindric away`.

Reading and the network stay open, all domains included, unless your own settings of Claude Code set `network.strictAllowlist`. A session that the sandbox stops gives you the command to run.

| | Claude Code | Codex | OpenCode |
|---|---|---|---|
| Shell commands | its own sandbox (`bubblewrap` and `socat` on Linux, built in on macOS) | its own sandbox | `bubblewrap` on Linux, `sandbox-exec` on macOS, run by kindric |
| File tools | a hook, `kindric-accounts sandbox-hook` | its own sandbox | a plugin of kindric's |
| A change of the switch acts | on the next new session | on the next new session | at once, open sessions included |
| Without a working sandbox | Claude Code does not start | Codex decides | no session starts |
| Windows | file tools only | not held | not held |

What runs outside the sandbox later is refused too: `.git/config`, `.git/hooks` and the configurations of the agents (each agent keeps at least its own).

Claude Code:

- The settings of the sandbox are added to yours in a single file, since Claude Code reads only the last `--settings`. A `--settings` you pass yourself replaces it, sandbox included.

Codex:

- The sandbox goes in the `.codex/config.toml` kindric links for the MCP servers of the project, since Codex forgets the sandbox a session was started with when its daemon starts again. kindric also links one at the root of the repository of the zone. `kindric-accounts run` gives the sandbox as options as well.
- A session Codex would start without a sandbox is refused: the case of a `.codex/config.toml` of yours in the place of kindric's, which kindric does not change. In a project the account does not trust, Codex reads neither file and starts the session read-only.
- Codex asks you when a command needs more. A command you allow runs outside the sandbox.
- Every Codex account working in the folder reads these files. A zone whose sandbox is on also holds the zones inside it.
- Codex keeps `.git`, `.codex` and `.agents` by itself, but a command can change the project's `.claude/settings.json`.

OpenCode:

- kindric writes a plugin in the folder of each account (`kindric-sandbox/`) and gives it to OpenCode through `OPENCODE_CONFIG_CONTENT`, which OpenCode reads after the files of the project: none of them can remove the plugin. Yours, if you set that variable, is kept. The plugin asks `kindric-accounts sandbox-shell` before each change of a file and each command; when that fails, the change or the command does not run.
- A service started before kindric had the plugin does not hold its sessions: none starts in a sandboxed project until `kindric-accounts run <account> service restart`.
- What OpenCode starts itself runs outside the sandbox: formatters, language servers, MCP servers, plugins. The file tools cannot change the configurations that name them, and a command cannot change one that exists, but a command can create an `opencode.json`, an `.opencode` or a `.codex` where there is none.

Good to know:

- A zone whose folder is your home folder leaves the whole home writable.
- MCP servers run outside the sandbox, and the sockets of the system stay reachable: it guards against mistakes, not against hostile code.
- A closed group keeps its own sandbox, and this switch changes nothing for its accounts.

## Groups

Accounts belong to groups (since 3.0.0). `all` always exists, and every new account joins it. An open group adds up with the other groups of its members. A closed group keeps its members apart: they can be in no other group.

Groups decide which accounts take part in messages together, through [kindric](https://github.com/LouisStani/kindric). They give the sessions nothing (since 4.0.0): no skills, MCP servers or mods. Those come from [projects](#projects).

Keep a work account apart from your personal ones:

```sh
kindric-accounts group create work --closed
kindric-accounts group remove all work
kindric-accounts group add work work
```

`kindric-accounts groups` lists them:

```
all: default, personal
work (closed): work
```

The groups live in `~/.config/kindric-accounts/groups.json`. `default` is Claude Code's own configuration, `~/.claude`: it can be a member although it is not an account of the list.

The page of the groups of kindric-desktop (`F5`) changes them with these same rules, and can undo a change while the groups have not changed since.

Its marketplace adds a plugin of Claude Code's directory to a project as a folder of `projects/<zone>/plugins/`, or to every session as a folder of `global/plugins/`, holding `.kindric-marketplace.json` (the plugin, its commit, the account that reviewed it). It does so only after a session of Claude without any tool read the plugin and found nothing wrong; a folder without that file is never replaced nor removed.

### Folders of groups before 4.0.0

From 3.0.0 to 4.0.0, each group had a folder, `~/.config/kindric-accounts/groups/<group>/`, a plugin of Claude Code whose skills, MCP servers and mods went to the sessions of its members. Since 4.0.0 nothing reads it. A folder that holds nothing but the `.claude-plugin/plugin.json` kindric-accounts wrote is removed at the next launch; one with anything else in it is left as it is. `group delete` removes the folder when it holds nothing but `plugin.json`, otherwise it removes `plugin.json` only and leaves your files where they are.

**Upgrading from 2.x.** Until a `group` command changes something, the groups are worked out from your files of 2.x, and nothing is written: `all` holds `default` and every account that was not isolated, and each isolated account is alone in a closed group of its own name. The first change writes `groups.json`; from then on the old `isolated` list is no longer read, and it is left in place. `isolate`, `unisolate` and `isolated` are gone: use `group` and `groups`.

### Isolated accounts

The members of a closed group are isolated: kept apart from every other account, the members of their own group included (since 4.0.0). They can send each other messages.

An isolated account gets kindric's server with every tool, as any account, kept to its group: its sessions list and write to those of its group's accounts only, and its workflows run on them. What its sessions keep goes to `~/.local/share/kindric/closed-artifacts/<group>/`, which no other account sees, and the server neither keeps nor shows a file from a folder the account may not read. Its own servers, added in that account, still work. It keeps the shared `CLAUDE.md`, skills, agents, commands, plugins, themes and settings.

Joining or leaving a closed group applies from the next launch: restart the sessions already running.

Its sessions also get `permissions.deny` rules against reading and editing the folders of the other accounts, the transcripts in `~/.claude/projects`, the data of kindric except the artifacts of its own closed group (`closed-artifacts/<group>/`; those of the other closed groups are denied even before they exist), its memory except the zones reserved to that account, and the folders of the projects whose zone does not name it. Claude Code lets no rule open a folder inside a denied one, so the memory is denied entry by entry: a zone created while a session runs is kept out of it from the next one. To add your own paths, list them in `~/.config/kindric-accounts/isolated-deny`, one absolute path or `~/...` per line, `#` for comments. If these rules cannot be written, the session does not start.

Its sessions also receive the files of `~/.kindric/memory/global-ferme`, a copy of `global/` you freeze for closed groups so that your own rules can change without changing theirs; without that folder, the files of `~/.kindric/memory/global`, if there are any. In the folders of a zone reserved to that account (`accounts:`), they receive that zone too, as above but without `setup/`, and may read and write in it. Nothing else comes from that folder. They do not load `~/CLAUDE.md`, which Claude Code would otherwise read for any folder under your home.

These are rules of Claude Code, not a wall. Its file tools and the file commands it recognizes in Bash obey them. A script that opens a file itself, or a `grep -r` run from inside the folder, does not. For a real barrier, run the account under another system user.

[kindric](https://github.com/LouisStani/kindric) also keeps the messages between sessions within a closed group, or among the accounts outside every closed group. It shows `~/.claude` as the account `default`: putting `default` in a closed group does the same for it.

## Security and billing

Before starting Claude Code, kindric-accounts removes these environment variables:

```text
ANTHROPIC_API_KEY
ANTHROPIC_AUTH_TOKEN
CLAUDE_CODE_OAUTH_TOKEN
```

A key or token exported in your shell therefore cannot override the account you picked, and you are billed on the account you chose. An API or gateway account gets its own key through `apiKeyHelper`, see [Accounts without a Claude login](#accounts-without-a-claude-login).

Login status comes from `claude auth status`, run with the same variables removed. Claude Code reads its own credentials locally; kindric-accounts only reads the exit code, the plan name and when the login expires. The status of an API or gateway account comes from its files: it is logged in once it has the key it needs.

Active sessions are counted from the `sessions/` directory of each account, keeping only the processes that are still running `claude`. This directory is internal to Claude Code: if its layout changes, the count disappears and nothing else breaks.

## Development

The tests never touch a real Claude account. They run in a temporary `HOME` with a fake `claude` executable.

```sh
cargo test
cargo clippy --all-targets
cargo build --release -p kindric-accounts && ./tests.sh   # Linux: the full command-line contract
```

On macOS and Windows, the CI runs `ci/smoke.sh` and `ci/smoke.ps1` instead of `tests.sh`, which needs GNU tools.

Read [CONTRIBUTING.md](../../CONTRIBUTING.md) before contributing and [SECURITY.md](../../SECURITY.md) to report a vulnerability.

## License

kindric-accounts is licensed under the [GNU General Public License v3.0 only](../../LICENSE) (`GPL-3.0-only`). You can use it for any purpose, including inside a company, change it and share it. If you distribute it, changed or not, you must share its source code under the same license. Versions 1.2.1 to 2.0.0 were released under CC BY-NC-SA 4.0, and versions up to 1.2.0 under the Apache License 2.0; they keep their license.
