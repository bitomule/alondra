#!/usr/bin/env python3
# implements: ci/release-from-ci
"""Release job of GitHub Actions, a whole release: builds, signs and notarizes what a release ships, tests
and rehearses those archives, and only then uploads them to the tap, tags the source commit, publishes the
release and writes the formula. Run again after a cut, it goes on with the archives it had uploaded."""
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
# implements: ci/changed-files
import release  # noqa: E402

_LOCAL = importlib.util.spec_from_file_location('local_release', HERE / 'local-release.py')
local = importlib.util.module_from_spec(_LOCAL)
_LOCAL.loader.exec_module(local)

SIGNING_P12 = 'ALONDRA_SIGNING_P12'
SIGNING_P12_PASSWORD = 'ALONDRA_SIGNING_P12_PASSWORD'
CACHE_KEY = 'BUILDBUDDY_API_KEY'
# Names the file that holds it, for `tools/buildbuddy-credential-helper.sh`.
CACHE_KEY_FILE = 'BUILDBUDDY_API_KEY_FILE'
# The job's own token, which writes the tag; GH_TOKEN is the tap's.
SOURCE_TOKEN = 'ALONDRA_SOURCE_TOKEN'
# Taken out of the environment as the job starts, so no program it runs inherits one.
HELD = (SIGNING_P12, SIGNING_P12_PASSWORD, local.NOTARY_KEY, local.NOTARY_KEY_ID, local.NOTARY_ISSUER, CACHE_KEY, SOURCE_TOKEN)
SOURCE_REPO = 'bitomule/alondra'
LEDGER = 'refs/probata/ledger'
LEDGER_COPIES = (LEDGER, 'refs/probata/remotes/origin/ledger')
STEPS = ('checks', 'build', 'sign', 'notarize', 'package', 'smoke', 'tests', 'rehearsal', 'upload', 'tag', 'publish')
TIMINGS = 'timings.json'
# A runner starts empty. Without the cache's key it compiles from scratch; with it, it reads what
# `Warm remote cache` left and never writes: that comes last, so no configuration turns it back on.
FROM_SCRATCH = local.Cache(configs=('--config=ci',))
# Most of the build is then downloads: `--config=ci` allows two actions at once, downloads included, so
# more start while the CPU they declare still lets only two compile.
READ_CACHE = ('--config=ci', '--config=buildbuddy', '--config=buildbuddy-key', '--jobs=48', '--local_resources=cpu=2')
NEVER_UPLOAD = '--noremote_upload_local_results'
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


def take_secrets():
    return {name: value for name in HELD if (value := os.environ.pop(name, None))}


def tag_exists(tag, source):
    """True when the tag already names this commit, as a job cut after it leaves it."""
    listing = local.run('git', 'ls-remote', 'origin', f'refs/tags/{tag}', f'refs/tags/{tag}^{{}}', capture=True)
    refs = dict(line.split()[::-1] for line in listing.splitlines())
    commit = refs.get(f'refs/tags/{tag}^{{}}', refs.get(f'refs/tags/{tag}'))
    if commit not in (None, source):
        raise RuntimeError('Tag exists; release a new version')
    return commit is not None


def create_tag(tag, ver, source, token):
    created = release.api(f'repos/{SOURCE_REPO}/git/tags', {'tag': tag, 'message': f'Alondra {ver}', 'object': source, 'type': 'commit'},
                          method='POST', token=token)
    release.api(f'repos/{SOURCE_REPO}/git/refs', {'ref': f'refs/tags/{tag}', 'sha': created['sha']}, method='POST', token=token)


def bring_ledger():
    """A checkout brings no ref outside its branch, and without the ledger every check reads as missing."""
    try:
        local.run('git', 'fetch', '--no-tags', 'origin', *(f'+{LEDGER}:{copy}' for copy in LEDGER_COPIES))
    except subprocess.CalledProcessError:
        raise RuntimeError('The validation ledger of origin could not be read') from None


def bring_history():
    """A checkout brings only the release commit, and compared with itself no file ever changed."""
    if local.run('git', 'rev-parse', '--is-shallow-repository', capture=True).strip() != 'true':
        return
    commit = local.run('git', 'rev-parse', 'HEAD', capture=True).strip()
    try:
        local.run('git', 'fetch', '--unshallow', '--tags', 'origin', commit)
    except subprocess.CalledProcessError:
        raise RuntimeError('The history of this commit could not be read') from None


