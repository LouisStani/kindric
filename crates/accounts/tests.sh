#!/usr/bin/env bash
# Tests de kindric-accounts : HOME temporaire, faux claude.
# Aucun vrai compte, aucun identifiant, aucun réseau.

set -uo pipefail
# A permissive umask, so that only the tool itself can make its files private.
umask 022

SCRIPT=$(readlink -f -- "${CA_BIN:-$(dirname -- "$0")/../../target/release/kindric-accounts}")
TESTS=0
FAILURES=0

check() {
	local label="$1"
	shift
	TESTS=$((TESTS + 1))
	if "$@"; then
		printf 'ok   %s\n' "$label"
	else
		FAILURES=$((FAILURES + 1))
		printf 'FAIL %s\n' "$label"
	fi
}

setup() {
	SANDBOX=$(mktemp -d)
	export HOME="$SANDBOX/home"
	unset XDG_CONFIG_HOME XDG_DATA_HOME TERMINAL
	mkdir -p "$HOME/.claude/skills" "$SANDBOX/bin" "$SANDBOX/nobin"
	printf '# commun\n' >"$HOME/.claude/CLAUDE.md"
	printf '{}\n' >"$HOME/.claude/settings.json"
	cat >"$SANDBOX/bin/claude" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-} ${2:-}" == 'auth status' ]]; then
	[[ -f "$CLAUDE_CONFIG_DIR/.fake-broken" ]] && exit 2
	if [[ -n "${ANTHROPIC_API_KEY:-}" ]]; then
		printf '{\n  "loggedIn": true,\n  "authMethod": "api_key"\n}\n'
		exit 0
	fi
	if [[ -f "$CLAUDE_CONFIG_DIR/.fake-plan" ]]; then
		printf '{\n  "loggedIn": true,\n  "loginExpiresAt": "2030-01-02T03:04:05.678Z",\n  "subscriptionType": "%s"\n}\n' \
			"$(<"$CLAUDE_CONFIG_DIR/.fake-plan")"
		exit 0
	fi
	printf '{\n  "loggedIn": false\n}\n'
	exit 1
fi
printf 'CONFIG=%s\n' "$CLAUDE_CONFIG_DIR"
printf 'APIKEY=%s\n' "${ANTHROPIC_API_KEY:-unset}"
printf 'ARGS=%s\n' "$*"
EOF
	chmod +x "$SANDBOX/bin/claude"
	mkdir -p "$HOME/.codex/skills"
	printf '# codex commun\n' >"$HOME/.codex/AGENTS.md"
	cat >"$SANDBOX/bin/codex" <<'EOF'
#!/usr/bin/env bash
if [[ "${1:-} ${2:-}" == 'login status' ]]; then
	[[ -f "$CODEX_HOME/.fake-login" ]] && { echo 'Logged in using ChatGPT'; exit 0; }
	echo 'Not logged in'
	exit 1
fi
printf 'CODEX_HOME=%s\n' "$CODEX_HOME"
printf 'OPENAI=%s\n' "${OPENAI_API_KEY:-unset}"
printf 'ARGS=%s\n' "$*"
EOF
	chmod +x "$SANDBOX/bin/codex"
	mkdir -p "$HOME/.config/opencode/agents"
	printf '# opencode commun\n' >"$HOME/.config/opencode/AGENTS.md"
	cat >"$SANDBOX/bin/opencode" <<'EOF'
#!/usr/bin/env bash
case "$*" in
'service set port '*)
	mkdir -p "$XDG_CONFIG_HOME/opencode"
	printf '{\n  "port": %s\n}\n' "$4" >"$XDG_CONFIG_HOME/opencode/service.json"
	exit 0 ;;
'service status')
	[[ -f "$XDG_STATE_HOME/.fake-running" ]] && { echo 'http://127.0.0.1:49375'; exit 0; }
	echo stopped
	exit 0 ;;
'auth list --format json')
	[[ -f "$XDG_STATE_HOME/.fake-login" ]] && { echo '[{"id":"cred_1"}]'; exit 0; }
	echo '[]'
	exit 0 ;;
'api GET /api/session/active')
	echo '{"data":{"ses_a":{"type":"running"}}}'
	exit 0 ;;
esac
printf 'XDG_CONFIG_HOME=%s\n' "$XDG_CONFIG_HOME"
printf 'XDG_STATE_HOME=%s\n' "$XDG_STATE_HOME"
printf 'USER_CACHE=%s\n' "${KINDRIC_USER_XDG_CACHE_HOME:-unset}"
printf 'SESSION=%s\n' "${CLAUDE_CODE_SESSION_ID:-unset}"
printf 'ARGS=%s\n' "$*"
EOF
	chmod +x "$SANDBOX/bin/opencode"
	BASE_PATH="/usr/bin:/bin"
	export PATH="$SANDBOX/bin:$BASE_PATH"
}

ca() {
	"$SCRIPT" "$@"
}

data_dir() {
	printf '%s\n' "$HOME/.local/share/kindric-accounts/$1"
}

perm_of() {
	stat -c '%a' -- "$1"
}

# Types raw keys into the program, in a pseudo-terminal (no newline added).
with_keys() {
	local keys="$1"
	shift
	printf '%s' "$keys" | script -qec "$*" /dev/null
}

# Menu screen as text: opens the menu and quits it.
menu_screen() {
	with_keys $'quit\r' "$SCRIPT"
}

with_tty() {
	local input="$1"
	shift
	printf '%s\n' "$input" | script -qec "$*" /dev/null
}

