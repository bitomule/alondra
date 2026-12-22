#!/usr/bin/env bash
# implements: ci/release-from-ci
# A whole release on this Mac, for a day GitHub Actions cannot make one. Signing keys stay in its keychain.
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" = true ]; then
    echo 'Inside GitHub Actions only deploy/brew/ci-release.py releases' >&2
    exit 1
fi
cd "$(dirname "$0")/../.."
exec python3 deploy/brew/local-release.py "$@"
