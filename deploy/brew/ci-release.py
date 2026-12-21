#!/usr/bin/env python3
"""Release job of GitHub Actions: builds, signs and notarizes what a release ships and leaves it in a
draft release of the tap. It never tags, never publishes and never writes the formula."""
import argparse
import base64
import contextlib
import importlib.util
import json
import os
import pathlib
import secrets
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import release  # noqa: E402

_LOCAL = importlib.util.spec_from_file_location('local_release', HERE / 'local-release.py')
local = importlib.util.module_from_spec(_LOCAL)
_LOCAL.loader.exec_module(local)

SIGNING_P12 = 'ALONDRA_SIGNING_P12'
SIGNING_P12_PASSWORD = 'ALONDRA_SIGNING_P12_PASSWORD'
STEPS = ('checks', 'build', 'sign', 'notarize', 'package', 'smoke', 'upload')
TIMINGS = 'timings.json'
SPEC_VALIDATOR = '//crates/alondra:alondra-spec'
# A runner starts empty and has no remote cache credentials: it compiles from scratch.
CI_CONFIG = '--config=ci'
KEYCHAIN_LIFETIME_SECONDS = '21600'


class Timings:
    """Seconds spent in each step of the job; a step that never ran stays None."""

    def __init__(self, clock=time.monotonic):
        self.clock = clock
        self.seconds = dict.fromkeys(STEPS)

    @contextlib.contextmanager
    def step(self, name):
        start = self.clock()
        try:
            yield
        finally:
            self.seconds[name] = round((self.seconds[name] or 0) + self.clock() - start, 1)

    def table(self, dry_run):
        rows = ''.join(f'| {name} | {"skipped" if seconds is None else seconds} |\n' for name, seconds in self.seconds.items())
        return f'### Release steps{" (dry run)" if dry_run else ""}\n\n| Step | Seconds |\n| --- | ---: |\n{rows}'

    def report(self, output, dry_run):
        if output.is_dir():
            (output / TIMINGS).write_text(json.dumps(self.seconds, indent=2) + '\n')
        summary = os.environ.get('GITHUB_STEP_SUMMARY')
        if summary:
            with open(summary, 'a') as handle:
                handle.write(self.table(dry_run))


def require_actions():
    if os.environ.get('GITHUB_ACTIONS') != 'true':
        raise RuntimeError('The release job runs only inside GitHub Actions; release on this Mac with deploy/brew/release.sh')


def check_tag_absent(ver):
    tag = f'alondra-v{ver}'
    remote = local.run('git', 'ls-remote', 'origin', f'refs/tags/{tag}', f'refs/tags/{tag}^{{}}', capture=True)
    if remote.strip() or local.run('git', 'tag', '--list', tag, capture=True).strip():
        raise RuntimeError('Tag exists; release a new version')


def ledger_gaps():
    """What the spec ledger does not give as validated for this commit, as `component/name`."""
    local.bazel('build', SPEC_VALIDATOR)
    listing = json.loads(local.run(local.bazel_file(SPEC_VALIDATOR), 'validate', '--json', capture=True, check=False))
    return [item['subject'] for item in listing['items'] if item['state'] != 'valid']


def release_credentials(dry_run):
    """The notary key of this run; None only for a dry run that was given no secret at all."""
    if dry_run and not os.environ.get(SIGNING_P12) and not os.environ.get(local.NOTARY_KEY):
        return None
    credentials = tuple(os.environ.get(name) for name in (local.NOTARY_KEY, local.NOTARY_KEY_ID, local.NOTARY_ISSUER))
    if not all(credentials):
        raise RuntimeError(f'A release in GitHub Actions needs {local.NOTARY_KEY}, {local.NOTARY_KEY_ID} and {local.NOTARY_ISSUER}')
    if not (os.environ.get(SIGNING_P12) and os.environ.get(SIGNING_P12_PASSWORD)):
        raise RuntimeError(f'A release in GitHub Actions needs {SIGNING_P12} and {SIGNING_P12_PASSWORD}')
    return credentials


