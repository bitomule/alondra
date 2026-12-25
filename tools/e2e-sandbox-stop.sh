#!/bin/sh
# implements: outside-world
# Usage: tools/e2e-sandbox-stop.sh [sandbox dir]
# Stops the processes tools/e2e-sandbox.sh started there and deletes the directory (KEEP=1 keeps it).
# Only a PID whose command still belongs to that sandbox is signalled.
set -u

repo=$(cd "$(dirname "$0")/.." && pwd)
dir=${1:-${SANDBOX_DIR:-$(git -C "$repo" rev-parse --show-toplevel)/.scratch/sandbox}}

if [ ! -f "$dir/.alondra-sandbox" ]; then
	echo "No sandbox in $dir." >&2
	exit 0
fi

stop() {
	pid=$(cat "$1" 2>/dev/null) || return 0
	command=$(ps -p "$pid" -o command= 2>/dev/null) || { rm -f "$1"; return 0; }
	case $command in
	*"$dir"*) ;;
	*) rm -f "$1"; return 0 ;;
	esac
	kill "$pid" 2>/dev/null
	tries=0
	while kill -0 "$pid" 2>/dev/null && [ "$tries" -lt 50 ]; do
		sleep 0.2
		tries=$((tries + 1))
	done
	kill -9 "$pid" 2>/dev/null
	rm -f "$1"
}

# Fake nodes (FAKES=1) run in their own process groups; each node.json holds the group's leader.
for node in "$dir"/fakes/nodes/*/node.json; do
	[ -f "$node" ] || continue
	pid=$(sed -n 's/^ *"pid": *\([0-9][0-9]*\).*/\1/p' "$node")
	[ -n "$pid" ] || continue
	case $(ps -p "$pid" -o command= 2>/dev/null) in
	*"$dir"*) kill -9 -- "-$pid" 2>/dev/null ;;
	esac
done

for pidfile in "$dir"/mac-*/alondrad.pid; do
	[ -f "$pidfile" ] && stop "$pidfile"
done
# Each SDK host leads its own process group, with its Claude and whatever that started; the
# daemon stops them, and this ends the group of any host still running from $dir/sdk/runtime.
real=$(cd "$dir" 2>/dev/null && pwd -P) || real=$dir
ps -axo pid=,pgid=,command= | while read -r pid pgid command; do
	case $command in
	"$dir/sdk/runtime/node "* | "$real/sdk/runtime/node "*)
		[ "$pid" = "$pgid" ] && kill -9 -- "-$pgid" 2>/dev/null
		;;
	esac
done

stop "$dir/relay.pid"
stop "$dir/issuer.pid"
stop "$dir/sdk/model.pid"
short=$(cat "$dir/short-root" 2>/dev/null) || short=
case $short in /private/tmp/asb.*) ;; *) short= ;; esac
# The SDK hosts' state roots live outside the sandbox, where a Unix socket path is short enough.
state=
for file in "$dir/sdk/state-root" "$dir"/mac-*/sdk-state-root "$dir"/mac-*/antigravity-state-root "$dir"/mac-*/codex-state-root; do
	[ -f "$file" ] || continue
	root=$(cat "$file")
	case $root in /private/tmp/as-sdk-* | /private/tmp/as-agy-* | /private/tmp/as-cdx-*) state="${state:+$state }$root" ;; esac
done

if [ "${KEEP:-0}" = 1 ]; then
	rm -f "$dir/sandbox.json"
	echo "Sandbox stopped; files kept in $dir${short:+, the homes of its Macs and its fakes in $short}${state:+, and the state of its SDK hosts in $state}."
else
	for root in $state; do
		rm -rf "$root"
	done
	rm -rf "$dir"
	[ -z "$short" ] || rm -rf "$short"
	echo "Sandbox stopped and $dir removed."
fi
