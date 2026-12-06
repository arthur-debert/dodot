#!/usr/bin/env bash
# Per-test sandbox for the Bats suite, loaded by every .bats file:
#
#   setup()    { load helpers/setup; sandbox_setup; }
#   teardown() { sandbox_teardown; }
#
# Reads tests/e2e/bats.conf (binaries, workspace layout, e2e_env) and sources
# the helpers it lists. Each test gets a fresh mktemp directory as $SANDBOX.

_HELPERS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
_E2E_DIR="$(cd "$_HELPERS_DIR/../.." && pwd)"
_PROJECT_ROOT="$(cd "$_E2E_DIR/../.." && pwd)"

# shellcheck source=../../bats.conf
[[ -f "$_E2E_DIR/bats.conf" ]] && source "$_E2E_DIR/bats.conf"

for _helper in ${EXTRA_HELPERS:-}; do
	# shellcheck source=/dev/null
	source "$_HELPERS_DIR/$_helper"
done
unset _helper

# NAME=PATH entries in BINS export NAME_BIN (e.g. DODOT_BIN) unless the caller
# already points it at a binary.
for _entry in ${BINS:-}; do
	_name="${_entry%%=*}"
	_path="${_entry#*=}"
	_var="$(echo "$_name" | tr '[:lower:]-' '[:upper:]_')_BIN"
	if [[ -z "${!_var:-}" ]]; then
		export "$_var=$_PROJECT_ROOT/$_path"
	fi
done
unset _entry _name _path _var

sandbox_setup() {
	SANDBOX="$(mktemp -d)"
	export SANDBOX
	local dir
	for dir in ${WORKSPACE_DIRS:-}; do
		mkdir -p "$SANDBOX/$dir"
	done
	for dir in ${GIT_INIT_DIRS:-}; do
		git -C "$SANDBOX/$dir" init --quiet
	done
	if type -t e2e_env &>/dev/null; then
		e2e_env
	fi
}

sandbox_teardown() {
	if type -t e2e_teardown &>/dev/null; then
		e2e_teardown
	fi
	if [[ -n "${SANDBOX:-}" ]]; then
		rm -rf "$SANDBOX"
		SANDBOX=""
	fi
}
