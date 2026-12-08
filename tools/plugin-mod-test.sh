#!/bin/sh
# Runs the node mod's tests (plugin/tests/*.test.ts) with `claude plugin test`, the Claude Code
# on PATH, on a copy of the plugin and with a throwaway Claude config: no session, sign-in or
# network. Usage: tools/plugin-mod-test.sh <plugin/.claude-plugin/plugin.json>
set -eu

source_dir=$(dirname "$(dirname "$1")")
work=${TEST_TMPDIR:-}
if [ -z "$work" ]; then
    work=$(mktemp -d "${TMPDIR:-/tmp}/plugin-mod-test.XXXXXX")
    trap 'rm -rf "$work"' EXIT
fi
rm -rf "$work/plugin" "$work/claude"
cp -RL "$source_dir" "$work/plugin"
command -v claude >/dev/null || { echo "Claude Code (claude) is not on PATH" >&2; exit 1; }
validate() { HOME="$work" CLAUDE_CONFIG_DIR="$work/claude" claude plugin validate "$@" "$work/plugin"; }
# The plugin is for Claude Code, which runs bin/alondra and puts bin/ on the Bash PATH: claude.ai's
# refusal of a bin/ folder is the one strict warning allowed, and only while it is the only one.
bin_warning='  ❯ bin: claude.ai refuses a plugin with files in its bin/ folder, though Claude Code loads it. To publish there, move the files to another folder and run them by path.'
status=0
validate --strict > "$work/validate.txt" 2>&1 || status=$?
if [ "$status" != 0 ]; then
    warnings=0
    bin_refused=no
    while IFS= read -r line; do
        printf '%s\n' "$line"
        case $line in
            "⚠ Found "*" plugin directory warning"*) ;;
            "⚠ Found 1 warning:") warnings=$((warnings + 1)) ;;
            "⚠ Found "*" warnings:") warnings=$((warnings + 2)) ;;
            "$bin_warning") bin_refused=yes ;;
        esac
    done < "$work/validate.txt"
    [ "$warnings" = 1 ] && [ "$bin_refused" = yes ] || exit "$status"
    validate > /dev/null 2>&1
    echo "The only strict warning is claude.ai refusing bin/, which Claude Code needs."
fi
HOME="$work" CLAUDE_CONFIG_DIR="$work/claude" claude plugin test "$work/plugin"
