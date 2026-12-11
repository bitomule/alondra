#!/bin/bash
# Prepares, for the whole Mac, every tool version this checkout pins (bazel/env/pins.json) that the
# Mac's cache of pinned tools does not hold yet. Silent and without Bazel when it holds them all.
set -euo pipefail

ENV_DIR="$(cd "$(dirname "$0")" && pwd)"
exec python3 "$ENV_DIR/launcher.py" --prepare "$(cd "$ENV_DIR/../.." && pwd)"
