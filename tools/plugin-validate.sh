#!/bin/sh
# Checks that the Claude Code on PATH accepts the node plugin (`claude plugin validate`), on a copy
# of the plugin and with a throwaway Claude config: no session, sign-in or network. Warnings do not
# fail it: the plugin is for Claude Code, which loads its bin/ folder, though claude.ai refuses one.
# Usage: tools/plugin-validate.sh <plugin/.claude-plugin/plugin.json>
set -eu

source_dir=$(dirname "$(dirname "$1")")
work=${TEST_TMPDIR:-}
if [ -z "$work" ]; then
    work=$(mktemp -d "${TMPDIR:-/tmp}/plugin-validate.XXXXXX")
    trap 'rm -rf "$work"' EXIT
fi
rm -rf "$work/plugin" "$work/claude"
cp -RL "$source_dir" "$work/plugin"
command -v claude >/dev/null || { echo "Claude Code (claude) is not on PATH" >&2; exit 1; }
HOME="$work" CLAUDE_CONFIG_DIR="$work/claude" claude plugin validate "$work/plugin"
