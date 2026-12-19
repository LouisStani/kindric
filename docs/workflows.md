# Workflows

A workflow is a graph of nodes that kindric runs for you, without a window and without asking anything: agents and tools, one after the other or side by side, in a worktree of the project. You draw it once, as a **blueprint**; each launch of a blueprint is a **run**.

- [Nodes](#nodes)
- [Fields: what a node gives and needs](#fields-what-a-node-gives-and-needs)
- [How a run starts](#how-a-run-starts)
- [How a run goes](#how-a-run-goes)
- [The Workflows page](#the-workflows-page)
- [The helper](#the-helper)
- [From a session](#from-a-session)
- [Files](#files)

## Nodes

| Node | Does | Gives |
| --- | --- | --- |
| **Start** | Where every run begins. Declares the run's inputs, its schedules and the events it listens to | Its inputs |
| **Agent** | A turn of Claude Code, Codex or OpenCode, on the run's account or one of its own, with the prompt you write | The fields you declare for it |
| **Command** | A command in the run's worktree | `exit_code`, `output` |
| **API request** | An HTTP request (GET, POST, PUT, PATCH, DELETE) with headers and a body | `status`, `body` |
| **Condition** | Tests one field: equals, not equals, contains, empty, not empty. Its edges are « yes » and « no » | Nothing |
| **Notify** | A desktop notification | `error`, empty when the notification was shown |
| **Git** | Commits what the run changed on the run's branch, pushes it, opens a pull request. Each part is optional; a pull request pushes first | `commit`, `branch`, `pr_url`, `error` |

An edge that goes back to an earlier node makes a loop: « tests pass? no → fix again ». A loop needs a condition on its way out, or the blueprint cannot be launched.

## Fields: what a node gives and needs

A node lists the fields it **needs**, and uses them as `{name}` in its texts: a prompt, a command, a URL, a notification, a commit message. kindric checks that each need is given by a node before it on **every** path that reaches it; a need marked optional may be missing on some passes, such as the log of a failed test before the tests ran. A blueprint with problems can be saved, not launched: the editor and `list_workflows` say what is wrong, one sentence each.

- A **command** gets each field it needs in an environment variable, `KINDRIC_<NAME>`, never as text of the command: a value is data, whatever it holds. Write `{name}` and kindric puts the variable there.
- An **API request** gets its values encoded in the query and in a JSON body.
- `{secret.name}` reads the secret `name` from the system's keychain, for a header or a command. A secret is refused in an agent's prompt and in a Git node's texts.
- An **agent** is told the values it needs, that nobody will answer a question, and the fields to give: it writes them in a JSON block at the end of its last reply. When it cannot do its work without something a node before it should have given, it says so with `missing`: the run goes back to that node, then runs the agent again.

## How a run starts

- **By hand**, from the Workflows page: the project, the account of the run with its usage, the inputs the Start declares and, folded, another account for an agent node.
- **On a schedule**, set on the Start: days of the week and times, or every N minutes, in local time. A time missed while the computer was off runs once when it is back, or is skipped, as you choose. Each schedule names its project, its account and the values of the inputs.
- **On an event**, set on the Start:
  - a session working in the project, or one of its subfolders, **finished a turn**: the run gets `input`, `session`, `folder` and its last `reply` (cut at 4000 characters). The sessions of the runs themselves never start one;
  - a **pull request was opened** in the project's repository (`gh` is asked every 5 minutes): the run gets `input`, `number`, `title`, `branch`, `url`, and its worktree starts from the head of the pull request. The pull requests open when kindric first looks start nothing.
- **From a session**, with `run_workflow` (see [From a session](#from-a-session)).

The run uses the account it was launched with; without one, the project's account, else the first one.

## How a run goes

The runs go on in `kindric flow-service`, with no window, whether the app is open or not (see [The service of the workflows](install.md#the-service-of-the-workflows)).

- Each run works in a **worktree** of its own, on the branch `flow/<id>`, made from the project's last commit and kept out of the project's folder. A project that is not a git repository cannot be run.
- A run keeps a **copy of the blueprint** as it was when it started: changing the blueprint changes no run already going.
- The nodes ready together run together. A branch the condition did not take is skipped.
- **An agent never waits for you.** Inside the worktree it may do anything; outside, nothing: its commands run in a sandbox and a file written elsewhere is refused. Git that writes is left to the Git node, which kindric runs itself, out of the sandbox, with your own git and `gh` configuration; neither may ask for a password: what would need an answer fails, and the node says why in `error`.
- **A run never fails.** A command that fails gives its exit code, a request that gets no answer gives a status of 0 and the reason: a condition after it can test them. An agent whose account reached its limit waits until the reset (30 minutes when it is unknown), then goes on; one that broke waits 5 minutes. A step cut by a stop of the computer or of the service runs again when the service starts.
- A run ends when nothing is left to do, or when someone stops it: what its steps started is killed, its worktree stays to look at. A run that ended is kept 30 days.

## The Workflows page

`F7`, or its button at the bottom of the left column, opens it in the place of the sessions; `Esc` goes one step back, then to the sessions. **now** shows the runs going, then the blueprints; **history** the runs of the last 30 days. The bar shows « N workflows running » while some are.

- **Blueprints**: each one with how it starts, its nodes in run order, its problems and its last run. **new blueprint**, **launch**, or open one in the editor.
- **Running**: where each node of each run is, its pass, an account waiting for its reset, a return to an earlier node; **stop** asks twice.
- **History**: the runs of the last 30 days, who launched them, how they ended and what they gave. Filters by project and blueprint.

The **editor** is a canvas: add a node from the list, move it (nodes sit on a grid, and a line shows the ones in line), drag from the dot under a node to another node to draw an edge, click the label of a condition's edge to swap « yes » and « no », `Delete` removes what is chosen. The panel on the right holds the settings of the chosen node, or the blueprint's description when none is. The problems of the check are on top. Each change is saved half a second later. `Escape` goes back to the list.

Opening a run shows it read only, on the canvas of the blueprint it started with: each node done, running, waiting, stopped, to come again after a loop, or on a branch not taken, and only the edges taken lit. Choose a node to see its passes, what it gave and, for an agent, its thread, read from its session without opening anything.

## The helper

Under the editor's panel, the **Helper** changes the blueprint with you: tell it what to change, on the account you choose. It works in a folder of its own on a copy of the blueprint, checks it with `kindric flow-check`, and each version it writes is saved, so the canvas follows; the editor is locked while it answers. kindric checks the blueprint again after its turn and tells it what is wrong at the next one. It **cannot launch** a run. Its session goes on from one message to the next; another account starts a new one, and **new talk** forgets the talk.

## From a session

kindric's MCP server gives every session four tools (see [Messages](messages.md#the-tools)):

| Tool | Does |
| --- | --- |
| `list_workflows` | The blueprints: name, id, what each does, its inputs, and what keeps it from running |
| `run_workflow` | Launches one on the session's project, by name or id, with the values of its inputs. Gives the run's id at once; when the run ends, is stopped or cannot start, the session gets a message with what each node gave |
| `read_run` | Where a run is, its steps and what each gave, whole. Without an id, the runs the session launched |
| `stop_workflow` | Stops a run, or a launch not yet taken by the service |

Claude Code runs `list_workflows` and `read_run` without asking; `run_workflow` and `stop_workflow` ask for your permission, as any tool does. A Codex session uses the tools of kindric without asking (see [Messages](messages.md#the-tools)).

The agent of a node, and the helper, cannot launch a run. The sessions of an account in a closed group get these tools too, kept to their group: a run they launch uses the session's own account, or another one of the group named in `account`, and they only see and stop the runs on the accounts of the group.

## Files

In `flows/`, in kindric's data folder (see [Files kept by the app](desktop.md#files-kept-by-the-app)):

| Path | Holds |
| --- | --- |
| `blueprints/` | One JSON file per blueprint |
| `runs/` | One JSON file per run |
| `launches/` | Launches asked and not yet taken by the service |
| `worktrees/<run>/` | The worktree of each run |
| `helpers/<blueprint>/` | The helper's folder: its copy of the blueprint and the talk |
| `schedules.json` | When each schedule was last looked at |
| `imported.json` | The workflows of kindric 1.0 already taken into blueprints |

The workflows of kindric 1.0 become blueprints once, when the service starts; their old files stay as they are, and what a blueprint does otherwise is said in its description.