def refuse_ledger_gaps(listing):
    gaps = [item['subject'] for item in listing['items'] if item['kind'] != 'file' and item['state'] != 'valid']
    if gaps:
        raise RuntimeError(f'The spec ledger does not validate this commit: {", ".join(gaps)}')


def check_specs(dry_run):
    """A release stops on a commit with a changed file no spec covers or that the ledger does not
    validate. A dry run publishes nothing and usually rehearses a change that is still being
    validated: it says what is missing and goes on."""
    bring_ledger()
    bring_history()
    listing = local.spec_listing()
    for refuse in (local.refuse_files_without_spec, refuse_ledger_gaps):
        try:
            refuse(listing)
        except RuntimeError as refusal:
            if not dry_run:
                raise
            print(f'{refusal}. A release would stop here.', file=sys.stderr)


def release_credentials(held, dry_run):
    """The notary key of this run; None only for a dry run that was given no signing or notary secret."""
    if not os.environ.get(local.TAP_TOKEN):
        raise RuntimeError(f'A release in GitHub Actions needs {local.TAP_TOKEN}')
    if dry_run and SIGNING_P12 not in held and local.NOTARY_KEY not in held:
        return None
    credentials = tuple(held.get(name) for name in (local.NOTARY_KEY, local.NOTARY_KEY_ID, local.NOTARY_ISSUER))
    if not all(credentials):
        raise RuntimeError(f'A release in GitHub Actions needs {local.NOTARY_KEY}, {local.NOTARY_KEY_ID} and {local.NOTARY_ISSUER}')
    if not (held.get(SIGNING_P12) and held.get(SIGNING_P12_PASSWORD)):
        raise RuntimeError(f'A release in GitHub Actions needs {SIGNING_P12} and {SIGNING_P12_PASSWORD}')
    if not dry_run and SOURCE_TOKEN not in held:
        raise RuntimeError(f'A release in GitHub Actions needs {SOURCE_TOKEN}')
    return credentials


@contextlib.contextmanager
def remote_cache(key):
    """The key reaches Bazel in a file only the job reads, never in an argument: Bazel sends its options
    with the report of a build. Every build and test is reported with the release commit."""
    if not key:
        yield FROM_SCRATCH
        return
    with local.scratch('alondra-cache-') as temp:
        key_file = pathlib.Path(temp) / 'buildbuddy-api-key'
        descriptor = os.open(key_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, 'w') as handle:
            handle.write(f'{key}\n')
        reports = ('--config=report', f'--build_metadata=COMMIT_SHA={os.environ["GITHUB_SHA"]}')
        yield local.Cache(READ_CACHE, (NEVER_UPLOAD,), reports, ((CACHE_KEY_FILE, str(key_file)),))


def keychain_search_list():
    listing = local.run('security', 'list-keychains', '-d', 'user', capture=True)
    return [line.strip().strip('"') for line in listing.splitlines() if line.strip()]


def imported_identities(keychain):
    listing = local.run('security', 'find-identity', '-v', '-p', 'codesigning', keychain, capture=True)
    return {parts[1] for parts in (line.split() for line in listing.splitlines()) if len(parts) > 1 and parts[0].endswith(')')}


def security(verb, *args):
    """A failed command carries its arguments, and these hold passwords: only its verb may reach the public log."""
    try:
        local.run('security', verb, *args)
    except subprocess.CalledProcessError as failure:
        raise RuntimeError(f'security {verb} failed with exit code {failure.returncode}') from None


@contextlib.contextmanager
def temporary_keychain(held):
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
                handle.write(base64.b64decode(held[SIGNING_P12]))
            security('create-keychain', '-p', password, keychain)
            security('set-keychain-settings', '-lut', KEYCHAIN_LIFETIME_SECONDS, keychain)
            security('unlock-keychain', '-p', password, keychain)
            security('import', identity, '-P', held[SIGNING_P12_PASSWORD], '-T', '/usr/bin/codesign',
                     '-t', 'cert', '-f', 'pkcs12', '-k', keychain)
            security('list-keychains', '-d', 'user', '-s', keychain, *previous)
            imported = imported_identities(keychain)
            if imported != {local.IDENTITY}:
                missing = '' if imported else f': {SIGNING_P12} holds no certificate with its private key'
                raise RuntimeError(f'The imported identity is not the approved Developer ID identity{missing}')
            security('set-key-partition-list', '-S', 'apple-tool:,apple:,codesign:', '-s', '-k', password, keychain)
            yield local.Signing(local.IDENTITY, str(keychain))
        finally:
            local.run('security', 'list-keychains', '-d', 'user', '-s', *previous, check=False)
            local.run('security', 'delete-keychain', keychain, check=False)


