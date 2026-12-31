#!/usr/bin/env python3
# implements: ci/linux-tests
# implements: ci/mac-tests-before-publishing
"""Runs the tests nobody has passed: those with no pass in the ledger of origin at their present
fingerprint, which covers their code and everything they depend on.

    pending_tests.py linux|mac [bazel flags]

`linux` is every test outside the Apple apps that does not need macOS, plus the ones that run whatever
the ledger holds; it reads BUILDBUDDY_API_KEY_FILE as check_build.py does. `mac` is the tests of the
apps and those that need macOS. It ends with Bazel's exit code, and with 2 when it cannot tell what
was passed. Nothing is written to the ledger."""
import os
import pathlib
import subprocess
import sys
import tempfile

import check_build

HERE = pathlib.Path(__file__).resolve().parent
LEDGER = '+refs/probata/ledger:refs/probata/remotes/origin/ledger'
LISTER = '//crates/alondra:unpassed-tests'
LISTER_PATH = '.bazel-links/bazel-bin/crates/alondra/unpassed-tests'
MANUAL = r'attr(tags, "[\[ ]manual[,\]]", //...)'
# The wrapper every runner's tests go through.
RUN_UNDER = '--run_under=//tools:test_tmpdir'
UNKNOWN = 2


def entries(name):
    lines = (HERE / name).read_text().splitlines()
    return [line.split('\t')[0].strip() for line in lines if line.strip() and not line.startswith('#')]


def expression(platform):
    mac_only = entries('macos_only_tests.txt')
    if platform == 'linux':
        out = mac_only + entries('linux_unbuildable_tests.tsv')
        return f'(//... - //apple/... - set({" ".join(out)})) except {MANUAL}'
    return f'(//apple/... + set({" ".join(mac_only)})) except ({MANUAL} + //apple/NativeHarness/...)'


def patterns(platform, unpassed):
    """What `bazelisk test` is given: the tests nobody passed and, on Linux, those that always run."""
    if platform != 'linux':
        return unpassed
    always = entries('always_run.txt')
    out = [f'-{label}' for label in entries('macos_only_tests.txt') + entries('linux_unbuildable_tests.tsv')]
    return unpassed + [pattern for pattern in always if pattern not in unpassed] + out


def bazel(*arguments):
    return subprocess.run(('bazelisk', *arguments)).returncode


def unpassed(platform, flags):
    """The tests without a pass, and the exit code to end with when they cannot be told."""
    if subprocess.run(('git', 'fetch', '--no-tags', 'origin', LEDGER)).returncode:
        print('The ledger of origin could not be fetched', file=sys.stderr)
        return None, UNKNOWN
    built = bazel('build', *flags, LISTER)
    if built:
        return None, built if built in check_build.BUILDBUDDY_FAILURES else UNKNOWN
    listed = subprocess.run((LISTER_PATH, '.', expression(platform)), stdout=subprocess.PIPE, text=True)
    if listed.returncode not in (0, 1):
        return None, UNKNOWN
    return listed.stdout.split(), 0


def test(platform, flags):
    found, code = unpassed(platform, flags)
    if found is None:
        print('Cannot tell which tests were passed: none is taken as passed', file=sys.stderr)
        return code
    targets = patterns(platform, found)
    print(f'{len(found)} tests without a pass', *found, sep='\n', flush=True)
    if not targets:
        return 0
    with tempfile.NamedTemporaryFile('w', suffix='.txt') as listing:
        listing.write('\n'.join(targets) + '\n')
        listing.flush()
        return bazel('test', *flags, '--keep_going', '--build_tests_only', RUN_UNDER, f'--target_pattern_file={listing.name}')


def main(platform, flags):
    key = os.environ.get(check_build.KEY_FILE)
    if platform != 'linux' or not key:
        return test(platform, flags)
    if not pathlib.Path(key).is_file() or not pathlib.Path(key).stat().st_size:
        return test(platform, flags)
    commit = os.environ['COMMIT_SHA']
    cached = [*flags, '--config=pull-request', f'--build_metadata=COMMIT_SHA={commit}'] if '--config=warming' not in flags else flags
    code = test(platform, cached)
    bazel('shutdown')
    if code not in check_build.BUILDBUDDY_FAILURES or '--config=warming' in flags:
        return code
    print(f'BuildBuddy failed (exit {code}): testing without it', flush=True)
    return test(platform, flags)


if __name__ == '__main__':
    if len(sys.argv) < 2 or sys.argv[1] not in ('linux', 'mac'):
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2:]))
