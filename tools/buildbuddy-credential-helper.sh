#!/bin/bash
# implements: ci/buildbuddy
# Bazel credential helper (https://github.com/EngFlow/credential-helper-spec) that sends the
# BuildBuddy API key from the macOS Keychain, or from the file BUILDBUDDY_API_KEY_FILE names, so the
# key never appears among Bazel's options, which Bazel prints on a bad flag, writes to java.log on
# every server start and sends with a build's report.
#
#   ~/.bazelrc: common --credential_helper=remote.buildbuddy.io=<path to this script>
#   Store the key: security add-generic-password -U -a "$USER" -s buildbuddy-api-key -w
#
# The key is written only into the JSON response on stdout, never to stderr.
set -uo pipefail

service="${BUILDBUDDY_KEYCHAIN_SERVICE:-buildbuddy-api-key}"

if [ "$#" -ne 1 ] || [ "$1" != "get" ]; then
  echo "buildbuddy-credential-helper: only 'get' is supported" >&2
  exit 2
fi

cat >/dev/null

if [ -n "${BUILDBUDDY_API_KEY_FILE:-}" ]; then
  source="file '$BUILDBUDDY_API_KEY_FILE'"
  key="$(cat "$BUILDBUDDY_API_KEY_FILE" 2>/dev/null)"
else
  source="Keychain item '$service' for account '$USER'"
  key="$(security find-generic-password -s "$service" -a "$USER" -w 2>/dev/null)"
fi
if [ "$?" -ne 0 ]; then
  echo "buildbuddy-credential-helper: no $source" >&2
  exit 1
fi

if ! [[ "$key" =~ ^[A-Za-z0-9]+$ ]]; then
  echo "buildbuddy-credential-helper: $source is not a BuildBuddy API key" >&2
  exit 1
fi

printf '{"headers":{"x-buildbuddy-api-key":["%s"]}}\n' "$key"
