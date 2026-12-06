# shellcheck shell=bash
# Sourced by the dev shell (nix develop and direnv). Cargo runs rustc through
# sccache (.cargo/config.toml); this chooses where sccache keeps its outputs.
# A machine with a local cache disk uses it: SCCACHE_DIR from the environment,
# or from the dev-device settings when the session did not inherit them.
# Every other machine, CI included, uses the shared GCS bucket.

dodot_device_env=/Volumes/code/projects/dotfiles/devdevice/env.sh

# The key is written atomically so two shells can start at once; the sccache
# server rereads this file when it refreshes its Google credentials.
dodot_write_gcs_key() (
	set -u
	umask 077
	local dir key
	dir=$(dirname "$SCCACHE_GCS_KEY_PATH")
	mkdir -p "$dir" || return 1
	key=$(mktemp "$dir/key.XXXXXXXX") || return 1
	trap 'rm -f "$key"' EXIT
	cat >"$key" || return 1
	jq -e '.type == "service_account" and (.private_key | length > 0)' "$key" >/dev/null || return 1
	mv "$key" "$SCCACHE_GCS_KEY_PATH"
)

# CI passes the base64 service-account key as SCCACHE_GCS_KEY; a workstation
# reads the same secret from Doppler.
dodot_gcs_key() {
	if [[ -n ${SCCACHE_GCS_KEY:-} ]]; then
		printf '%s' "$SCCACHE_GCS_KEY" | base64 --decode
	else
		doppler secrets get SCCACHE_GCS_KEY --project github --config prd --plain | base64 --decode
	fi
}

dodot_server_listening() {
	(exec 3<>"/dev/tcp/127.0.0.1/$SCCACHE_SERVER_PORT") 2>/dev/null
}

# Succeeds when the server on this port reports storage containing EXPECTED
# and, when MODE is given, that effective cache mode.
dodot_server_uses() {
	local stats
	stats=$(sccache --show-stats --stats-format=json 2>/dev/null) || return 1
	[[ $(jq -r '.cache_location // empty' <<<"$stats") == *"$1"* ]] || return 1
	[[ -z ${2:-} || $(jq -r '.effective_cache_mode // empty' <<<"$stats") == "$2" ]]
}

if [[ -z ${SCCACHE_DIR:-} && -z ${CI:-} && -r $dodot_device_env ]]; then
	# shellcheck source=/dev/null
	SCCACHE_DIR=$(. "$dodot_device_env" && printf '%s' "${SCCACHE_DIR:-}")
	# shellcheck source=/dev/null
	SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE:-$(. "$dodot_device_env" && printf '%s' "${SCCACHE_CACHE_SIZE:-}")}
fi

# Each backend gets its own server port: an sccache server keeps the storage it
# started with, and other repositories run servers of their own.
if [[ -n ${SCCACHE_DIR:-} && -d $SCCACHE_DIR && -w $SCCACHE_DIR ]]; then
	# Two sccache servers sharing one local directory race over its contents,
	# and other repositories and tools run servers on the shared disk.
	# A shell started from another dev shell inherits the subdirectory.
	SCCACHE_DIR=${SCCACHE_DIR%/}
	[[ $SCCACHE_DIR == */dodot ]] || SCCACHE_DIR="$SCCACHE_DIR/dodot"
	mkdir -p "$SCCACHE_DIR" || return 1
	export SCCACHE_DIR
	# sccache reads only a one-letter unit: 100GB would fall back to 10 GiB.
	if [[ ${SCCACHE_CACHE_SIZE:-} =~ ^[0-9]+[kKmMgGtT][bB]$ ]]; then
		SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE%?}
	fi
	if [[ -n ${SCCACHE_CACHE_SIZE:-} ]]; then
		export SCCACHE_CACHE_SIZE
	else
		unset SCCACHE_CACHE_SIZE
	fi
	# sccache refuses to start when a GCS variable is set without a bucket.
	unset "${!SCCACHE_GCS_@}"
	export SCCACHE_SERVER_PORT=4295
	# A running server keeps the storage it started with; stop one that
	# reports other storage so the next compilation starts one with this.
	if dodot_server_listening && ! dodot_server_uses "\"$SCCACHE_DIR\""; then
		sccache --stop-server >/dev/null 2>&1 || true
	fi
else
	unset SCCACHE_DIR SCCACHE_CACHE_SIZE
	export SCCACHE_GCS_BUCKET=code-reviews-gh-sccache
	export SCCACHE_GCS_KEY_PREFIX=arthur-debert/dodot
	export SCCACHE_GCS_RW_MODE=READ_WRITE
	export SCCACHE_GCS_KEY_PATH="${XDG_CACHE_HOME:-$HOME/.cache}/dodot/gcs/key.json"
	export SCCACHE_SERVER_PORT=4294
	dodot_gcs_key | dodot_write_gcs_key || {
		echo "cache-env: no GCS credential for sccache; set SCCACHE_GCS_KEY or sign in to Doppler" >&2
		return 1
	}
	unset SCCACHE_GCS_KEY
	# GCS answers concurrent startup checks with HTTP 429, and a server that
	# got one stays read-only. Start the server here and accept it only once
	# it writes to this bucket and prefix, retrying with backoff.
	dodot_gcs_location="name: $SCCACHE_GCS_BUCKET, prefix: /$SCCACHE_GCS_KEY_PREFIX/"
	for dodot_attempt in 1 2 3 4 5 6; do
		if dodot_server_listening; then
			dodot_server_uses "$dodot_gcs_location" ReadWrite && break
			sccache --stop-server >/dev/null 2>&1 || true
		fi
		if ((dodot_attempt == 6)); then
			echo "cache-env: the sccache server could not write to GCS ($dodot_gcs_location)" >&2
			return 1
		fi
		((dodot_attempt == 1)) || sleep $((1 << (dodot_attempt - 2)))
		sccache --start-server >/dev/null 2>&1 || true
	done
	unset dodot_attempt dodot_gcs_location
fi
