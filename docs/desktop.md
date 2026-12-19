# Desktop app

`kindric-desktop` is the main interface. It draws with the system web view and [xterm.js](https://xtermjs.org).

- [Setup checklist](#setup-checklist)
- [Projects and tabs](#projects-and-tabs)
- [Control center](#control-center)
- [The session bar](#the-session-bar)
- [Panes](#panes)
- [Starting, naming and hiding sessions](#starting-naming-and-hiding-sessions)
- [Away](#away)
- [Changed files](#changed-files)
- [Worktrees](#worktrees)
- [Artifacts](#artifacts)
- [Usage](#usage)
- [Stats](#stats)
- [Shortcuts](#shortcuts)
- [Settings](#settings)
- [Themes](#themes)
- [Arranging the page](#arranging-the-page)
- [Files kept by the app](#files-kept-by-the-app)
- [Signal](#signal)
- [Codex accounts](#codex-accounts)
- [OpenCode accounts](#opencode-accounts)

## Setup checklist

While something is left to set up and no pane of the visible tab shows a session, the app lists in place of the panes:

- Claude Code (a version older than 2.1.312 gets a warning)
- an account
- kindric-accounts (needed only for its own accounts)
- the messages server, on each side that lacks it
- a first session

Each missing step comes with the command to copy. For the messages server, an **add** button runs the commands for you. Claude Code writes its own configuration: the app never edits it. If a command fails, its error shows under the button.

`F1` shows the same list, followed by every shortcut.

## Projects and tabs

Each tab is a project: a folder, and the sessions working in it, on any account. In nested projects, the deepest folder wins.

- The first tab, **other**, holds the sessions of no project. It always stays.
- `Ctrl+Shift+T` adds a project. `Ctrl+Shift+X` removes the project of the visible tab; its sessions keep running.
- Each tab has its own panes. Sessions in hidden tabs stay attached.
- The project shown is named at the top of the sessions, in the left column. A click on it lists the projects: each with how many of its sessions wait for you (`?` when one asks you something, before anything else) and how many work. Drag one to change its place.
- The app starts again on the tab you left. At its first visit, each tab opens the session of its active pane again, in a single pane (splits are not kept).

## Control center

**overview**, at the top of the left column (`Ctrl+Shift+0`), is the page the app opens on. It shows the sessions of the bar, of every project, without opening any of them. A paused session is not on it: find it with `Ctrl+P`.

- On the left, **all**, then each project with a dot per session and the number that need you. Below, each account with where its model comes from (`claude`, `openrouter qwen/qwen3-coder`, `codex`…), its 5 h and 7 day limits and when the 5 h window starts again; a frame marks one past 80%. An account whose model does not come from a Claude subscription has no such limits. A Codex account has those of its ChatGPT plan, a bar each (`5h`, `7d`, `30d`…), read once a minute while its daemon runs; with an API key, it has none.
- **all** lists the sessions that need you first, whatever their project, then a group per project. A project's name opens it.
- The head gives the projects in one line, each with how many of its sessions need you, then **+ add a project**; on its right, each account's first limit (the others, where its model comes from and its notes in its tooltip; `F3` gives every figure). The dot left of a project's name leaves it out of **all** or brings it back. Left out, its name is grey and **all** shows only its sessions that need you; the project's own page still shows them all. The choice is kept in `projects.json`. **other** always shows.
- A project lists its sessions, those that need you first. Its head counts the files its sessions changed (each session since it started, so a file two sessions touched counts twice), its worktrees and its artifacts; a click opens the window of each. A row's **N files** opens the changes of its session.
- While a session of Claude Code works, the line under its row says what it does now: the last sentence Claude wrote in the turn (it says what it does before its tools), else the prompt, or the command typed with `!`, that started the turn.
- A session with a task list it changed in the current turn (Claude Code's TaskCreate and TaskUpdate, which kindric-accounts has a long turn make; a list left from an earlier turn is not shown) shows how far it is on its row (`3/5 · ~4 min left`: the typical time of its last 20 tasks done, read from its transcript, for each task left, less what the current one already took; only the time the session worked counts, not the time it waited for you, and no time shows while it waits), and the task in progress with what it is about on a line under it; its detail lists every task.
- What needs you comes one request at a time, above the sessions, the oldest first: the session that asks on the left (its last steps, the files it changed and kept, how full its context is), what it asks on the right, in a form for each kind: a free answer, typed in its field (`Enter` goes into it); choices, each with its reason, picked with `1` `2` `3` (the number after the last opens **other…**) and sent with `Enter`; a command to run, with **allow** (`a`) and **deny** (`d`). An answer waits 5 s before it leaves: the line at the bottom says what was sent, and `z` takes it back, with the words typed. The next request shows at once, its field ready. `l` puts the request at the end of the queue, `x` sets aside a question that is not one (a question taken from a reply, or a `kindric ask`; a permission or a question of AskUserQuestion has its session waiting, and must be answered), and `z` takes that back too. `o` opens the session, once what is held for it has left. The request shown stays until it is answered; when it goes by itself (answered in its session), the keys that answer wait a second, so that a key meant for it does not answer the next one. A row picked that asks brings its request to the middle. The head shows a segment per request since nothing waited (`2 of 3 need you`); **then** says what comes next and what was handled. The row of the session being answered says **answering now**.
- Each row gives what the session does, the files it kept for you (`3 kept · 2 new`, a click opens [its artifacts](#the-views-of-a-session) in its pane), how full its context is, and its account. A `kindric ask` is also over once you type any message into its session, in a pane or another terminal: kindric reads it in the session's transcript and drops the question. A question a session writes in its reply comes too, at the end of its turn, when Claude Code classes the turn as waiting for you and the reply ends with a question mark (a report that ends with what is left to do is no question), with the last lines of the reply under it (up to 12 lines and 600 characters, without its code blocks); it is answered the same way. Such a question is only good for the turn that asked it: it leaves as soon as the session goes on, whatever starts its next turn (a message, a shell command typed with `!`, a background task that ends), when a later turn ends, or when the session no longer runs under that id (stopped, or cleared with `/clear`). A permission or a question of AskUserQuestion leaves the page within 10 s once nobody waits for its answer any more (its session ended, or Claude Code stopped the hook); answer it on the session's screen if it is still there. A `kindric ask` nobody answered for 18 h leaves too, and everything a session asked leaves once you hide it (`Ctrl+Shift+K`).
- A row picked shows where its session is, its last steps read from its transcript (tools, results, what Claude wrote), and the files it kept for you, the new ones framed; a click on one opens it with the system's app.
- A click picks a row and opens its field: what you type there goes to the session as your message, even while it works (it reads it at the end of its step). **open in a pane** shows the session itself.
- **prompt all N**, in a project, types the same message into each of its sessions; the first send asks to confirm.
- `↑` `↓` pick a row, `Enter` goes into its field, `o` opens it in a pane, `n` goes to the next session that asks, `Esc` leaves the field, then goes back to **all**. While no row is picked, `Enter` and `o` go to the request in the middle.

## The session bar

The column on the left shows the sessions of the visible project, a chip each. From top to bottom: **overview** with how many sessions need you, the project shown, **find a session** and the button that starts one, the sessions, and the buttons of usage, stats, agents, workflows, the atlas and the settings. On the overview, the column keeps the sessions of the project you left.

`Ctrl+Shift+S`, or the button beside the app's name, hides the column, and shows it again; the choice is kept in `settings.json`. A window narrower than 900 px hides it by itself. While it is hidden, a red dot on the button at the top left says that a session needs you or that something went wrong.

Sessions that need you come first:

1. a question: a permission or a question of Claude Code on its screen, or a `kindric ask`
2. unread messages
3. a finished turn
4. waiting
5. working
6. paused
7. running in another terminal

| Mark | State |
| --- | --- |
| `?` (red) | asks you something: answer it in the session or in the control center |
| filled dot | waiting for you |
| half dot | Claude is working |
| ✓ | finished a turn while you were not looking (never while it asks) |
| empty ring | paused (no process; opening it wakes it up) |
| dashed ring | interactive session in another terminal |

A chip shows the state, a short name, the unread count and how long ago the session last did something; under them, its account and what it does, or what it asks you. Under the pointer, its number is its key with `Alt`. Hovering it shows also Claude Code's full name, the account, the directory, the id and the session's progress line.

The **progress line** is what a background session last said it is doing. Claude Code writes it in `jobs/<id>/state.json` (or, once the session stopped, the last such line of `jobs/<id>/timeline.jsonl`). These files are not documented, so the line may disappear with a Claude Code update. It also shows on the chip, in the pane head and in `Ctrl+P`.

The column scrolls when it is full. Paused sessions are not in it: `Ctrl+P` finds them. A notice shows at the top right of the window for a few seconds. Errors, and a login to renew, stay at the bottom of the column as long as they last, cut after a few lines; hover to read all of it.

While sessions are on screen, what you type goes to the session of the active pane, or to the terminal, the files or the artifacts open in its place: a click in the column or on a button does not keep the keyboard, only a field, an open menu or a window does.

Clicking a chip opens the session in the active pane of its project's tab, moving there if needed. Until the session first prints (about a quarter of a second, the time `claude attach` takes), the pane shows, dimmed, the last screen it had in this window at the same width; otherwise it says "connecting to <name>…".

### The views of a session

Under the chip of a session a pane shows, the column has a line for the **session** itself, one for its **terminal**, one for its **files**, with how many it changed, one for its **artifacts**, with how many it kept for you, or how many are new, and one for its **pull request**, with its number and how its checks go. The one you choose takes the pane; the session keeps running under it. `Ctrl+T` goes to the terminal of the session of the active pane and back, `Ctrl+Alt+F` to its files and back, `Ctrl+Shift+A` to its artifacts and back, `Ctrl+Shift+R` to its pull request and back.

Each session keeps its own: going to another session shows what you left open there, and coming back finds the file you were reading. A click on the chip of the session already in the active pane shows the session itself; so does opening it from the control center, or while it asks you something.

**terminal** is a shell of your own (`$SHELL`; PowerShell on Windows) in the folder the session works in: the working copy it last changed, else the folder it started in. The line above it names that folder and its branch. The shell goes on while the pane shows something else, and comes back with what it last printed. **restart** stops it and starts another, in the folder the session works in by then. After `exit`, `Enter` starts another. It ends with kindric, and what runs in it too.

**files** lists the files of that folder as a tree, without those git ignores. A letter marks the ones the session changed: `M` modified, `A` added, `D` deleted, `R` renamed. The folders of changed files are open at first. A session that went into several working copies has a list above the tree to choose one. A file opens on the right, a line at the left of each line the session changed; its `+12 −3` shows the diff instead, and the file again. **open in editor** hands the file to the system's app, **copy path** copies its whole path. Files are only read here, never written, and they are read again when the session changes one or ends its turn. What was compared, and what counts as a change of the session, is the same as in [Changed files](#changed-files).

In the tree, `↑` `↓` choose a file, `→` `←` open and close a folder, `Enter` goes to the text, `/` to **find a file**.

**artifacts** lists the files this session kept for you, and no other's, with the bar, the keys and the viewer of [the window of the project](#artifacts). The groups are those of the project: the bar shows the ones that hold a file of this session, and those you made there. A file the session keeps meanwhile shows by itself. **add** adds files for this session, **whole project** opens the window with the files of every session. After `/clear` a session starts again without the files it kept before: they are in the window of the project.

**pull request** shows the pull request of the branch the session works on: its description, its checks, the review comments still to answer, its reviews and its commits. When the session went back to another branch, it is the one Claude Code noted for the session; with several, a list in the bar chooses. kindric reads it with [`gh`](https://cli.github.com), GitHub's own program, and your account there: without it, or before `gh auth login`, the view says what to run. It is read again when the session does something, every half minute while its checks run or while you look at it, and every two minutes otherwise; only for the sessions the window shows, and never once it is merged or closed. Nothing is written on GitHub: **open on GitHub** (`o`) opens it in the browser, a check its log, a comment its thread. `r` reads it again at once.

## Panes

- `Ctrl+Shift+D` splits the active pane: side by side if it is wider than tall, one above the other otherwise.
- `Ctrl+Shift+W` closes the pane. The session keeps running.
- Separators can be dragged.
- The head of a pane names its project, its session and its account, then its progress line, the number of files it changed (a click opens [Changed files](#changed-files)) and, while you are [away](#away), until when.
- When the last turn of a session cites image files (`.png`, `.jpg`, `.gif`, `.webp`), its pane shows them in a band, up to 6. kindric reads them in the session's transcript, a file Claude Code does not document: if its layout changes, the band stays empty.
- When Claude Code finishes a turn in a session you are not looking at, its chip gets a ✓ and its pane a green border and a **done** mark, until you look at it.
- `Ctrl+Shift+C` copies the selection, `Ctrl+Shift+V` pastes text. `Ctrl+C` and `Ctrl+V` still go to Claude Code, which interrupts with the first and pastes an image with the second. On Windows they work as in Windows Terminal: `Ctrl+C` copies when text is selected, else interrupts; `Ctrl+V` pastes text, else the image. In the [terminal of a session](#the-terminal-the-files-and-the-artifacts-of-a-session), on Linux too, `Ctrl+C` copies when text is selected, else interrupts, and `Ctrl+V` pastes text.
- `Ctrl+Shift+M` shows the messages of the active pane's session. See [Messages](messages.md#in-the-desktop-app).

## Starting, naming and hiding sessions

**Start.** In a project tab, `Ctrl+N` lists the accounts, the one of the last session started there first. `Enter` or a click starts a session at once in the project's folder. A project tab with no session shows the same list. Its last line, "other folder or name…", opens the full form. Elsewhere, `Ctrl+N` opens the form directly. It asks for an account, a directory and an optional short name. The short name names the session in Claude Code itself.

**Directory fields** (`Ctrl+N`, `Ctrl+Shift+T`) first list the folders already in use, projects then sessions. Once you type, they list the folders that can follow (case ignored, hidden folders after a `.`). `Tab` completes, `Up` / `Down` choose, `Enter` takes the chosen one.

**Find.** `Ctrl+P` searches the sessions of the visible tab by title, short name, account or directory, hidden sessions included. They are listed by day of last activity, the most recent first, under the heads "today", "yesterday", then the date, each with its time. A session not used yet counts as today. Hidden sessions come last, under "hidden", each with its day.

**Search what was said.** `Ctrl+Shift+F` searches the conversations of the sessions of the visible tab, hidden sessions included; from the overview, of every session. A session is found when one of its messages, the user's or the agent's, holds every word typed, in any case; what tools printed does not count. Each session found shows how many messages hold the words and an excerpt of the last one, the words marked; the session whose last match is the most recent comes first, 50 at most. `Enter` or a click opens it, as `Ctrl+P` does. Claude Code and Codex sessions are searched in their transcript and rollout; OpenCode sessions in their account's service, only while it runs: a search does not start it.

**Name.** `F2` gives a short name to the session of the active pane, for this app only. An empty name removes it. Without one, the bar shows Claude Code's name, cut after the last whole word within 24 characters.

**Hide.** `Ctrl+Shift+K`, once confirmed, stops the session of the active pane (`claude stop`, its conversation is kept) and hides it from the bar. `Ctrl+P` still lists hidden sessions, last. Choosing one shows it again and starts it.

## Away

`Ctrl+Shift+Y` tells the session of the active pane that you are away for a number of minutes (60 by default, up to 1440). kindric types a message in your name into its pane, and until that time the session keeps working without waiting for your approval. It must not push, merge, delete, install or use another account: kindric-accounts' hook refuses those commands and answers the other questions for you (see [Away, in kindric](../crates/accounts/README.md#away-in-kindric)).

- The pane head shows "away until 14:30".
- `0` means you are back: the session may stop again.
- A session that has finished its task says so with `kindric away done <session id>` and stops.
- A session that cannot go on without you first has an agent review its work. Then it runs `kindric away blocked <session id> "<what it needs>"`, which puts what it needs in the control center, and stops. Once you answer, it works again, and it is kept working until you are back.
- A session told to keep working that then runs nothing stops too, its last words in the control center. It is relaunched once at most for nothing.
- A Claude session that waits for a command, an agent or a Monitor it started in the background may stop: Claude Code wakes it when that ends. A task that showed no sign of life for 30 minutes (no new output, no Monitor event) no longer counts. A session asleep for 30 minutes on a task that still runs is woken to look at it, since a server that keeps logging never ends. Waking it needs the hook of messages between sessions: an isolated account has none, and its sessions are kept working as before.
- Only sessions started after kindric was installed have the hook.

## Changed files

`Ctrl+Shift+G`, or a click on **N files** in a pane head, lists the files the session of the active pane changed. There is one block per working copy, in the order the session went into them: the folder it started in, then each worktree. Each is compared with its state when the session started.

- The head of a block says what it is compared with: since the start, since the branch was created, or estimated since the start (for a session started before kindric wrote down its starting state).
- In the folder it started in, commits count only when their git output is in the session's conversation. Commits of other sessions are left out.
- `↑` `↓` choose a file, `Enter` shows its diff, `Esc` goes back to the list, then closes.

kindric reads the folders in the session's transcript, a file Claude Code does not document: what it lacks gives fewer blocks, never an error.

## Worktrees

`Ctrl+Shift+B` lists the git worktrees of the visible tab's project: merged into the branch of the main checkout or not, how many commits ahead, the age of the last commit, whether the branch is also on `origin`.

`Delete`, then `Enter`, removes the folder of the worktree chosen. Its branch goes with it only when git sees it merged: after a squash merge, or when it is not merged, the branch stays. A branch on `origin` is never touched. kindric refuses to remove:

- the main checkout
- a worktree a session works in
- a worktree with uncommitted changes
- a locked one (`git worktree unlock` first)
- one whose folder is already gone (`git worktree prune` forgets it)

## Artifacts

Sessions keep the files they made for you (a page, an image, a PDF) with the `keep_artifact` tool of the [messages server](messages.md). kindric copies them into its data folder, by project. The sessions of an account in a closed group keep theirs apart, for their group alone: the other accounts never see them, and they see nothing else.

`Ctrl+Shift+A` shows those of the session in the active pane, [in that pane](#the-views-of-a-session). The window has those of the whole project: **whole project** opens it from there, and so does `Ctrl+Shift+A` when the pane is empty. It shows the artifacts of the visible tab's project, those of its closed group when the active pane's account is in one (the title names the group): every file in one list, the newest first, each with its group (or « unsorted »). Above the list, a bar of the groups: **all**, **unsorted**, then each group with its count, empty ones included; the one chosen keeps its files in the list, still the newest first. The files new since the last opening are marked **new**; the control center counts them too.

| Key | Effect |
| --- | --- |
| `Enter` | Open: an image, an HTML page, a PDF or a text shows over the whole window (below), anything else opens with the system's app |
| `←` `→` | The previous or next group of the bar |
| `a` | Add files from the system's picker, into the group of the bar chosen (unsorted under **all**) |
| `m` | Move the file to a group, or to a new one |
| `n` | New group |
| `r` | Rename the group of the bar chosen, else the selected file's |
| `Delete` | Delete the file, after `Enter` |
| `Shift+Delete` | Remove the group of the bar chosen (its files go back to unsorted), after `Enter` |

A file can also be dragged onto a group of the bar.

A file opens over the whole window, above a strip of the other files kindric shows (those of the group chosen in the bar):

| Key or gesture | Effect |
| --- | --- |
| `←` `→`, `Alt+←` `Alt+→`, a click in the strip | The previous or next file |
| `+` `-` | Zoom, or the size of a text |
| `0` | The whole image, or the usual size |
| `c` | Compare the image with another one, side by side (below) |
| `Ctrl+C` | Copy the image, or the text (the selection if there is one) |
| `o` | Open it with the system's app |
| `m` | Move it to a group, or to a new one |
| `Delete` | Delete it, after `Enter`; the next file shows |
| `Esc`, `Enter` | Back to the list, the file last shown selected |

- **An image** also zooms to the pointer with the wheel or a pinch, up to 1600%. A double click goes from the whole image to its real size (`1`) and back; a drag moves a zoomed image.
- **Two images** stand side by side with `c`: the one shown stays on the left, the next one comes on the right, and `←` `→` or the strip change the right one. A zoom or a drag in one moves the other to the same part. Copy, open, move and delete are for the right one. `c` or `Esc` goes back to the left one alone.
- **An HTML page** shows as wide as the window, or at the width of a desktop (1440 pixels), a tablet (820) or a phone (390), chosen in the bar. It takes the keys: from inside it, `Esc` goes back to the list, `Alt+←` `Alt+→` change file, and `Ctrl` with the wheel, `+`, `-` or `0` zooms, unless the page uses that key itself. The page runs apart from kindric: it loads the files of its own folder (its styles, scripts, images), reaches neither the network nor kindric, and keeps nothing once closed.
- **A PDF** shows in the reader of the system's web engine, with its own zoom and search. Once clicked, it takes the keys: use the buttons of the bar. Its links do nothing there: open it with the system's app (`o`) to follow them.
- **A text** (notes, code, a patch) is read as it is written, up to 1 MB: a patch with the colors of its changes, Markdown with its titles and code marked. `↑` `↓` `PageUp` `PageDown` `Space` `Home` `End` scroll.

In the list, an HTML page's thumbnail is the page itself, shrunk, without its scripts: a page drawn only by its scripts shows little there.

## Usage

`F3`, or **open usage** in the accounts section of the settings, shows what the accounts use. `←` `→` choose the last 7 or 30 days.

- The weekly limit of each subscription, as its status lines last gave it, and where its pace leads: how much will be used when the week starts again, or when it will be full. Nothing is projected during the first 24 hours of a week, and figures more than an hour old say when they were read.
- The tokens by project (a worktree of Claude Code counts for its checkout) and by session (all its tokens since it started, for the sessions active in the period). **new** adds up the input, the output and the cache written; the cache read again is apart, since it is far larger.
- The cost, in a column of its own, of what is paid by use: the accounts with a key of Anthropic (`--provider api`, or a Console key chosen in `/login`), as Claude Code counts it, and those of OpenCode, at the prices OpenCode knows. Not a subscription, nor Codex, OpenRouter, Ollama or a gateway, whose cost is not known.
- The cache written, by hour over 7 days, by day over 30.

kindric reads the transcripts of Claude Code and of Codex, formats they do not document, and keeps what it read in a cache: the first reading takes a few seconds, the next ones only what was added. The sessions of an OpenCode account are asked to its service, only when it runs; those read before stay. Nothing leaves the computer. An isolated account is left out unless **show in stats** is ticked on its line of the settings.

## Stats

`F4`, or **open stats** in the accounts section of the settings, shows the figures of every account together, for the pleasure of it. `←` `→` choose the last 7 or 30 days, today included, or everything when there is more than a month of it.

- The big numbers: the tokens, those written (next to the length of a novel, a rough estimate), those of thinking, the sessions, the messages typed and the replies. Over 7 days, how the new tokens compare with the 7 days before.
- The new tokens by day, a small graph per account, all on the same scale.
- When it happens: a column per day, a row per hour.
- Records (best day, longest run of a session, heaviest session, days in a row, sessions at once) and habits (busiest hour, favorite project and model).

`r` (or **recap image**) shows the last 30 days as an image to post, 1080 × 1350 pixels: the tokens, a bar per day, a square per two hours, the records. `s` (or **save the image**) writes it as a PNG in your pictures folder, or your home without one, never over a file. kindric sends it nowhere. No name of an account, a project or a session is in it; the squares do show the hours you work. *Agents at work* and *agents at once* count a pause of less than 30 minutes as work, and the number of novels is a rough estimate.

The figures are those of [Usage](#usage). Tokens of Claude Code count as its `/stats` counts them: a reply split in several lines of the transcript counts its usage on each line, as Claude Code writes it there. Claude Code removes its transcripts after about a month (`cleanupPeriodDays` of its settings): kindric keeps their figures (tokens by hour, account and project, when a session was active, never what was said) in `stats-gone.json`, and reads them once a day while it is open. Those of an account removed, or of an isolated one whose **show in stats** is not ticked, are dropped. Those of `default` (`~/.claude`) stay, even once it is logged out: a logout cannot be told from a failure to read its login.

## Groups and projects

`F5`, or **open groups and projects** in the accounts section of the settings, shows what kindric gives the sessions. It has four views; `F5` in the page goes to the next one.

**groups**: a column per group, open or closed, with its accounts (`C` Claude Code, `X` Codex, `O` OpenCode). A group decides which accounts take part in messages together, and a closed one keeps its accounts apart; it gives their sessions nothing (skills, servers and mods come from projects).

The groups change from this view, with the same rules as `kindric-accounts group`. Drag an account onto another group to move it there; hold `Alt` to add it and leave it where it was; drag one from the **accounts** bar at the top to add it. The `⋯` beside an account offers the same (move to, also add to, remove from this group), and the `⋯` of a group closes or opens it, or deletes it when it has no account. To make a group, pick its accounts in the bar (a click picks one, `Shift`+click adds or takes out one) and press **group them**: a dashed column asks for its name and whether it is open (its accounts keep their other groups) or closed (they leave every other group, `all` included), says what that does to them, and **create** makes it. A line under the bar says what was done, and which accounts have sessions open that get the change only once started again. A change refused says why, and changes nothing. `Z`, or **undo**, takes back the last change, then the one before, as long as the page is open; undo is refused when the groups changed in between, from `kindric-accounts` or another window. `Esc` closes a menu, then the new group, then the selection, then the page.

**projects**: a column per zone of the memory, with its folder, the project it is in, the accounts it is reserved to, and each skill, MCP server and mod it gives, with a letter per agent that has an account (`C` Claude Code, `X` Codex, `O` OpenCode): given, only if the folder is trusted in Codex (dotted), or not given (faint, the reason on hover). A mod is faint for Codex and OpenCode: they get its skills, agents and MCP servers as the project's own, which **a session** lists, not the rest. A project that Codex and OpenCode cannot get, because the zone does not admit all their accounts, says so.

The **sandbox** button of a project keeps its sessions in it: they write only in the project's folders, its notes, the temporary folder and the caches of the build tools, and still read and reach the network everywhere. It is off until you turn it on, and the line under it says what it does and when: from the next new session for Claude Code and Codex, at once for OpenCode. When something is refused, the session gives you the command to run yourself. Accounts of a closed group keep their own rules. On Windows only the file tools of Claude Code are held. The details are in [kindric-accounts' README](../crates/accounts/README.md#sandbox-of-a-project).

**a session**: pick an account and a folder (`Tab` completes it, as in a new session), or an open session, and press `Enter`. The table lists each skill, MCP server, agent and mod kindric adds, where it comes from (a project, the memory zone, all sessions) and whether the session gets it: yes, covered by the same name from somewhere that comes first, only if the folder is trusted in Codex, or no and why. The line above names the memory zone and the projects (the deepest first). Beside it, the same folder for the first account of each other agent: what it would not get, and whether it goes without mods. Only what kindric adds is listed: the plugins installed in an account come on top. kindric works it out the same way as when it starts the session.

**marketplace**: the directory of plugins Claude Code keeps (`~/.claude/plugins/plugin-directory-cache-v2.json`, fetched by Claude Code; kindric only reads it), in its own order. Type to search the name, summary, publisher or repository (`/` goes to the search); the filters keep the plugins reviewed by Anthropic, by a partner, or not reviewed, each with its count. The tabs above them sort by what a plugin gives: **skills**, **mcp** (MCP servers) and **mods** (hooks, commands, agents, language servers), a plugin giving several being in each. The directory does not say what a plugin holds: kindric knows it for the plugins of Anthropic's own marketplace (Claude Code keeps it in `~/.claude/plugins/plugin-catalog-cache.json`, a few hundred of the directory's plugins) and for the plugins it fetched itself. The others stay in **all**, marked « contents unknown ». `↑` and `↓` pick a plugin, and the panel beside the list gives its version, publisher, repository, the commit that was reviewed, and what it holds, with where that comes from. A plugin with unknown contents that stays picked for a moment is fetched with `git` (as below, without any review, and added nowhere), and the panel then shows what kindric found in it. **add to a project…**, under the panel, opens the list of the places to put the plugin in: **all sessions**, and the projects (the zones of the memory). In a project it is a mod of the project, and the Claude Code sessions started in one of its folders get it from their next start. In **all sessions** every Claude Code session gets it from its next start, whatever its account and its folder; a project holding a plugin of the same name gives its own copy instead. In a project, Codex and OpenCode get the plugin's skills, agents and MCP servers as the project's own (its hooks and commands are for Claude Code); in all sessions, they get its skills, agents and MCP servers, the servers in each account's own configuration. Type to search the list; `↑` `↓` and `Enter` pick, `Esc` closes it. The places that already hold it come first, then **all sessions**, then the projects with a folder, the ones where sessions are open first; a project without a folder comes last, greyed, as it would give the plugin to nobody, and a project reserved to some accounts says so. Before that, kindric fetches the plugin with `git` at the commit the directory lists (only that commit, and only the plugin's folder is kept, in kindric's data folder), lists its hooks, MCP servers and scripts itself, runs its own pattern reader on every file and on the commands of the hooks (a script that downloads and runs code, hidden or encoded code, a compiled payload under a source file's name, code that runs what the network answers, secrets or the machine's name sent out, text written to steer an AI…: one such find stops the plugin there, with no review and nothing spent; in tests and examples, the finds such files often hold for good reasons, as text written to steer an AI, do not stop it), and has a session of Claude read every file of it, looking for prompt injection and suspicious code; the reader's lesser finds are named to that session. That session runs on the Claude Code account outside a closed group that used the least of its five hours (said before it starts; pick another in one click, an account of a closed group only behind **other accounts…**), with no tool, no MCP server, no settings, hooks or plugins, and the files given as text: a plugin that tries to fool it can only lie in its answer, and its hooks and servers are shown anyway. Its answer must have a fixed form, and anything else counts as flagged. Only « safe » adds the plugin; « flagged » adds nothing and lists each finding with its file and why. A plugin of more than 300 KB of text is not reviewed, so not added. A review is kept for its commit: the same plugin added to another project is not read again. `✓` marks the places that hold it, and `×` takes it out, only from a folder kindric added (`projects/<zone>/plugins/<plugin>/` or `global/plugins/<plugin>/` of kindric-accounts' configuration, carrying `.kindric-marketplace.json`). A review costs a few cents of the account's use.

Above the tabs, **mcp registry** switches the view to the official MCP Registry (`registry.modelcontextprotocol.io`). Type to search it: the registry searches the names of its servers only, not their descriptions, and kindric asks it 400 ms after the last key, 50 servers at a time (**show more** asks for the next ones); servers the registry marks deprecated are left out. Each card gives the title, the name, how the server runs (**remote** at an address, an **npm** or **pypi** package, or another kind of package) and whether the registry checked the name against a GitHub account or a domain. The panel shows the address kindric would reach or the package and arguments it would run, the headers, parts of the address or environment variables the server asks for (secrets marked), « remote: can change after review » for a server that runs elsewhere, and, when kindric cannot add it, why: it needs a key or a sign-in, its address has parts to fill, its package is of a kind kindric does not run (oci, mcpb, nuget, cargo), it pins no version, an argument it requires is left to fill, or it requires an environment variable the registry gives no value for. Searching adds nothing to any project. A server that runs elsewhere, over streamable HTTP at an https address that is not on this machine or a private network, asking for no key to type, gets **add to a project…**, with the same list of projects and choice of account as a plugin. kindric then asks the server for its instructions, tools, prompts and resources, as a client does before using it, and calls none of them, nor follows a redirect. A server that wants an account (401 or 403) gets **sign in**: kindric opens its sign-in page in your browser, keeps the sign-in in the keychain of the system, then reads the server with it. It says who it is with its public document ([oauth-client.json](oauth-client.json)) where the server accepts one, and registers itself otherwise; a server that does neither only lets in applications registered by hand, and cannot be added. kindric's pattern reader runs on that answer and on the registry's entry, then a session of Claude without any tool reads them both, looking for prompt injection and for tools that do not match what the server says it does; only « safe » adds it. The review is kept for exactly what the server answered, with the instructions and model that read it: the same version answering differently is read again. Two entries of the registry that get the same name cannot both go into a project. The server goes into `projects/<zone>/.kindric-mcp.json` of the configuration, beside the project's own `.mcp.json`, which kindric never writes: a name the project's `.mcp.json` already has keeps its server, and adding is refused. Claude Code, Codex and OpenCode sessions started in a folder of the project get it from their next start, under the last part of its name in the registry (`ai.example/Weather` → `weather`), or its publisher when that part is only `mcp`, `mcp-server` or `server` (`com.example/mcp` → `example`). With **all sessions**, first of the list, it goes into `global/.kindric-mcp.json` instead, refused when a plugin of all sessions has a server of that name, and every session gets it, whatever its account and its folder: Claude Code in the plugin `global`, Codex and OpenCode in the account's own configuration. A project's server of the same name is the one Claude Code and OpenCode get in its folders; Codex takes the one of all sessions. `✓` marks the projects that hold it and `×` takes it out of `.kindric-mcp.json`. A server that runs elsewhere can change after its review: kindric does not watch it. An npm or PyPI package that speaks over its standard input and output gets **add to a project…** too, with « package: this version only, installed and kept as it was read ». kindric installs that version into its data folder (`registry/packages`) without running any install script, with npm (`--ignore-scripts`) or uv (built wheels only, compiled as installed, with a Python uv keeps in `registry/python` for kindric alone), taking only packages published at least 14 days ago, 90 when the entry names no repository or when kindric's pattern reader notes something in the package or its packages by the same author. Every package of what was installed is checked against the list of known malicious packages (`ossf/malicious-packages`, fetched again when the copy is a day old; adding is refused when it could not be for a week) and through the pattern reader; a known one, or a blocking finding, refuses it before any review. Then a session of Claude without any tool reads the package with its packages by the same author (the same npm scope, or the same repository), in parts of 250 KB, up to 1.5 MB in all: more is refused unread, and the first part flagged refuses it. Pictures, fonts, compiled code and real source maps are named without their content; every other file is shown. Each part's verdict is kept for what it read. Optional arguments without a value are left out; environment variables the registry gives a value to are passed. Only « safe » puts its program in `.kindric-mcp.json`; a session start leaves it out, with a notice, when its program or its Python is gone.

### A session asks to add

A session can look in the marketplace itself, with the `search` tool of [kindric's MCP server](messages.md#the-tools), and ask to add what it found with `add`. kindric then opens its own window over the page, whatever view is shown: on the left what it is (kind, origin, the name sessions will call it by, its address or package, what the registry checked) and the reason the session gave; on the right where it goes, the session's project first, then the projects holding its folder, **all sessions**, and the others (`↑` `↓` pick, `/` searches the projects). **review and add** (`Enter`) runs the same review as the marketplace, on the Claude Code account outside a closed group that used the least of its five hours, and the window shows whether it was added or why not. **refuse** (`Esc`) adds nothing. Closing the window during the review refuses it too: what the review adds meanwhile is taken out again. For a session of an account in a closed group, the window offers only the places that account gets: **all sessions** and the projects reserved to it. The session waits for the answer and is told what became of it; it only gets what was added once it starts again. Several requests are shown one after the other, the oldest first. A request whose session stopped waiting (it was interrupted, or ended) leaves the window by itself. kindric lets a call of its server run a day (`timeout` for Claude Code, `tool_timeout_sec` for Codex); OpenCode stops it after 12 h whatever it is told, and `add` gives up a minute before. Claude Code does not ask before `search` and `add` run: the window is where you decide.

### A session shows a page to change

To rework a screen of any project, ask a session for a version of it you can change. The session writes it as an HTML page, with the project's real look, and calls the `edit_page` tool of [kindric's MCP server](messages.md#the-tools). kindric opens the page in its own window, and the session waits without using tokens.

`F2` goes between two modes:

- **edit**: a click selects an element. On the right, change its text, colors (those of the page are offered), text size, width, height, padding, margin and gap, or write a comment for the session. In a size, `Up` and `Down` add or remove 1, 10 with `Shift`. A double click goes to the text.
- **use**: the page works as it is, to open a menu or a tab before changing it.

| Key | Effect |
| --- | --- |
| `Left`, `Right` | Move the selected element before or after its neighbour |
| `Delete` | Remove it |
| `Ctrl+Z` | Undo the last change |
| `Esc` | Leave the field, then the selection, then the window |

The list of changes is what the session will read. **send** gives it to the session, which makes the changes in its page and shows it again. **approve** ends the loop, with the last changes if there are some: the session then brings the page into the project's real code. Closing the window with changes not sent asks first.

kindric changes no file itself. The page runs in a sandboxed frame, as the [HTML artifacts](#artifacts) do: no network, no access to kindric. An element moves among its neighbours only, it is not placed freely. For an account of a closed group, `edit_page` refuses a page from a folder the account may not read.

Agents learn how to do all this from the skill `kindric-page`, written at each start beside `kindric-ui` (see [Arranging the page](#arranging-the-page)).

## Agents

`F6`, or its button at the bottom of the left column, opens the agents a session can hand a task to, in the place of the sessions: a column for all sessions, then one per project, and a card per agent. The line at the head of a column says which of Claude Code, Codex and OpenCode get its agents, and when Codex gets them only in a folder it trusts. **new agent**, or the `+` of a column, writes one; a click on a card opens it. `Esc` goes back to the columns, then to the sessions; a session chosen in the left column does too. An agent of all sessions goes to all three, except to an OpenCode account that shares your own folder of OpenCode agents (`~/.config/opencode/agent`): kindric does not write there. The search at the top keeps the agents whose name, place or description holds every word typed.

The columns are **all sessions**, then each project of the memory, with its first folder (a project without one gives its agents to no session). A card per agent gives its name, its model, what it may do and the start of its description. A column of a project says which agents of all sessions it gets too: those it does not give its own of, by having one of the same name, as the cards say. Drag a card onto another column, or pick **move to …** in its `⋯`, to move the agent there: it is written in the new place, every field kept, and taken out of the first one; a place that already has an agent of that name refuses it. **remove**, in the `⋯`, takes the agent out after a second click. A click on a card opens its agent in **write**; **+ add here**, under a column, opens a new agent for that place.

A project's column also shows the agents put by hand or by a session in its folder, in `.claude/agents/`, `.codex/agents/` or `.opencode/agent/`, marked **in the folder**, with the folder and the one tool that gets them (Codex once it trusts the folder); kindric's own links there are not shown. **take into kindric**, after a second click, moves such an agent into kindric's agents of the project: a Claude Code file is kept as it is, a Codex or OpenCode one is written in Claude Code's format, then the file in the folder is removed, and all three tools get the agent from their next start. A name kindric already has in that project refuses it: rename one first. Under a place, **also from mods:** names the agents its mods give it; they are read only. The agents built into Claude Code are not listed.

An agent opened shows on the left: its name, where it goes, its model (**same as the session**, or `sonnet`, `opus`, `haiku`, `fable`; a model written by hand in the file stays, « as written »), its description, which tells a session when to call it, what it may do (**reads only**, **edits files**, **runs commands**, or **every tool**; the tools behind each are written below), and its instructions. On the right, who gets it in words, then the checks, which run as you type: a name that is not free there, or a description missing or too short to say when to call it, stops the saving (in red, with `!`); the notes say what Codex does with it (an agent that reads only runs in Codex's read-only sandbox, any other list of tools is not carried) and which fields only Claude Code reads: the model is one, as Codex and OpenCode name their models otherwise. **add** or **save** writes `<name>.md` in Claude Code's format in `global/agents/` or `projects/<zone>/agents/` of kindric-accounts' configuration, keeping the fields of its header the page does not show (`color`…); **same as the session** writes no `model`. Changing where it goes moves it, as in **manage**. **remove** takes it out after a second click. Sessions get each change from their next start.

**try it**, under the checks, takes a few typical requests, one per line, and asks which agent a session would hand each to: kindric gives haiku the list of agents as Claude Code's Agent tool shows them (Claude Code's own agents, those of all sessions and of the project, the agent being written in place of its saved version), with no tool at all, so nothing runs. Each request then says the agent chosen, in green when it is the one being written, in red when another one or none would get it. It runs on the Claude Code account outside a closed group that used the least of its five hours, and costs about a cent (0.0098 $ for two requests, measured); the line below says the account and the cost. It is a signal, not a proof: the model of your sessions may choose otherwise. The requests stay while kindric runs.

`Esc` goes back one level: a `⋯` open closes, an agent comes back to the columns (with changes not saved, the first `Esc` says so and the second leaves them), and the columns go back to the sessions.

## Workflows

`F7` opens the workflows: blueprints of agents and tools that kindric runs for you in a worktree of the project, the runs going and the last 30 days, with the editor and its helper. See [Workflows](workflows.md).

## Shortcuts

| Key | Effect |
| --- | --- |
| **Sessions** | |
| `Ctrl+N` | Start a new session |
| `Ctrl+P` | Find a session of this tab |
| `Ctrl+Shift+F` | Search what was said in the sessions of this tab |
| `Alt+1` … `Alt+9` | Open chip n of the bar |
| `Alt+H` / `Alt+L` | Open the previous / next chip (wraps around, skips sessions in another terminal) |
| `F2` | Give a short name |
| `Ctrl+Shift+K` | Stop and hide (`Ctrl+P` brings it back) |
| `Ctrl+Shift+M` | Read its messages |
| `Ctrl+Shift+G` | Files it changed |
| `Ctrl+T` | Show or hide its terminal |
| `Ctrl+Alt+F` | Show or hide its files |
| `Ctrl+Shift+R` | Show or hide its pull request |
| `Ctrl+Shift+Y` | You are away: it keeps working until then |
| **Panes** | |
| `Ctrl+Shift+D` | Split the pane |
| `Ctrl+Shift+W` | Close the pane (the session keeps running) |
| `Ctrl+H` / `Ctrl+L` | Previous / next pane |
| `Ctrl+Shift+C` | Copy the selection |
| `Ctrl+Shift+V` | Paste text |
| `Ctrl+C` (Windows; on Linux in a terminal) | Copy the selection, else interrupt |
| `Ctrl+V` (Windows; on Linux in a terminal) | Paste text, else the image on Windows |
| **Tabs** | |
| `Ctrl+Shift+T` | Add a project |
| `Ctrl+Shift+X` | Remove this project (its sessions keep running) |
| `Ctrl+Shift+H` / `Ctrl+Shift+L` | Previous / next tab |
| `Ctrl+Shift+1` … `Ctrl+Shift+9` | Tab n |
| `Ctrl+Shift+0` | Control center |
| **App** | |
| `Ctrl+Shift+A` | Artifacts of the session, or of this project when the pane is empty |
| `Ctrl+Shift+B` | Worktrees of this project |
| `Ctrl+Shift+O` | Atlas of the memory |
| `F3` | Usage: weekly limits, tokens by project and session |
| `F4` | Stats: big numbers, graphs, records |
| `F5` | Groups and projects: what kindric gives a session |
| `F6` | The agents page: where each goes, and write them |
| `F7` | The [workflows](workflows.md) page: runs going, blueprints, the last 30 days |
| `Ctrl+Shift+S` | Hide the column of sessions, or show it |
| `Ctrl+,` | Settings: accounts, memory, sessions, shortcuts |
| `Ctrl+Shift+E` | Next theme |
| `Ctrl+Alt+E` | Next theme of this project, then kindric's again |
| `F1` | Setup checklist and these shortcuts |

Unlike the terminal interface, the number of a session changes with its state: `Alt+1` is always the session that needs you most.

**On macOS**, `Cmd` replaces `Ctrl` everywhere (`Cmd+N`, `Cmd+Shift+T`…), so all `Ctrl` keys go to the terminal. Copy and paste are `Cmd+C` and `Cmd+V`. Previous / next pane are `Cmd+[` and `Cmd+]`, since `Cmd+H` hides the app.

## Settings

`Ctrl+,` opens the settings with the cursor in a search field: type to find a setting in every category, or pick a category on the left (Up and Down from the search). Escape empties the search, then closes.

The accounts section lists the accounts of kindric-accounts: logged in or not, plan or where the model comes from, running sessions, isolated. **add** creates an account. Its **model from** says where: a Claude login (Claude Code's login then opens in a window of the app), an Anthropic API key, OpenRouter, Ollama on this computer (its model is picked among those installed) or another gateway (its address), **codex**: the account runs OpenAI's Codex instead of Claude Code, and Codex's login opens in a window of the app, or **opencode**: the account runs OpenCode, whose login asks which provider to use. Each asks for what it needs: a model, a key. **set key** and **change key** give such an account its key, which kindric-accounts keeps (see [How it works](how-it-works.md)). **log in** opens the login of a Claude account that is logged out, or of a Codex or OpenCode account. **remove** takes an account off the list after you confirm; its folder stays on disk.

The memory section sets the size above which a session is warned about the memory it opens at startup: 30 KB by default. It is a warning, nothing is cut. The value is kept in `~/.config/kindric-accounts/memory-warning`. **open the memory atlas**, or `Ctrl+Shift+O` from anywhere, draws the memory of kindric (`~/.kindric/memory`) in 3D: each project is a system around its status, each file a planet (an `INDEX.md` lists notes and is not one). A project of more than 30 notes is a galaxy of systems of 24 notes at most: its decisions in order, its knowledge and its other notes a system per folder. A galaxy grows with its systems, its gas too, the biggest project has a side of its own, and the whole memory opens framed at once. What is wrong in the memory is counted under the title; on the map, the whole memory shows how many problems each project has under its name, and the rings show once inside a project. **broken** (red) is what the files prove: a link `[[…]]` to no note (links written in decisions are left alone, they are never edited), a line of an `INDEX.md` naming a missing file, a note its `INDEX.md` does not name (the nearest `INDEX.md` going up its folders, the project's last; a folder's own `INDEX.md` must have its folder named in the project's), a `supersedes` naming a missing file, a status note pointing into the folder of a session job that was deleted. **to check** (orange) is a suspicion, with its reason: a status note not written to for more than 7 days while its project took decisions, a status note citing a path of the home folder that is no longer there, a note over 20 KB, a lesson given again (a line of a project's lessons that carries one more date, or says « Récidive »). A lesson set aside comes back once it is given again: its new date makes it a new problem. Notes under `status/archive/` are not checked. Once the problems are read, the sound notes go dim. **sort them, a note at a time**, under the title, opens the **triage** on the first note. The triage shows one card per note, in the middle, the sky dimmed behind: what is wrong with the note (several problems of a kind said once, « cites 4 paths no longer there »), the lines in question cut around the wrong part, which is marked, or the first lines of the note when no line is in question, and an advice: the first action that repairs it, else setting it aside. Each action has its key, written on its button: `P` put away, `R` pick the right note (then `1` to `9`), `U` remove the link, `N` not a problem (every problem of the card), `O` the whole note in the reader (`Esc` comes back to the card), `Enter` the advised action, `→` and `←` the next and previous cards, `Esc` back to the sky. Once something is done, the card stays while the note still has a problem, else the one that took its place opens, and what was done is said at the bottom. The filters at the top keep one kind of problem, with its count. **fix them all with Claude** (`A`), at the top, asks whether one session should fix the problems (those of the filter, or all of them): `Enter` opens the form of a new session in the memory's folder and, once it runs, gives it the list with how to fix each kind (put away the status notes that are over, split the long notes keeping every fact, repair or remove the dead links and paths), never to change a decision nor a note of yours, and to say what it did; `Esc` cancels. A note read from the map offers the same actions under each problem; once one is dealt with, the next problem opens in the reader. **put away** moves a status note to its project's `status/archive/`, takes the lines that name it alone out of its `INDEX.md` and adds one line for the archive folder (or for the note, when `status/archive/` has its own `INDEX.md`), so that sessions no longer load it and it stays indexed. **remove the link** turns a dead link into text (its alias, else its target); **pick the right note** lists the notes named like the link's last part and points the link to the one you pick, its alias kept. **not a problem** sets the problem aside: it is no longer listed, and kindric keeps that in `memory-dismissed.json` of its data folder, not in the memory; the cartouche counts what was set aside. kindric never changes a decision, nor a note written by you (no header, or `author: human`). Each planet is drawn in 3D: its kind (rocky, ocean, gas giant, ice, lava, and others), colors and ring come from its path, so a file always looks the same; each is lit by its own sun as it goes round (full behind it, a crescent before it) and turns on an axis that stays put, its ring opening and closing as you turn around it. The grey rock and the red planet are drawn in 3D too. Without WebGL2 the planets are drawn flat as before. A red planet with a pulsing ring holds a lesson given again that is still listed, a grey rock a file its `INDEX.md` does not name. **? legend**, at the bottom right, unfolds what each mark means. Drag to turn, pinch or use the wheel to go in and out, type to search. A click goes one level down, from the whole memory to a project, a system, then a planet to read; `Esc` comes back up. A grey rock you read offers **not in INDEX.md: add it**: its line, `- <path from that index's folder> : <description>`, is added at the end of the `INDEX.md` that must name it, the rest of the file left as it is. A small green moon goes around a file a session read or wrote in the last day, and its reader says which session (its title, or the start of its id), which account, whether an agent it started did it, and when it last read or wrote it. kindric finds that in the transcripts of Claude Code accounts that are not isolated: a tool that names the file (`Read`, `Write`, `Edit`), or a shell command that names it with its full path or `~/` (after `>`, `tee` or `sed -i` it writes it). A path relative to a folder the command went into is not seen.

The sessions section purges the sessions idle for more than 31 or 7 days, hidden or not. kindric first says how many will go, by account, and asks to confirm. Each one is removed with `claude rm`: it leaves kindric, its conversation stays in `claude --resume`. A session that works or asks you something stays, and so does one whose last activity is unknown. When Claude Code refuses one, the reason it gives is shown under the button.

The shortcuts section changes the key of an action: press **change**, then the new keys. A key needs Ctrl or Alt (F1 to F12 alone are fine), and one already taken is refused with the name of its action. **reset** gives the action its own key back. Changed keys are kept in `settings.json`.

## Updates

When kindric was installed by the installer (a release), it asks GitHub at startup, then every 30 minutes, for the releases newer than its own, pre-releases left out: a badge **↑ 2** then shows beside the app's name, and a click lists them, the newest first. **update** (or Enter) downloads the installer of the newest one and runs it, as you would run it again by hand: it checks the download, replaces the programs where they are (on Windows, a running program is set aside, since it cannot be replaced) and starts the workflows' service again. An installer that fails replaces nothing, and the end of what it said shows in the list. Then **↻ restart** and **restart now** work as below. GitHub answers 60 questions an hour to an address without an account, which the checks stay far under; no network, or GitHub refusing: no badge, and the reason is in the tooltip of the app's name.

When kindric was built from a git copy (`cargo install --path …`), it knows the commit and the copy it was built from, its main checkout even when it was built from a worktree. At startup, then every 30 minutes, it fetches `origin main` in that copy (git never asks for a password) and counts what `main` has that this build lacks: a badge **↑ 3** then shows beside the app's name. A click lists the changes, the newest first: a pull request with its number and title, a commit pushed to `main` with its title. Nothing to show, or no check possible (no network, the copy gone, a build from an archive): no badge, and the reason is in the tooltip of the app's name.

**update** (or Enter) in that list installs them. kindric brings `main` of the copy forward (`git fetch`, then `git merge --ff-only`, whatever your `pull.rebase`); it refuses when the copy is on another branch, and gives git's own words when a file not committed is in the way. It then builds kindric-accounts, kindric and kindric-desktop in one `cargo build --release --locked`, in the copy's `target/` (what was built before is used again, and what the three share is built once). Only once all three are built are they put in place of those in the folder of the running kindric-desktop (`~/.cargo/bin` after `cargo install`): a build that fails replaces nothing, and its error shows in the list. The step under way shows meanwhile; Escape closes the list, not the work. Once installed, the badge says **↻ restart**: the running window keeps the old code until kindric starts again. **restart now** (or Enter) in the list closes the window and starts the new kindric-desktop with the same arguments. The new window first waits for the old one to be gone, at most 15 seconds, so that it finds the tabs as they were left and can show every session again; the sessions themselves go on running meanwhile, as when the window is closed. On Windows, the old programs set aside during the update are removed then.

## Themes

`Ctrl+Shift+E` cycles through **ink** (the default: black and white, red for what waits), **paper** (light) and **graphite**. The choice is kept in `settings.json`; one kept under **ember**, the old default, gives ink.

A project can have a theme of its own: `Ctrl+Alt+E`, in its tab, goes through the themes, then back to kindric's. The panes of its sessions show in it, wherever they are open; the rest of the window keeps kindric's theme. The choice is kept in `projects.json`.

A `theme.json` next to the mailbox adds a **custom** theme: ink with the colors it names.

```json
{"background": "#101010", "active": "#c04020"}
```

Names are the color variables at the top of `crates/desktop/ui/style.css`, without `--`. Only `#rgb`, `#rrggbb` and `#rrggbbaa` values are taken. `faint` colors the marks of sessions at rest, `faint-text` the quiet text; a file that names `faint` without `faint-text` uses its `faint` for both. The file is read again each time the theme is chosen.

Claude Code draws for the background of the theme. kindric writes Claude Code themes in `~/.claude/themes`: `kindric.json`, and one per project (`kindric-` and 8 characters), light or dark after the terminal color of the theme they show in, in the variant you chose for Claude Code (daltonized, ANSI colors only). The sessions kindric starts use the theme of their project, else `kindric`, and Claude Code reloads it when the theme changes, without a restart. Sessions started before this version, or outside kindric, keep your own Claude Code theme.

## Arranging the page

A `ui.json` in kindric's data folder (see [Files kept by the app](#files-kept-by-the-app)) changes which pieces of the page show and where. You write it, or ask an agent to: kindric only reads it. It applies at once when the file is saved, removed or replaced, and again at each start.

```json
{
  "bar": {
    "overview": {"shown": false},
    "foot": {"order": 0}
  }
}
```

This takes the overview's line out of the bar and puts the buttons of its foot at the top. The overview is still there: `Ctrl+Shift+0` shows it.

The file names a zone, then its pieces. The zones are `bar` (the column of sessions), `overview` (the overview page), `overview-head` (its head: title, limits, projects, what it counts, buttons), `overview-row` (the row of a session), `pane` (each terminal's pane), `pane-head` (the line above a terminal), `bar-tab` and `bar-chip` (what a project of the menu and a session's chip show), `session-views` (the lines under a session a pane shows: `session`, `terminal`, `files`), `welcome` and `quick` (the screens to get started and to start a session), `tip` (the box over a chip), and in the windows `windows` (their titles and lines of keys), `settings` (its categories), `groups` (the views of the groups' page) and `atlas` (its cartouche and legend). A category of the settings or a view of the groups' page that is hidden is skipped by Up and Down, and by `F5`. The accounts of the settings, where a login is renewed, the window of `ui.js` and the lines where a window writes its errors are not pieces. The pieces of the bar, in the order they show without the file:

| Piece | What it is | Default order | Can hide |
| --- | --- | --- | --- |
| `brand` | The app's name, and the button that hides the column | 1 | yes |
| `overview` | The **overview** line, with the number of sessions that need you | 2 | yes |
| `tabs` | The project shown, and the menu that chooses another | 3 | yes |
| `find` | **find a session**, and the button that starts one | 4 | yes |
| `chips` | The sessions of the project shown | 5 | yes |
| `workflows` | How many workflows run, while some do | 6 | yes |
| `update` | The `↑ N` badge, when there is an update | 7 | yes |
| `status` | The notices and errors of the app | 8 | no |
| `foot` | The buttons of usage, stats, agents, workflows, atlas and settings | 9 | yes |

Each piece takes:

- `shown`: `true` or `false`. A hidden piece still works by its keys.
- `order`: a whole number from -99 to 99, its place among the pieces of its zone. Pieces go from the lowest to the highest; two with the same number keep their default order. The pieces of a row keep their place (a column each, so that rows stay aligned): they can only hide, and their column stays empty.

```json
{
  "overview-row": {"account": {"shown": false}},
  "overview-head": {"limits": {"shown": false}, "projects": {"order": 0}}
}
```

This takes the account out of each row, hides the accounts' limits from the head and puts the projects first.

The whole list, every piece of every zone with what it takes, is in the skill `kindric-ui` (below), written from the same list kindric checks the file with.

A piece that tells you something waits for you or went wrong (`status`, the dots of projects and chips, the overview's count and its sessions with their questions) can move but never hide: an agent writes `ui.json` without you seeing it, and a hidden question would leave a session waiting unseen. A file that hides one is refused. The questions and permissions of a session, and the dot of its row, are not pieces at all. Only an approved [`ui.js`](#adding-to-the-page) can change them.

A piece you do not name keeps its default. Remove a line, or the whole file, to get the default back. kindric turns the file into style rules, so the pieces drawn again later follow it too.

Agents learn all this from the skill `kindric-ui`, which kindric writes at each start in `~/.claude/skills/kindric-ui/` (Claude Code) and `~/.agents/skills/kindric-ui/` (Codex, and OpenCode, whose code reads that folder too). It gives the path of `ui.json` on this computer and the pieces of this version, taken from the same list kindric checks the file with. A `kindric-ui` folder that kindric did not write is left as it is, and kindric says so at start.

A file kindric cannot read changes nothing: the page stays as it was, and a notice at the top right says what is wrong and lists the names it knows (`ui.json: unknown piece of bar "overveiw" (known: brand, overview, tabs, find, chips, workflows, update, status, foot)`). When the file is taken, the notice says `ui.json applied`.

### Adding to the page

What `ui.json` cannot do goes in a `ui.js` next to it: a JavaScript module that kindric runs in its main window, with all of it (the page's elements, and every command of kindric through `window.__TAURI__.core.invoke`: it can read your sessions and type in them). kindric's element ids and commands are not a promised interface: an update may break the file. Prefer `ui.json` when it does what you want.

kindric never runs a `ui.js` you have not seen. When the file appears or changes, a window shows its text: **run it** runs this version, **not now** leaves it until the file changes again (Escape too). kindric keeps the version you approved in `ui-approved.js` and runs that one at each start, as long as `ui.js` is there. A module cannot be taken back once it ran: a version approved while another one runs starts at kindric's next start, and a `ui.js` removed runs nothing from the next start. Removing it also takes its approval away: written again, even the same, it is shown first.

The file is served alone (it cannot import other files) and has no network. Set styles with `element.style` or a `<style>` tag. If it fails to load, a notice at the top right says why. The skill `kindric-ui` tells agents the same.

This guards against a change you did not expect, not against a program that means harm: anything that can write `ui.js` can also write `ui-approved.js`, and a `ui.js` that already runs can approve the next one itself, as it reaches all of kindric.

## Files kept by the app

All in kindric's data folder, next to the mailbox: `~/.local/share/kindric/` on Linux and macOS (`$XDG_DATA_HOME/kindric/` if set), `%APPDATA%\kindric\` on Windows.

| File | Holds |
| --- | --- |
| `projects.json` | Projects, the account last used in each, and their theme |
| `workspace.json` | The tab you left and the session of each tab's active pane |
| `sessions.json` | Short names and hidden sessions |
| `settings.json` | The theme and the shortcuts you changed |
| `stats.json`, `stats-gone.json` | What [Usage](#usage) and [Stats](#stats) read of the transcripts, and the figures of those gone |
| `theme.json` | Your custom theme, if you write one |
| `ui.json` | How you arranged the page, if you write one (see [Arranging the page](#arranging-the-page)) |
| `ui.js` | Your additions to the page, if you write one (see [Adding to the page](#adding-to-the-page)) |
| `ui-approved.js` | The version of `ui.js` you approved: the one that runs |
| `artifacts/<project>/` | The files sessions kept (`user/`, `claude/`), and `origins.json`: the session that kept each one, followed when the artifacts window moves it |
| `closed-artifacts/<group>/<project>/` | The same for the sessions of a closed group, the one place of kindric's data they may read |
| `starts/` | The state of each session's repository when it started, for [Changed files](#changed-files) |
| `overview/` | The questions sessions ask you in the control center, and your answers |
| `away/` | Until when you are away from each session |
| `wait/` | The latest wait of each session for a message that wakes it |
| `attached/` | One lock per session shown, so that two kindric windows never show the same one |
| `mailbox/` | The messages, see [Messages](messages.md#storage) |
| `flows/` | The blueprints and runs of the workflows, see [Workflows](workflows.md#files) |

## Signal

`kindric-desktop signal on` covers the edges of the screens with a light haze of the theme's colour, over every window, with a short message at the top: "Claude borrows a window, hands off for a second", in English, French, Spanish, German, Italian or Portuguese after the system's language. `--message "…"` shows another text. Clicks and keys go through it. `kindric-desktop signal off` removes it. A skill calls it before it takes a window away for a moment, so you know not to touch anything.

- `on` returns once the haze shows. Called again, it keeps the haze up.
- The haze goes by itself 10 seconds after the last `on`, so a skill that fails cannot leave it up.
- `off` with no haze shown does nothing. Both exit with 0; an error exits with 1.
- It needs Wayland with the layer shell (Hyprland, Sway, KDE). Elsewhere, `on` says it is not available and exits with 1. Virtual screens (`HEADLESS-…`) stay bare.

## Codex accounts

A Codex account (added in the settings with **model from** set to codex, or with `kindric-accounts add <name> --agent codex` then `kindric-accounts run <name> login`) shows its sessions next to those of Claude Code:

- In the bar, the control center and `Ctrl+P`, with their state. A session waiting for an approval carries the `?`: the control center shows the command or the change it asks for, with **allow** and **deny** (`a` and `d`); its pane asks too.
- In a pane: the Codex TUI joins the session, in its folder. Closing the pane leaves the session, and a turn it runs, going.
- `Ctrl+N` on a Codex account starts a Codex session in the folder.
- A message typed in the control center reaches the session as yours: Codex starts a turn with it as soon as the session is free.
- `Ctrl+Shift+K` stops the turn running and hides the session. The purge of the settings archives a Codex session: `codex unarchive <id>` brings it back.
- Its sessions send and read messages and keep files, like those of Claude Code: kindric-accounts gives the account kindric's MCP server. A message sent with `wake` waits for its next prompt or tool.
- Away mode (`Ctrl+Shift+Y`) works as for Claude Code: the session keeps working until then.
- The control center shows its last steps, how full its context is and the images its last turn names, and its pane head says what it does now, as for Claude Code.
- `kindric ask` works from its sandbox: kindric-accounts lets Codex write in kindric's overview folder.

Not yet: answering a question of the model in the control center, and its task list. How it works: [Codex accounts](how-it-works.md#codex-accounts).

## OpenCode accounts

An OpenCode account is added in the settings with **model from** set to opencode, or with `kindric-accounts add <name> --agent opencode`. Its login, `kindric-accounts run <name> auth login`, opens right after, and again with **log in**: OpenCode asks there which provider to use. An account that only uses Ollama on this computer can close it, OpenCode finds Ollama by itself. Its card says `opencode`. Its sessions show next to the others:

- In the bar, the control center and `Ctrl+P`, with their state. A session waiting for a permission or for an answer to a question of the model carries the `?`, and the control center shows what it asks: a command with **allow** and **deny**, a question with its choices, as for Claude Code. Allow lets it run once. A form of another kind is answered in the pane. A session at rest is paused, as in OpenCode nothing runs for it, except one kindric saw working since it started: that one stays in the bar, at rest, and its finished turn shows as for Claude Code.
- In a pane: the OpenCode TUI joins the session, in its folder. Closing the pane leaves the session, and a turn it runs, going.
- `Ctrl+N` on an OpenCode account starts an OpenCode session in the folder.
- A message typed in the control center reaches the session as yours: OpenCode starts a turn with it, or after the one running.
- `Ctrl+Shift+K` stops the turn running and hides the session. The purge of the settings archives an OpenCode session: OpenCode keeps it, archived, not deleted.
- Its sessions send and read messages and keep files: kindric-accounts gives the account kindric's MCP server. A message reaches a session at rest too, and wakes it up to read it.
- Away mode (`Ctrl+Shift+Y`): a session that comes to rest is told to keep working, as with Claude Code, but only while kindric is open, since kindric does it and not a hook. Its commands are not checked meanwhile: it asks for them as usual, and the control center answers.
- The control center shows its last steps, how full its context is and the images its last turn names, and its pane head says what it does now, as for Claude Code. They are read from its service, so only while it runs.

The sessions of an account live in its OpenCode service. kindric starts it when it does not run, and leaves it running: about 370 MB of memory per OpenCode account. `kindric-accounts run <name> service stop` stops it, until kindric needs it again.

Not yet: the limits of an OpenCode subscription (the head says `no limits` in its tooltip), and its task list. How it works: [OpenCode accounts](how-it-works.md#opencode-accounts).