test_list_empty() {
	check "list sans compte : stdout vide" test -z "$(ca list 2>/dev/null)"
	check "list sans compte : indication sur stderr" bash -c \
		'"$0" list 2>&1 >/dev/null | grep -q "No accounts"' "$SCRIPT"
	check "list --json sans compte : []" test "$(ca list --json)" = '[]'
	check "status --json sans compte : [] même sans claude" test \
		"$(PATH="$SANDBOX/nobin:$BASE_PATH" ca status --json)" = '[]'
}

test_add_and_list() {
	ca add pro1 >/dev/null
	ca add pro2 >/dev/null
	check "list --json : tableau JSON des noms" bash -c \
		'"$0" list --json | jq -e ". == [\"pro1\",\"pro2\"]" >/dev/null' "$SCRIPT"
	check "list refuse une option inconnue" bash -c '! "$0" list --tsv 2>/dev/null' "$SCRIPT"
	check "add crée le dossier en 700" test "$(perm_of "$(data_dir pro1)")" = 700
	check "dossier racine en 700" test "$(perm_of "$HOME/.local/share/kindric-accounts")" = 700
	check "list affiche les deux comptes" test "$(ca list)" = $'pro1\npro2'
	check "add refuse un doublon" bash -c '! "$0" add pro1 2>/dev/null' "$SCRIPT"
	check "add refuse un nom dangereux" bash -c '! "$0" add ../x 2>/dev/null' "$SCRIPT"
	check "add --help montre l'aide et ne crée rien" bash -c \
		'out=$("$0" add --help) && grep -q "kindric-accounts add" <<<"$out" && ! "$0" list | grep -q help' "$SCRIPT"
	check "add refuse un nom qui commence par un tiret" bash -c \
		'out=$("$0" add --agent 2>&1); status=$?; test "$status" -ne 0 && grep -q "start with a dash" <<<"$out"' "$SCRIPT"
	check "add refuse le nom réservé default" bash -c \
		'out=$("$0" add default 2>&1); status=$?; test "$status" -ne 0 && grep -q reserved <<<"$out"' "$SCRIPT"
	check "default refusé : ni listé ni créé" bash -c \
		'test "$("$0" list)" = "$(printf "pro1\npro2")" && test ! -e "$1"' "$SCRIPT" "$(data_dir default)"
	check "CLAUDE.md partagé par lien" test "$(readlink "$(data_dir pro1)/CLAUDE.md")" = "$HOME/.claude/CLAUDE.md"
	check "skills partagé par lien" test -L "$(data_dir pro1)/skills"
	check "settings.json non lié" test ! -e "$(data_dir pro1)/settings.json"
}

test_run() {
	local out
	out=$(ANTHROPIC_API_KEY=secret ca run pro2 --resume)
	check "run passe le bon CLAUDE_CONFIG_DIR" grep -qxF "CONFIG=$(data_dir pro2)" <<<"$out"
	check "run retire ANTHROPIC_API_KEY" grep -qx 'APIKEY=unset' <<<"$out"
	local own="$HOME/.local/share/kindric-accounts/.shared-settings/pro2.json"
	check "run charge les réglages du compte et passe les arguments" \
		grep -qxF "ARGS=--settings $own --plugin-dir $HOME/.config/kindric-accounts/groups/all --resume" <<<"$out"
	check "le groupe all est un plugin" json_true '.name == "all"' "$HOME/.config/kindric-accounts/groups/all/.claude-plugin/plugin.json"
	check "réglages du compte : la ligne d'état passe par kindric-accounts" \
		json_true '.statusLine.command | endswith("kindric-accounts\" statusline")' "$own"
	check "deux comptes, deux dossiers distincts" \
		test "$(ca run pro1 | sed -n '1p')" != "$(ca run pro2 | sed -n '1p')"
	mkdir -p "$HOME/.claude/agents"
	ca run pro1 >/dev/null
	check "run lie un dossier partagé apparu après add" test -L "$(data_dir pro1)/agents"
}

test_status() {
	local out
	printf 'pro\n' >"$(data_dir pro1)/.fake-plan"
	out=$(ca status)
	check "status : compte connecté avec son offre" grep -qE '^pro1 +logged in +pro$' <<<"$out"
	check "status : compte neuf déconnecté" grep -qE '^pro2 +logged out$' <<<"$out"
	out=$(ANTHROPIC_API_KEY=secret ca status)
	check "status retire ANTHROPIC_API_KEY" grep -qE '^pro2 +logged out$' <<<"$out"
	touch "$(data_dir pro2)/.fake-broken"
	out=$(ca status)
	check "status : erreur de claude = unknown" grep -qE '^pro2 +unknown$' <<<"$out"
	check "status --json : erreur de claude = unknown" bash -c \
		'"$0" status --json | jq -e ".[1].state == \"unknown\"" >/dev/null' "$SCRIPT"
	rm -- "$(data_dir pro2)/.fake-broken"
	check "status sans claude échoue" bash -c \
		'PATH=$1 "$0" status 2>&1 | grep -q "claude not found"' "$SCRIPT" "$SANDBOX/nobin:$BASE_PATH"
	check "status --json sans claude échoue" bash -c \
		'! PATH=$1 "$0" status --json >/dev/null 2>&1' "$SCRIPT" "$SANDBOX/nobin:$BASE_PATH"
	out=$(ca status --json)
	check "status --json : compte connecté complet" jq -e --arg d "$(data_dir pro1)" \
		'.[0] == {name: "pro1", state: "logged-in", sessions: 0, plan: "pro", dir: $d, isolated: false, login_expires: "2030-01-02T03:04:05.678Z", provider: "claude", model: null, agent: "claude-code"}' <<<"$out"
	check "status --json : compte déconnecté, offre null" jq -e --arg d "$(data_dir pro2)" \
		'.[1] == {name: "pro2", state: "logged-out", sessions: 0, plan: null, dir: $d, isolated: false, login_expires: null, provider: "claude", model: null, agent: "claude-code"}' <<<"$out"
	check "status refuse une option inconnue" bash -c '! "$0" status --tsv 2>/dev/null' "$SCRIPT"
}

