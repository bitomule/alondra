#!/usr/bin/env python3
# implements: ci/buildbuddy
"""Builds what the check of a pull request runs. With a key in the file BUILDBUDDY_API_KEY_FILE names, it
reads the remote cache and reports to BuildBuddy, and builds without it when BuildBuddy fails."""
import os
import pathlib
import subprocess
import sys

KEY_FILE = 'BUILDBUDDY_API_KEY_FILE'
# Exit codes Bazel keeps for what is outside the build (https://bazel.build/run/scripts#exit-codes): the
# environment, the remote cache (34 when it does not answer, 39 when it lost a file) and the report.
BUILDBUDDY_FAILURES = (32, 34, 38, 39, 45)


def bazel(*arguments):
    return subprocess.run(('bazelisk', *arguments)).returncode


def build_alone(targets):
    return bazel('build', '--config=ci', *targets)


def build_with_buildbuddy(targets, commit):
    code = bazel('build', '--config=ci', '--config=pull-request', f'--build_metadata=COMMIT_SHA={commit}', *targets)
    # The report is sent in the background, and the runner goes away with it when the job ends.
    bazel('shutdown')
    return code


def build(targets):
    key = pathlib.Path(os.environ[KEY_FILE])
    if not key.is_file() or not key.stat().st_size:
        return build_alone(targets)
    try:
        code = build_with_buildbuddy(targets, os.environ['COMMIT_SHA'])
    finally:
        key.unlink()
    if code not in BUILDBUDDY_FAILURES:
        return code
    print(f'BuildBuddy failed (exit {code}): building without it', flush=True)
    return build_alone(targets)


if __name__ == '__main__':
    sys.exit(build(sys.argv[1:]))
