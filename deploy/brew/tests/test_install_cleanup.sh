#!/bin/bash
set -euo pipefail
here=$(cd "${BASH_SOURCE[0]%/*}" && pwd -P)
export TAP_LIST=$TEST_TMPDIR/taps
: > "$TAP_LIST"

if PATH="$here/fakes:$PATH" /bin/bash "$here/../test-install.sh" 1.0.0 aarch64-apple-darwin "$TEST_TMPDIR" >/dev/null 2>&1; then
  echo 'the install test was expected to fail midway' >&2
  exit 1
fi
if [[ -s $TAP_LIST ]]; then
  echo "a test tap survived a failed run: $(< "$TAP_LIST")" >&2
  exit 1
fi
