# Development

Read [CONTRIBUTING.md](../CONTRIBUTING.md) first.

## Workspace

| Crate | What it is |
| --- | --- |
| `crates/accounts` | kindric-accounts: a library and a binary, with its own version and [README](../crates/accounts/README.md) |
| `crates/core` | Accounts, sessions, messages and refresh, shared by every interface |
| `crates/flows` | The [workflows](workflows.md): blueprints, the check, runs, the engine, the nodes, the service and the helper |
| `crates/tui` | The terminal interface, the `kindric` binary |
| `crates/desktop` | The desktop interface, built with [Tauri](https://tauri.app) |

## Build and test

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
node --test crates/desktop/ui/*.test.js
cargo run -p kindric-desktop
```

On Linux the desktop interface needs WebKitGTK 4.1 (`webkit2gtk-4.1` on Arch, `libwebkit2gtk-4.1-dev` on Debian and Ubuntu).

The tests never start Claude Code and never touch your accounts. The JavaScript tests cover the parts of the page that need no browser (the bar's dots and lines, the launcher, the session finder, the control center, the welcome line, the usage and stats windows, the recap image, the atlas, the screen photos, the purge); they need only Node.

### End-to-end journeys

`crates/tui/tests/flows_e2e.rs` runs the workflows end to end: the real `kindric flow-service` and `kindric mcp`, in a home and data folders of their own, with git, a bare repository as the remote, a small HTTP server, and `crates/tui/examples/fake-tools.rs` copied as `claude` and `gh` first in `PATH`. It goes through every kind of node, a pull request opened, a session's finished turn, a stop, a service killed mid-step and started again, and the four tools of the sessions; it takes about a minute. `cargo test` builds the example first; alone, run `cargo build -p kindric --example fake-tools` before `cargo test -p kindric --test flows_e2e`. On Windows the service finds its folders in the user's profile whatever the environment says, so there the test runs only when `CI` is set. A failed run keeps its folders and says where: the service's log, the runs and the fake tools' calls (`fake/calls.jsonl`) are in them.

`tests/e2e/run.sh` runs the desktop app in a container (podman, rootless), on a screen that does not exist, driven through WebDriver, with a fake `claude` (`tests/e2e/bin/claude`). Each journey starts from nothing and leaves a screenshot and the app's trace in `/tmp/kindric-e2e-out`. A fake `xdg-open` beside it writes down what the app hands to the system instead of opening it. The first run builds the image (several minutes). The dependencies are compiled once, in a volume every checkout shares; each run compiles kindric's own crates again (about 20 s) and keeps its programs to itself, so two checkouts can run their journeys at the same time. Pass a journey name to run only it (`tests/e2e/run.sh SessionInTheBar`), `--rebuild` to build the image again. They are not part of CI, but for `WorkflowsPage`: CI runs it on Linux (job `workflows-page`), with the service of the workflows started by the journey; when it fails, its screenshot, trace and the service's log are in the artifacts of the run.

`E2E_SCRIPT=measure.py E2E_NO_TRACE=1 tests/e2e/run.sh` measures the app instead: start time, processor and memory while left alone with a working session, how many times it ran `claude`, the size of the programs. Compare two branches with it, never with a timer by hand.

## CI and releases

- At every push to `main`, every pull request, and on demand (`gh workflow run CI --ref <branch>`), CI runs clippy and the tests on Linux, macOS and Windows, and the JavaScript tests on Linux.
- It also runs kindric-accounts' command-line tests (`crates/accounts/tests.sh`, Linux) and smoke tests (macOS, Windows).
- It tests the installers on Linux, macOS and Windows: `packaging/ci/test-install.sh` and `test-install.ps1` pack an archive, serve it on localhost and install, update and uninstall from it in a home of their own.
- It opens the app on the macOS and Windows runners' screens (`packaging/ci/open-app.sh`, `open-app.ps1`): it waits for the page to be ready in `trace.log`, and keeps a screenshot with the run (`app-screen-<target>`).
- A `v*` tag publishes the release, for five targets: an archive of the three programs per target (`packaging/package.sh`; on macOS the app is a `kindric.app`), `install.sh`, `install.ps1`, their `SHA256SUMS`, and kindric-accounts alone, as [its README](../crates/accounts/README.md#installation) installs it. Linux is built on Ubuntu 22.04, for its older glibc.

## The desktop page

The page in `crates/desktop/ui/` has no build step.

- Each module of the page is a plain ES module. Those that need no browser have a `.test.js` beside them.
- [xterm.js](https://xtermjs.org) 6.0.0 and its fit (0.11.0), WebGL (0.19.0), Unicode 11 (0.9.0) and serialize (0.14.0) addons are copied from npm into `ui/vendor/`, each with its MIT license. Unicode 11 gives emojis two cells, as Claude Code counts them in its tables. Serialize turns a pane's screen into terminal sequences, kept to show while its session attaches again; its npm package has no license file, so `LICENSE.addon-serialize` is the xterm.js MIT license with the copyright line of the addon's source.
- The font, [JetBrains Mono](https://www.jetbrains.com/lp/mono/) 2.304 (regular and bold, from the official release), sits next to them with its OFL license, so the app looks the same on every system.
- Colors and font are CSS variables at the top of `style.css`. Themes only replace those variables.
- What Rust sends the page often, terminal output and the list of sessions, goes through `src/outbox.rs`. Rust rings the page with a script that is always the same, and the page takes what waits with the command `take_outbox`. A Tauri channel or `app.emit` runs a new script in the page for each message, and WebKitGTK keeps memory for every new script it runs: the page grew by megabytes a minute that way. Send nothing frequent through them.
- The CSP in `tauri.conf.json` must allow `ipc:` and `http://ipc.localhost` in `connect-src`. Without them Tauri cannot fetch its commands and answers each one with a new script as well. A test in `src/page.rs` checks it.

## Tracing delays

Start the desktop interface with `KINDRIC_TRACE=1` to find where a delay comes from. It writes `trace.log` in kindric's data folder, started over at each launch.

Each line is one timing: time since launch, what, how long. It covers every command, the first output of an attached session, `claude agents --json` per account, each published list, and in the page each shortcut, chip click, render and first output shown.

## Icon

The icon is drawn in `crates/desktop/icons/icon.svg`. After changing it, regenerate the PNG and the Windows ICO (needs librsvg and ImageMagick):

```sh
cd crates/desktop/icons
rsvg-convert -w 256 -h 256 icon.svg -o icon.png
for s in 16 24 32 48 64 256; do rsvg-convert -w $s -h $s icon.svg -o /tmp/icon-$s.png; done
magick /tmp/icon-{16,24,32,48,64,256}.png icon.ico
```