def keychain_search_list():
    listing = local.run('security', 'list-keychains', '-d', 'user', capture=True)
    return [line.strip().strip('"') for line in listing.splitlines() if line.strip()]


def imported_identities(keychain):
    listing = local.run('security', 'find-identity', '-v', '-p', 'codesigning', keychain, capture=True)
    return {parts[1] for parts in (line.split() for line in listing.splitlines()) if len(parts) > 1 and parts[0].endswith(')')}


@contextlib.contextmanager
def temporary_keychain():
    """The Developer ID identity lives in a keychain made for this job, which goes away with its files
    whether the job passed or failed."""
    with local.scratch('alondra-keychain-') as temp:
        temp = pathlib.Path(temp)
        keychain = temp / 'release.keychain-db'
        identity = temp / 'identity.p12'
        password = secrets.token_urlsafe(24)
        previous = keychain_search_list()
        try:
            descriptor = os.open(identity, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(descriptor, 'wb') as handle:
                handle.write(base64.b64decode(os.environ[SIGNING_P12]))
            local.run('security', 'create-keychain', '-p', password, keychain)
            local.run('security', 'set-keychain-settings', '-lut', KEYCHAIN_LIFETIME_SECONDS, keychain)
            local.run('security', 'unlock-keychain', '-p', password, keychain)
            local.run('security', 'import', identity, '-P', os.environ[SIGNING_P12_PASSWORD], '-T', '/usr/bin/codesign',
                      '-t', 'cert', '-f', 'pkcs12', '-k', keychain)
            local.run('security', 'set-key-partition-list', '-S', 'apple-tool:,apple:,codesign:', '-s', '-k', password, keychain)
            local.run('security', 'list-keychains', '-d', 'user', '-s', keychain, *previous)
            if imported_identities(keychain) != {local.IDENTITY}:
                raise RuntimeError('The imported identity is not the approved Developer ID identity')
            yield local.Signing(local.IDENTITY, str(keychain))
        finally:
            local.run('security', 'list-keychains', '-d', 'user', '-s', *previous, check=False)
            local.run('security', 'delete-keychain', keychain, check=False)


def release_job(ver, dry_run, output, timings):
    with timings.step('checks'):
        source = local.check_source(ver, on_main=not dry_run)
        if not dry_run:
            check_tag_absent(ver)
        credentials = release_credentials(dry_run)
        if not dry_run:
            existing = release.lookup_release(f'alondra-v{ver}')
            if existing is not None and not existing['draft']:
                raise RuntimeError('Published release is immutable; release a new version')
        gaps = ledger_gaps()
        if gaps:
            raise RuntimeError(f'The spec ledger does not validate this commit: {", ".join(gaps)}')
    with timings.step('build'):
        built = local.release_build(ver)
    signing = temporary_keychain() if credentials else contextlib.nullcontext(local.AD_HOC)
    with signing as identity:
        local.package_targets(ver, built, output, identity, credentials, step=timings.step)
    local.write_manifest(ver, source, output, credentials is not None)
    if not dry_run:
        with timings.step('upload'):
            release.upload_draft(ver, output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version')
    parser.add_argument('--dry-run', action='store_true',
                        help='Go through every step but the upload; sign ad hoc and skip notarization when no secret is set')
    args = parser.parse_args()
    require_actions()
    ver = release.version(args.version)
    local.UPLOAD_CONFIG = CI_CONFIG
    base = pathlib.Path(os.environ.get('ALONDRA_RELEASE_DIR') or pathlib.Path(os.environ.get('RUNNER_TEMP') or tempfile.gettempdir()) / 'alondra-release' / ver)
    output = base.resolve()
    output.mkdir(parents=True, mode=0o700)
    timings = Timings()
    try:
        release_job(ver, args.dry_run, output, timings)
    finally:
        timings.report(output, args.dry_run)
    print(f'Prepared release artifacts: {output}')


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f'Release job stopped: {error}', file=sys.stderr)
        sys.exit(1)