def download_uploaded(uploaded, ver, source, output):
    """The archives and manifest of the release a job before this one uploaded; anything that does not
    match this commit, its manifest or a notarized release is refused."""
    assets = release.release_assets(uploaded['id'])
    if local.MANIFEST not in assets:
        raise RuntimeError('The uploaded release has no manifest')
    release.download_asset(assets[local.MANIFEST]['id'], output / local.MANIFEST)
    saved = json.loads((output / local.MANIFEST).read_text())
    if saved.get('version') != ver:
        raise RuntimeError('The release was prepared for another version')
    if saved.get('source') != source:
        raise RuntimeError('The release was prepared from another commit')
    if saved.get('notarized') is not True:
        raise RuntimeError('The uploaded release is not notarized')
    archives = saved.get('archives') or {}
    if set(archives) != {f'alondra-{ver}-{target}.tar.gz' for target in release.TARGETS} or set(archives) - set(assets):
        raise RuntimeError('The uploaded release is incomplete')
    for name, digest in archives.items():
        release.download_asset(assets[name]['id'], output / name)
        if release.sha(output / name) != digest:
            raise RuntimeError('Uploaded archive differs from its manifest')


def make_archives(ver, source, output, held, credentials, timings):
    with timings.step('build'):
        built = local.release_build(ver)
    with temporary_keychain(held) if credentials else contextlib.nullcontext(local.AD_HOC) as identity:
        local.package_targets(ver, built, output, identity, credentials, step=timings.step)
    local.write_manifest(ver, source, output, credentials is not None)


def run_release_tests():
    """One call per target, so a failure names its test."""
    for label in (local.WRAPPER_TEST, *local.RELEASE_ONLY_TESTS):
        try:
            local.bazel('test', local.TEST_WRAPPER, label)
        except subprocess.CalledProcessError:
            raise RuntimeError(f'The test {label} did not pass') from None


def release_job(ver, dry_run, output, timings, held):
    tag = f'alondra-v{ver}'
    tagged, uploaded = False, None
    with timings.step('checks'):
        source = local.check_source(ver, on_main=not dry_run)
        credentials = release_credentials(held, dry_run)
        if not dry_run:
            tagged = tag_exists(tag, source)
            uploaded = release.lookup_release(tag)
        if uploaded is not None:
            download_uploaded(uploaded, ver, source, output)
            if tagged and not uploaded['draft'] and release.published_formula()[0] == release.render(ver, output):
                return f'{tag} is already published'
        check_specs(dry_run)
    if uploaded is None:
        make_archives(ver, source, output, held, credentials, timings)
    with timings.step('tests'):
        run_release_tests()
    with timings.step('rehearsal'):
        local.rehearse_upgrade(ver, output, signed=credentials is not None)
        local.verify_prepared(ver, source, output)
    if dry_run:
        return f'Prepared and rehearsed without publishing: {output}'
    if uploaded is None:
        with timings.step('upload'):
            release.upload_draft(ver, output)
    if not tagged:
        with timings.step('tag'):
            create_tag(tag, ver, source, held[SOURCE_TOKEN])
    with timings.step('publish'):
        release.publish(ver, output)
    return f'Published {tag}'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version')
    parser.add_argument('--dry-run', action='store_true',
                        help='Go through every step but the upload, the tag and the publication; sign ad hoc and skip notarization when no secret is set')
    args = parser.parse_args()
    require_actions()
    ver = release.version(args.version)
    held = take_secrets()
    base = pathlib.Path(os.environ.get('ALONDRA_RELEASE_DIR') or pathlib.Path(os.environ.get('RUNNER_TEMP') or tempfile.gettempdir()) / 'alondra-release' / ver)
    output = base.resolve()
    output.mkdir(parents=True, mode=0o700)
    timings = Timings()
    try:
        with remote_cache(held.get(CACHE_KEY)) as local.CACHE:
            outcome = release_job(ver, args.dry_run, output, timings, held)
    finally:
        timings.report(output, args.dry_run)
    print(outcome)


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f'Release job stopped: {error}', file=sys.stderr)
        sys.exit(1)