test_status_json_escaping() {
	local weird="$SANDBOX/a\"b\\c"$'\t'"d" out
	XDG_DATA_HOME="$weird" XDG_CONFIG_HOME="$SANDBOX/cfg-weird" ca add esc >/dev/null
	out=$(XDG_DATA_HOME="$weird" XDG_CONFIG_HOME="$SANDBOX/cfg-weird" ca status --json)
	check "status --json échappe \" \\ et tabulation dans dir" \
		jq -e --arg d "$weird/kindric-accounts/esc" '.[0].dir == $d' <<<"$out"
}

test_sessions() {
	local out live other sessions
	sessions="$(data_dir pro1)/sessions"
	mkdir -p "$sessions" "$SANDBOX/proc"
	# A script, not a copy of sleep: some systems ship sleep as a multi-call coreutils
	# binary that refuses to run under another name. A script's process is named after
	# its file, so it shows up as "claude".
	cat >"$SANDBOX/proc/claude" <<'FAKE'
#!/bin/sh
trap 'kill "$child" 2>/dev/null; exit 0' TERM
sleep "$1" &
child=$!
wait "$child"
FAKE
	chmod +x "$SANDBOX/proc/claude"
	"$SANDBOX/proc/claude" 30 &
	live=$!
	sleep 30 &
	other=$!
	touch "$sessions/$live.json" "$sessions/$other.json" "$sessions/999999999.json"
	out=$(ca status)
	check "status compte seulement les sessions claude vivantes" \
		grep -qE '^pro1 +logged in +pro +1 active$' <<<"$out"
	check "status --json : sessions est un nombre" bash -c \
		'"$0" status --json | jq -e ".[0].sessions == 1" >/dev/null' "$SCRIPT"
	check "status : aucun compteur sans session" grep -qE '^pro2 +logged out$' <<<"$out"
	check "menu : sessions actives affichées" grep -qF 'pro1  logged in · pro · 1 active' <<<"$(menu_screen)"
	kill "$live" "$other"
	wait "$live" "$other" 2>/dev/null
	rm -rf -- "$sessions"
}

json_true() {
	jq -e "$1" "$2" >/dev/null
}

# Members of closed groups, one per line: the isolated accounts.
isolated_list() {
	ca groups --json | jq -r 'map(select(.closed) | .members[]) | .[]'
}

# Puts the account alone in a closed group of its name, then back in all.
ca_close() {
	ca group remove all "$1" >/dev/null && ca group create "$1" --closed >/dev/null && ca group add "$1" "$1" >/dev/null
}

ca_open() {
	ca group remove "$1" "$1" >/dev/null && ca group delete "$1" >/dev/null && ca group add all "$1" >/dev/null
}

test_shared_mcp() {
	local out shared="$HOME/.local/share/kindric-accounts/.shared-mcp"
	printf '{"mcpServers":{"alpha":{"type":"stdio","command":"a"},"both":{"type":"stdio","command":"other"}}}\n' \
		>"$(data_dir pro2)/.claude.json"
	printf '{"numStartups":1,"mcpServers":{"both":{"type":"stdio","command":"own"}},"projects":{"/p":{"mcpServers":{"proj":{"type":"stdio","command":"own"}}}}}\n' \
		>"$(data_dir pro1)/.claude.json"
	ca add pro4 >/dev/null
	printf '{"mcpServers":{"alpha":{"type":"stdio","command":"z"},"proj":{"type":"stdio","command":"z"}}}\n' \
		>"$(data_dir pro4)/.claude.json"
	out=$(ca run pro1 hello)
	check "run passe les MCP des autres comptes avec --mcp-config=" grep -qxF \
		"ARGS=--settings $HOME/.local/share/kindric-accounts/.shared-settings/pro1.json --mcp-config=$shared/pro1.json --plugin-dir $HOME/.config/kindric-accounts/groups/all hello" <<<"$out"
	check "MCP d'un autre compte partagé, le premier compte gagne" \
		json_true '.mcpServers.alpha.command == "a"' "$shared/pro1.json"
	check "MCP déjà présent dans le compte lancé non transmis" \
		json_true '.mcpServers | has("both") | not' "$shared/pro1.json"
	check "MCP lié à un projet du compte lancé non transmis" \
		json_true '.mcpServers | has("proj") | not' "$shared/pro1.json"
	check "fichier commun en 700" test "$(perm_of "$shared")" = 700
	printf '{"mcpServers": {' >"$(data_dir pro2)/.claude.json"
	out=$(ca run pro1 2>&1)
	check "compte au JSON cassé ignoré avec avertissement" grep -q 'pro2 skipped' <<<"$out"
	check "compte au JSON cassé : les autres restent partagés" \
		json_true '.mcpServers.alpha.command == "z"' "$shared/pro1.json"
	printf '{"mcpServers": {' >"$(data_dir pro1)/.claude.json"
	out=$(ca run pro1)
	check "JSON du compte lancé cassé : claude lancé sans --mcp-config" bash -c \
		'grep -q "^CONFIG=" <<<"$0" && ! grep -q -- --mcp-config <<<"$0"' "$out"
	printf '{}\n' >"$(data_dir pro1)/.claude.json"
	out=$(PATH="$SANDBOX/claude-only:$SANDBOX/sys" "$SCRIPT" run pro1)
	check "sans jq : MCP partagés quand même (plus besoin de jq)" \
		grep -qF -- "--mcp-config=$shared/pro1.json" <<<"$out"
	ca remove pro4 </dev/null >/dev/null
	rm -f -- "$(data_dir pro1)/.claude.json" "$(data_dir pro2)/.claude.json"
	out=$(ca run pro1)
	check "aucun MCP chez les autres : pas de --mcp-config" bash -c '! grep -q -- --mcp-config <<<"$0"' "$out"
}

