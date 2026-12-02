#!/usr/bin/env bash
# Smoke test of a built binary, for systems where tests.sh cannot run (macOS: no GNU
# stat, BSD script). Temporary HOME, fake claude, no real account, no network.
# Usage: ci/smoke.sh <path to kindric-accounts>
set -euo pipefail

bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export HOME="$root/home"
unset XDG_CONFIG_HOME XDG_DATA_HOME
mkdir -p "$HOME/.claude/skills" "$root/bin"
printf '# shared\n' >"$HOME/.claude/CLAUDE.md"
cat >"$root/bin/claude" <<'EOF'
#!/bin/sh
printf 'CONFIG=%s\nAPIKEY=%s\nARGS=%s\n' "$CLAUDE_CONFIG_DIR" "${ANTHROPIC_API_KEY:-unset}" "$*"
EOF
chmod +x "$root/bin/claude"
# A kindric too old to run the messages server, in front of any real one: no --mcp-config.
printf '#!/bin/sh\nexit 2\n' >"$root/bin/kindric"
chmod +x "$root/bin/kindric"
export PATH="$root/bin:$PATH"

fail() {
	printf 'FAIL: %s\n' "$*"
	exit 1
}

"$bin" add ci1 >/dev/null
[ "$("$bin" list --json)" = '["ci1"]' ] || fail "list --json"
dir="$HOME/.local/share/kindric-accounts/ci1"
[ -L "$dir/skills" ] || fail "skills is not linked"
[ "$(cat "$dir/CLAUDE.md")" = '# shared' ] || fail "CLAUDE.md is not shared"
out=$(ANTHROPIC_API_KEY=secret "$bin" run ci1 --resume)
printf '%s\n' "$out" | grep -qx "CONFIG=$dir" || fail "wrong CLAUDE_CONFIG_DIR: $out"
printf '%s\n' "$out" | grep -qx 'APIKEY=unset' || fail "ANTHROPIC_API_KEY not removed: $out"
printf '%s\n' "$out" | grep -qxF "ARGS=--settings $HOME/.local/share/kindric-accounts/.shared-settings/ci1.json --resume" || fail "arguments not passed: $out"
"$bin" group remove all ci1 >/dev/null
"$bin" group create work --closed >/dev/null
"$bin" group add work ci1 >/dev/null
groups=$("$bin" groups --json)
case $groups in
'[{"name":"all","closed":false,"members":["default"]},{"name":"work","closed":true,"members":["ci1"]}]') ;;
*) fail "groups --json: $groups" ;;
esac
printf 'smoke test OK\n'