test_isolation() {
	local out shared="$HOME/.local/share/kindric-accounts/.shared-mcp"
	ca add work >/dev/null
	printf '{"mcpServers":{"secret":{"type":"stdio","command":"w"}}}\n' >"$(data_dir work)/.claude.json"
	printf '{"mcpServers":{"perso":{"type":"stdio","command":"p"}}}\n' >"$(data_dir pro2)/.claude.json"
	ca run pro1 >/dev/null
	check "avant isolement : MCP de work partagé" json_true '.mcpServers | has("secret")' "$shared/pro1.json"
	check "group add sur compte inexistant échoue" bash -c '! "$0" group add all nope 2>/dev/null' "$SCRIPT"
	# The groups of the Codex and OpenCode tests are gone with their accounts: back to the files of 2.x.
	rm -f -- "$HOME/.config/kindric-accounts/groups.json"
	check "groups sans groups.json : rien d'écrit" bash -c \
		'"$0" groups >/dev/null && test ! -e "$HOME/.config/kindric-accounts/groups.json"' "$SCRIPT"
	ca_close default
	check "default dans un groupe fermé sans compte de ce nom" test "$(isolated_list)" = default
	ca_open default
	check "default rouvert" test -z "$(isolated_list)"
	ca_close work
	check "group add deux fois : pas de doublon" bash -c \
		'"$0" group add work work >/dev/null && test "$("$0" groups --json | jq -c "map(select(.name == \"work\") | .members)")" = "[[\"work\"]]"' "$SCRIPT"
	check "membre d'un groupe fermé refusé ailleurs" bash -c '! "$0" group add all work 2>/dev/null' "$SCRIPT"
	check "membres des groupes fermés" test "$(isolated_list)" = work
	check "groups.json en 600" test "$(perm_of "$HOME/.config/kindric-accounts/groups.json")" = 600
	ca run pro1 >/dev/null
	check "MCP d'un compte isolé jamais donné" json_true '.mcpServers | has("secret") | not' "$shared/pro1.json"
	check "MCP des autres comptes toujours partagés" json_true '.mcpServers | has("perso")' "$shared/pro1.json"
	out=$(ca run work)
	check "compte isolé lancé avec un fichier MCP" grep -qF -- "--mcp-config=$shared/work.json" <<<"$out"
	check "compte isolé ne reçoit aucun MCP" json_true '.mcpServers == {}' "$shared/work.json"
	local isolated_settings="$HOME/.local/share/kindric-accounts/.shared-settings/work.json"
	check "compte isolé lancé avec ses règles de lecture" grep -qF -- "--settings $isolated_settings" <<<"$out"
	check "règles : mémoire de kindric interdite" json_true \
		"$(printf '.permissions.deny | index("Read(/%s/.kindric/memory/**)") != null' "$HOME")" "$isolated_settings"
	check "règles : son propre dossier reste lisible" json_true \
		"$(printf '.permissions.deny | index("Read(/%s/**)") == null' "$(data_dir work)")" "$isolated_settings"
	check "règles : ~/CLAUDE.md exclu" json_true \
		"$(printf '.claudeMdExcludes | index("%s/CLAUDE.md") != null' "$HOME")" "$isolated_settings"
	mkdir -p "$HOME/.kindric/memory/global" "$HOME/.kindric/memory/setup"
	printf 'REGLE-GLOBALE\n' >"$HOME/.kindric/memory/global/regles.md"
	printf 'NOTE-MACHINE\n' >"$HOME/.kindric/memory/setup/machine.md"
	out=$(ca run work)
	local global_rules="${isolated_settings%.json}.md"
	check "compte isolé lancé avec global/" grep -qF -- "--append-system-prompt-file $global_rules" <<<"$out"
	check "global/ transmis" grep -qxF 'REGLE-GLOBALE' "$global_rules"
	out=$(ca run work attach 378ce649)
	check "compte isolé, sous-commande : réglages sans global/" bash -c \
		'grep -qF -- "--settings $1" <<<"$0" && ! grep -qF -- --append-system-prompt-file <<<"$0"' "$out" "$isolated_settings"
	check "setup/ non transmis" bash -c '! grep -qF NOTE-MACHINE "$0"' "$global_rules"
	local pro1_settings="$HOME/.local/share/kindric-accounts/.shared-settings/pro1.json"
	check "compte non isolé hors zone : fichier hors zone, sans règles de lecture" bash -c \
		'out=$("$0" run pro1); grep -qF -- startup-outside.md <<<"$out" && jq -e ".permissions.deny == null" "$1" >/dev/null' \
		"$SCRIPT" "$pro1_settings"
	rm -rf -- "$HOME/.kindric"
	check "compte non isolé : réglages partagés, sans règles" grep -qF -- \
		"--settings $pro1_settings" <<<"$(ca run pro1)"
	check "compte isolé : ses règles et la ligne d'état dans le même fichier" \
		json_true '(.permissions.deny | length > 0) and (.statusLine.command | endswith("statusline"))' "$isolated_settings"
	rm -f -- "$(data_dir pro2)/.claude.json"
	out=$(ca run pro1)
	check "plus rien à partager : ancien fichier vidé, pas réutilisé" bash -c \
		'jq -e ".mcpServers == {}" "$1" >/dev/null && ! grep -q -- --mcp-config <<<"$0"' "$out" "$shared/pro1.json"
	check "status --json : champ isolated" bash -c \
		'"$0" status --json | jq -e "map(select(.isolated) | .name) == [\"work\"]" >/dev/null' "$SCRIPT"
	check "status texte : isolated" bash -c '"$0" status | grep -qE "^work .*  isolated$"' "$SCRIPT"
	check "menu : compte isolé signalé" grep -qF 'work  logged out · isolated' <<<"$(menu_screen)"
	ca_open work
	check "groupe quitté : plus isolé" test -z "$(isolated_list)"
	check "open d'un groupe ouvert : sans effet" bash -c '"$0" group open all >/dev/null' "$SCRIPT"
	ca_close work
	ca remove work --delete-dir >/dev/null
	check "remove retire aussi des groupes" test -z "$(isolated_list)"
	ca group delete work >/dev/null
	rm -f -- "$(data_dir pro1)/.claude.json"
}

test_statusline() {
	local input='{"rate_limits":{"five_hour":{"used_percentage":34,"resets_at":4102444800},"seven_day":{"used_percentage":16,"resets_at":4102444800}}}'
	local usage_file="$HOME/.local/share/kindric-accounts/.usage/pro1.json"
	printf '{"statusLine":{"type":"command","command":"cat >/dev/null; printf mine"}}\n' >"$HOME/.claude/settings.json"
	local out
	out=$(printf '%s' "$input" | CLAUDE_CONFIG_DIR="$(data_dir pro1)" ca statusline)
	check "statusline affiche la ligne d'état de l'utilisateur" test "$out" = mine
	check "statusline note l'usage du compte" json_true '.five_hour.used_percentage == 34 and .seven_day.used_percentage == 16' "$usage_file"
	printf '%s' "$input" | CLAUDE_CONFIG_DIR="$(data_dir pro1)" ca statusline >/dev/null
	check "statusline garde l'historique, sans doublon des mêmes chiffres" test "$(wc -l <"$HOME/.local/share/kindric-accounts/.usage/history/pro1.jsonl")" -eq 1
	out=$(printf '%s' "$input" | CLAUDE_CONFIG_DIR="$SANDBOX/ailleurs/pro2" ca statusline)
	check "statusline : dossier hors comptes, rien noté" test ! -e "$HOME/.local/share/kindric-accounts/.usage/pro2.json"
	local cost='{"session_id":"s1","cost":{"total_cost_usd":0.012}}' costs="$HOME/.local/share/kindric-accounts/.usage/cost"
	printf '%s' "$cost" | CLAUDE_CONFIG_DIR="$(data_dir pro1)" ca statusline >/dev/null
	check "statusline : le coût d'un abonnement n'est pas noté" test ! -e "$costs/pro1.jsonl"
	printf '{"provider":"api"}' >"$(data_dir pro1)/kindric-provider.json"
	printf '%s' "$cost" | CLAUDE_CONFIG_DIR="$(data_dir pro1)" ca statusline >/dev/null
	check "statusline note le coût d'un compte à clé Anthropic" json_true '.session_id == "s1" and .total_usd == 0.012' "$costs/pro1.jsonl"
	rm -- "$(data_dir pro1)/kindric-provider.json"
	printf '{}\n' >"$HOME/.claude/settings.json"
}

test_memory() {
	local out memory="$HOME/.kindric/memory" project="$SANDBOX/api"
	local startup="$HOME/.local/share/kindric/startup/api.md"
	mkdir -p "$memory/global" "$memory/projets/api" "$project/src"
	printf 'REGLE\n' >"$memory/global/regles.md"
	printf -- '---\ndirectory: %s\n---\nREGLES-API\n' "$project" >"$memory/projets/api/claude.md"
	out=$(cd "$project/src" && ca run pro1)
	check "conversation dans une zone : mémoire passée" grep -qF -- "--append-system-prompt-file $startup" <<<"$out"
	check "zone : texte de démarrage écrit" grep -qxF REGLE "$startup"
	check "zone : CLAUDE.md dans le dossier déclaré" grep -qxF REGLES-API "$project/CLAUDE.md"
	check "zone : rien dans le sous-dossier de la session" test ! -e "$project/src/CLAUDE.md"
	out=$(cd "$project/src" && ca run pro1 -p "fix the readme")
	check "conversation avec prompt : mémoire passée" grep -qF -- "--append-system-prompt-file $startup" <<<"$out"
	out=$(cd "$project/src" && ca run pro1 attach 378ce649)
	check "sous-commande : pas de mémoire" bash -c '! grep -qF -- --append-system-prompt-file <<<"$0"' "$out"
	check "sous-commande : arguments transmis" grep -qE '^ARGS=.* attach 378ce649$' <<<"$out"
	out=$(cd "$SANDBOX" && ca run pro1)
	check "hors zone : pas de mémoire de zone" bash -c '! grep -qF -- startup/ <<<"$0"' "$out"
	local outside="$HOME/.local/share/kindric/startup-outside.md"
	check "hors zone : global/ et la ligne hors zone" bash -c \
		'grep -qF -- "--append-system-prompt-file $1" <<<"$0" && grep -qxF REGLE "$1" && grep -qF "aucune zone" "$1"' "$out" "$outside"
	ca_close pro2
	out=$(cd "$project" && ca run pro2)
	check "compte isolé dans une zone : pas de zone" bash -c '! grep -qF -- startup/ <<<"$0"' "$out"
	ca_open pro2
	rm -rf -- "$HOME/.kindric" "$HOME/.local/share/kindric" "$project"
}

test_errors() {
	check "run sur compte inexistant échoue" bash -c '! "$0" run nope 2>/dev/null' "$SCRIPT"
	check "message compte inexistant" bash -c '"$0" run nope 2>&1 | grep -q "no such account"' "$SCRIPT"
	check "claude absent du PATH" bash -c \
		'PATH=$1 "$0" run pro1 2>&1 | grep -q "claude not found"' "$SCRIPT" "$SANDBOX/nobin:$BASE_PATH"
	check "commande inconnue échoue" bash -c '! "$0" foo 2>/dev/null' "$SCRIPT"
	check "add sans nom échoue" bash -c '! "$0" add 2>/dev/null' "$SCRIPT"
}

test_version() {
	local pattern='^kindric-accounts [0-9]+\.[0-9]+\.[0-9]+$'
	check "--version affiche nom et version x.y.z" bash -c '[[ $("$0" --version) =~ $1 ]]' "$SCRIPT" "$pattern"
	check "-V équivaut à --version" bash -c '[[ $("$0" -V) == $("$0" --version) ]]' "$SCRIPT"
	check "--help mentionne --version" bash -c '"$0" --help | grep -q -- "--version"' "$SCRIPT"
}

test_menu_keys() {
	local out
	out=$(with_keys $'pro2\r' "$SCRIPT")
	check "menu : lance claude ici avec le compte choisi" grep -qF "CONFIG=$(data_dir pro2)" <<<"$out"
	check "menu : présente les comptes et les actions de gestion" bash -c \
		'grep -qF "+ Add an account" <<<"$0" && grep -qF -- "- Remove an account" <<<"$0"' "$out"
	check "menu : compte connecté affiché avec son offre" grep -qF 'pro1  logged in · pro' <<<"$out"
	check "menu : compte déconnecté signalé" grep -qF 'pro2  logged out' <<<"$out"
	out=$(with_keys $'\x1b' "$SCRIPT"; printf 'EXIT=%s' "$?")
	check "menu annulé (Échap) : rien lancé, sortie 0" \
		bash -c '! grep -q CONFIG= <<<"$0" && grep -q EXIT=0 <<<"$0"' "$out"
	out=$(with_keys $'quit\r' "$SCRIPT")
	check "menu Quit : rien lancé" bash -c '! grep -q CONFIG= <<<"$0"' "$out"
	out=$(with_keys $'add\rpro9\r' "$SCRIPT")
	check "menu ajout : compte créé" test -d "$(data_dir pro9)"
	check "menu ajout : claude lancé sur le nouveau compte" grep -qF "CONFIG=$(data_dir pro9)" <<<"$out"
	ca remove pro9 --delete-dir >/dev/null
	out=$(PATH="$SANDBOX/claude-only:$SANDBOX/sys" with_keys $'pro1\r' "$SCRIPT" 2>&1)
	check "menu sans gum ni jq : lance le compte choisi" grep -qF "CONFIG=$(data_dir pro1)" <<<"$out"
}

test_remove() {
	ca remove pro2 </dev/null >/dev/null
	check "remove retire de la liste" test "$(ca list)" = pro1
	check "remove sans confirmation garde le dossier" test -d "$(data_dir pro2)"
	ca add pro3 >/dev/null
	with_tty o "$SCRIPT" remove pro3 >/dev/null
	check "remove confirmé supprime le dossier" test ! -e "$(data_dir pro3)"
	check "remove sur compte inexistant échoue" bash -c '! "$0" remove nope 2>/dev/null' "$SCRIPT"
	check "remove sur compte inexistant : message en anglais" bash -c \
		'"$0" remove nope 2>&1 | grep -q "no such account: nope"' "$SCRIPT"
	ca add pro5 >/dev/null
	ca add pro6 >/dev/null
	ca remove pro5 --keep-dir </dev/null >/dev/null
	check "remove --keep-dir : retiré de la liste" bash -c '! "$0" list | grep -qx pro5' "$SCRIPT"
	check "remove --keep-dir : dossier gardé sans question" test -d "$(data_dir pro5)"
	ca remove pro6 --delete-dir </dev/null >/dev/null
	check "remove --delete-dir : dossier supprimé sans terminal" test ! -e "$(data_dir pro6)"
	ca add pro7 >/dev/null
	check "remove refuse les deux options ensemble" bash -c \
		'! "$0" remove pro7 --keep-dir --delete-dir 2>/dev/null' "$SCRIPT"
	check "deux options refusées : compte et dossier intacts" bash -c \
		'"$0" list | grep -qx pro7 && test -d "$1"' "$SCRIPT" "$(data_dir pro7)"
	check "remove refuse une option inconnue" bash -c '! "$0" remove pro7 --force 2>/dev/null' "$SCRIPT"
	check "option inconnue refusée : compte et dossier intacts" bash -c \
		'"$0" list | grep -qx pro7 && test -d "$1"' "$SCRIPT" "$(data_dir pro7)"
}

test_providers() {
	local out own
	check "add --provider sans modèle refusé, rien créé" bash -c '! "$0" add router --provider openrouter 2>/dev/null && [[ ! -d "$1" ]]' "$SCRIPT" "$(data_dir router)"
	check "add --provider inconnu refusé" bash -c '"$0" add router --provider gpt --model m 2>&1 | grep -q "unknown provider"' "$SCRIPT"
	check "add --model sans --provider : usage" bash -c '! "$0" add router --model m 2>/dev/null' "$SCRIPT"
	ca add router --provider openrouter --model qwen/qwen3-coder >/dev/null
	check "fichier du fournisseur écrit" json_true '.provider == "openrouter" and .url == "https://openrouter.ai/api" and .model == "qwen/qwen3-coder"' "$(data_dir router)/kindric-provider.json"
	out=$(ca status --json)
	check "status --json : compte sans clé déconnecté, fournisseur et modèle" jq -e \
		'.[] | select(.name == "router") | .state == "logged-out" and .provider == "openrouter" and .model == "qwen/qwen3-coder" and .plan == null' <<<"$out"
	check "run refuse un compte sans clé et dit la commande" bash -c '"$0" run router --resume 2>&1 | grep -q "kindric-accounts token router"' "$SCRIPT"
	check "token --print sans clé échoue" bash -c '! "$0" token router --print 2>/dev/null' "$SCRIPT"
	printf 'sk-or-test\n' | ca token router >/dev/null
	check "clé gardée en 600" test "$(perm_of "$(data_dir router)/kindric-token")" = 600
	check "token --print rend la clé" test "$(ca token router --print)" = sk-or-test
	check "status : compte avec clé connecté" bash -c '"$0" status | grep -q "^router *logged in *openrouter qwen/qwen3-coder"' "$SCRIPT"
	out=$(ca run router --resume)
	own="$HOME/.local/share/kindric-accounts/.shared-settings/provider/router.json"
	check "run passe les réglages du fournisseur" grep -qxF "ARGS=--settings $own --plugin-dir $HOME/.config/kindric-accounts/groups/all --resume" <<<"$out"
	check "réglages : adresse, modèle et assistant de clé" json_true \
		'.env.ANTHROPIC_BASE_URL == "https://openrouter.ai/api" and .env.ANTHROPIC_MODEL == "qwen/qwen3-coder" and (.apiKeyHelper | endswith("kindric-accounts\" token router --print"))' "$own"
	check "réglages : la clé n'y est pas" bash -c '! grep -q sk-or-test "$0"' "$own"
	check "token sur un compte Claude refusé" bash -c '"$0" token pro1 2>&1 | grep -q "Claude account"' "$SCRIPT"
	ca add local --provider ollama --model qwen3 >/dev/null
	check "ollama prêt sans clé" test "$(ca token local --print)" = no-key
	check "gateway sans adresse refusé" bash -c '"$0" add gw --provider gateway --model m 2>&1 | grep -q -- "--url"' "$SCRIPT"
	ca remove router --delete-dir >/dev/null
	ca remove local --delete-dir >/dev/null
}

test_codex() {
	local out dir long
	dir=$(data_dir cx)
	long=$(printf 'n%.0s' {1..32})
	check "add --agent inconnu refusé" bash -c '"$0" add cx --agent vim 2>&1 | grep -q "unknown agent"' "$SCRIPT"
	check "add --agent codex avec --model refusé, rien créé" bash -c '! "$0" add cx --agent codex --model m 2>/dev/null && [[ ! -d "$1" ]]' "$SCRIPT" "$dir"
	check "nom trop long pour le socket refusé, rien créé" bash -c \
		'"$0" add "$1" --agent codex 2>&1 | grep -q "shorter account name" && [[ ! -d "$2" ]]' "$SCRIPT" "$long" "$(data_dir "$long")"
	out=$(ca add cx --agent codex)
	check "add --agent codex dit comment se connecter" grep -qF "kindric-accounts run cx login" <<<"$out"
	check "fichier de l'agent écrit" json_true '.agent == "codex"' "$dir/kindric-agent.json"
	check "dossier Codex en 700" test "$(perm_of "$dir")" = 700
	check "AGENTS.md lié à ~/.codex" test "$(readlink "$dir/AGENTS.md")" = "$HOME/.codex/AGENTS.md"
	check "skills pas liés d'office (dossier fait au lancement)" test ! -e "$dir/skills"
	check "CLAUDE.md non lié dans un compte Codex" test ! -e "$dir/CLAUDE.md"
	out=$(ca status --json)
	check "status --json : compte Codex déconnecté" jq -e --arg d "$dir" \
		'.[] | select(.name == "cx") == {name: "cx", state: "logged-out", sessions: 0, plan: null, dir: $d, isolated: false, login_expires: null, provider: "openai", model: null, agent: "codex"}' <<<"$out"
	touch "$dir/.fake-login"
	check "status : compte Codex connecté" bash -c '"$0" status | grep -qE "^cx +logged in +codex$"' "$SCRIPT"
	check "status sans codex : compte Codex inconnu" bash -c \
		'PATH=$1 "$0" status --json | jq -e ".[] | select(.name == \"cx\") | .state == \"unknown\"" >/dev/null' "$SCRIPT" "$SANDBOX/claude-only:$BASE_PATH"
	mkdir -p "$HOME/.codex/skills/sk-codex" "$HOME/.config/kindric-accounts/groups/all/skills/sk-group"
	out=$(OPENAI_API_KEY=sk-shell ca run cx login)
	check "skills : dossier de liens, ~/.codex puis groupes" bash -c \
		'test -d "$0/skills" && test ! -L "$0/skills" && test "$(readlink "$0/skills/sk-codex")" = "$1/.codex/skills/sk-codex" && test "$(readlink "$0/skills/sk-group")" = "$1/.config/kindric-accounts/groups/all/skills/sk-group"' "$dir" "$HOME"
	rm -rf -- "$HOME/.codex/skills/sk-codex" "$HOME/.config/kindric-accounts/groups/all/skills"
	check "run lance codex avec CODEX_HOME" grep -qxF "CODEX_HOME=$dir" <<<"$out"
	check "run retire OPENAI_API_KEY" grep -qxF "OPENAI=unset" <<<"$out"
	check "run passe les arguments à codex" grep -qxF "ARGS=login" <<<"$out"
	check "run sans codex échoue et le dit" bash -c \
		'PATH=$1 "$0" run cx 2>&1 | grep -q "codex not found"' "$SCRIPT" "$SANDBOX/claude-only:$BASE_PATH"
	check "token sur un compte Codex refusé" bash -c '"$0" token cx 2>&1 | grep -q "Codex account"' "$SCRIPT"
	ca_close cx
	check "compte Codex accepté dans un groupe fermé" test "$(isolated_list)" = cx
	ca remove cx --delete-dir >/dev/null
	ca group delete cx >/dev/null
	check "compte Codex retiré" bash -c '! "$0" list | grep -qx cx && [[ ! -d "$1" ]]' "$SCRIPT" "$dir"
}

test_opencode() {
	local out dir second
	dir=$(data_dir oc)
	second=$(data_dir oc2)
	check "add --agent opencode avec --model refusé, rien créé" bash -c '! "$0" add oc --agent opencode --model m 2>/dev/null && [[ ! -d "$1" ]]' "$SCRIPT" "$dir"
	check "add --agent opencode sans opencode refusé, rien créé" bash -c \
		'PATH=$1 "$0" add oc --agent opencode 2>&1 | grep -q "opencode not found" && [[ ! -d "$2" ]]' "$SCRIPT" "$SANDBOX/claude-only:$SANDBOX/sys" "$dir"
	out=$(ca add oc --agent opencode)
	check "add --agent opencode dit comment se connecter" grep -qF "kindric-accounts run oc auth login" <<<"$out"
	check "fichier de l'agent OpenCode écrit" json_true '.agent == "opencode"' "$dir/kindric-agent.json"
	check "dossiers XDG du compte en 700" bash -c 'for d in config data state cache; do [[ $(stat -c %a "$0/$d") == 700 ]] || exit 1; done' "$dir"
	check "kindric-shell exécutable" test -x "$dir/kindric-shell"
	check "opencode.json nomme kindric-shell" jq -e --arg s "$dir/kindric-shell" '.shell == $s' "$dir/config/opencode/opencode.json"
	check "premier port 49375" json_true '.port == 49375' "$dir/config/opencode/service.json"
	check "AGENTS.md lié à la config OpenCode" test "$(readlink "$dir/config/opencode/AGENTS.md")" = "$HOME/.config/opencode/AGENTS.md"
	check "agents liés à la config OpenCode" test "$(readlink "$dir/config/opencode/agents")" = "$HOME/.config/opencode/agents"
	ca add oc2 --agent opencode >/dev/null
	check "deuxième compte, port suivant" json_true '.port == 49376' "$second/config/opencode/service.json"
	out=$(ca status --json)
	check "status --json : service arrêté, état inconnu" jq -e --arg d "$dir" \
		'.[] | select(.name == "oc") == {name: "oc", state: "unknown", sessions: 0, plan: null, dir: $d, isolated: false, login_expires: null, provider: "opencode", model: null, agent: "opencode"}' <<<"$out"
	touch "$dir/state/.fake-running"
	check "status --json : service lancé, sans identifiant" bash -c \
		'"$0" status --json | jq -e ".[] | select(.name == \"oc\") | .state == \"logged-out\" and .sessions == 1" >/dev/null' "$SCRIPT"
	touch "$dir/state/.fake-login"
	check "status : compte OpenCode connecté" bash -c '"$0" status | grep -qE "^oc +logged in +opencode +1 active$"' "$SCRIPT"
	out=$(CLAUDE_CODE_SESSION_ID=f78a XDG_CACHE_HOME=/u/.cache ca run oc auth login)
	check "run lance opencode avec les XDG du compte" grep -qxF "XDG_CONFIG_HOME=$dir/config" <<<"$out"
	check "run garde le cache de l utilisateur pour kindric-shell" grep -qxF "USER_CACHE=/u/.cache" <<<"$out"
	check "run retire les variables de la session Claude" grep -qxF "SESSION=unset" <<<"$out"
	check "run passe les arguments à opencode" grep -qxF "ARGS=auth login" <<<"$out"
	check "run sans opencode échoue et le dit" bash -c \
		'PATH=$1 "$0" run oc 2>&1 | grep -q "opencode not found"' "$SCRIPT" "$SANDBOX/claude-only:$SANDBOX/sys"
	check "token sur un compte OpenCode refusé" bash -c '"$0" token oc 2>&1 | grep -q "OpenCode account"' "$SCRIPT"
	ca_close oc
	check "compte OpenCode accepté dans un groupe fermé" test "$(isolated_list)" = oc
	ca remove oc --delete-dir >/dev/null
	ca group delete oc >/dev/null
	ca remove oc2 --delete-dir >/dev/null
	check "comptes OpenCode retirés" bash -c '! "$0" list | grep -qxE "oc2?" && [[ ! -d "$1" && ! -d "$2" ]]' "$SCRIPT" "$dir" "$second"
}

make_minimal_path() {
	local tool
	mkdir -p "$SANDBOX/claude-only" "$SANDBOX/sys"
	cp "$SANDBOX/bin/claude" "$SANDBOX/claude-only/claude"
	for tool in bash env grep mkdir chmod ln mktemp mv rm ps readlink basename dirname setsid script; do
		ln -s "$(command -v "$tool")" "$SANDBOX/sys/$tool"
	done
}

setup
make_minimal_path
test_list_empty
test_add_and_list
test_run
test_status
test_status_json_escaping
test_providers
test_codex
test_opencode
test_sessions
test_shared_mcp
test_isolation
test_statusline
test_memory
test_errors
test_version
test_menu_keys
test_remove
rm -rf -- "$SANDBOX"
printf '\n%d tests, %d échecs\n' "$TESTS" "$FAILURES"
((FAILURES == 0))
