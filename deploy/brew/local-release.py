#!/usr/bin/env python3
# implements: fake-hosts/real-hosts/the-tests-on-real-hosts-do-not-come-back
# implements: ci/release-from-ci
"""A whole release on the maintainer's Mac, the reserve for a day GitHub Actions cannot make one
(ci-release.py); never exports signing keys or starts hosted jobs."""
import argparse
import collections
import contextlib
import fcntl
import importlib.util
import json
import os
import pathlib
import platform
import plistlib
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

import release

_REHEARSAL = importlib.util.spec_from_file_location('upgrade_rehearsal', pathlib.Path(__file__).resolve().with_name('upgrade-rehearsal.py'))
rehearsal = importlib.util.module_from_spec(_REHEARSAL)
_REHEARSAL.loader.exec_module(rehearsal)

# implements: ci/changed-files
# implements: apple-beta/with-each-release

ROOT = pathlib.Path(__file__).resolve().parents[2]
IDENTITY = '137E48D7AF54AAA3DFC56B9820DACC897C20AF15'
TEAM = '658YBSK6MG'
LOW_FREE = 8 * 1024**3
REHEARSAL = 'upgrade-rehearsal.json'
MANIFEST = 'manifest.json'
UNFINISHED_MANIFEST = MANIFEST + '.partial'
FRESH_SDK, PREVIOUS_DOCTOR = rehearsal.FRESH_SDK_CASE, rehearsal.READER_CASE
SDK_REHEARSAL = {'--sandbox-tool': '//tools/sandbox:alondra-sandbox'}
RELEASE_CONFIG = '--config=release'
# How a release uses the remote cache: configurations after the release one, options that must win over
# every other, last of all, options only a build or a test takes, and variables only Bazel gets.
Cache = collections.namedtuple('Cache', 'configs last reports environment', defaults=((), (), (), ()))
# What a release on this Mac compiles goes to the remote cache, so the next one starts from it.
CACHE = Cache(configs=('--config=upload',))
REPORTED = ('build', 'test')
# The repository's test wrapper and its guard, whatever --run_under the user's own bazelrc sets, and
# the test that fails when the tests ran under another one.
TEST_WRAPPER = '--run_under=//tools:test_tmpdir'
WRAPPER_TEST = '//tools:test_wrapper_test'
MAC_TESTS = 'tools/ci/pending_tests.py'
# What a release ships, by the name it ships under: the binaries `bazelisk test //crates/...` built
# and tested, in the same configuration, so the release never compiles them a second time.
RELEASE_TARGETS = {
    'alondra': '//crates/alondra:alondra',
    'alondrad': '//crates/alondrad:alondrad',
    'alondrad-launcher': '//crates/alondrad:alondrad-launcher',
    'alondra-spec': '//crates/alondra:alondra-spec',
    'alondra-host': '//agent-host:release_host',
    'alondra-codex-host': '//agent-host:codex_release_host',
    'alondra-antigravity-host': '//agent-host:antigravity_release_host',
}
SPEC_VALIDATOR = '//crates/alondra:alondra-spec'
CHANGED_FILES_RULE = 'specs/ci/changed-files.feature'
HOST_IDENTIFIER = 'com.bitomule.alondra-host'
CODEX_HOST_IDENTIFIER = 'com.bitomule.alondra-codex-host'
ANTIGRAVITY_HOST_IDENTIFIER = 'com.bitomule.alondra-antigravity-host'
# What signs a binary: the identity codesign is given, and the keychain it is searched in when it is
# not one of the user's own. Ad hoc has no identity, no authority and no secure timestamp.
Signing = collections.namedtuple('Signing', 'identity keychain', defaults=(None,))
DEVELOPER_ID = Signing(IDENTITY)
AD_HOC = Signing('-')
# An App Store Connect API key notarizes what is signed; without one a release only signs.
PACKAGE_AD_HOC = 'ALONDRA_PACKAGE_AD_HOC'
NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER = 'ALONDRA_NOTARY_KEY', 'ALONDRA_NOTARY_KEY_ID', 'ALONDRA_NOTARY_ISSUER'
ACCEPTED = 'Accepted'
# The token `gh` reads and writes the tap with. No Bazel call, and so no test, gets it.
TAP_TOKEN = 'GH_TOKEN'
SIGNED_HOSTS = {'alondra-host': HOST_IDENTIFIER, 'alondra-codex-host': CODEX_HOST_IDENTIFIER,
                'alondra-antigravity-host': ANTIGRAVITY_HOST_IDENTIFIER}
# V8 compiles JavaScript at run time; the hardened runtime allows it only with this entitlement.
HOST_ENTITLEMENTS = ROOT / 'agent-host/host-entitlements.plist'


# The release is complete and only its TestFlight beta is missing.
BETA_FAILED = 3
APPLE_BETA = ROOT / 'deploy/apple/beta.py'
NOTIFICATION = 'on run argv\ndisplay notification (item 1 of argv) with title (item 2 of argv)\nend run'


def run(*args, capture=False, env=None, check=True, errors=False):
    """`errors` keeps what the program says on stderr for the CalledProcessError a failure raises."""
    return subprocess.run(list(map(str, args)), cwd=ROOT, env=env, check=check, text=True,
                          stdout=subprocess.PIPE if capture else None, stderr=subprocess.PIPE if errors else None).stdout


def bazel_environment():
    return {name: value for name, value in os.environ.items() if name != TAP_TOKEN} | dict(CACHE.environment)


def bazel(command, *args, capture=False):
    """Every Bazel call of a release, in the release configuration: compiled from scratch, never
    incrementally like the edit loop, so the tests and the shipped binaries share one build."""
    reports = CACHE.reports if command in REPORTED else ()
    return run('bazelisk', command, RELEASE_CONFIG, *CACHE.configs, *reports, *args, *CACHE.last, capture=capture, env=bazel_environment())


def changed_since():
    """The commit a release compares its files with: the previous release, or the commit that brought
    the rule that every changed file has a spec when that one is later."""
    rule = run('git', 'log', '--first-parent', '--diff-filter=A', '--format=%H', '-1', '--', CHANGED_FILES_RULE, capture=True).strip()
    tag = run('git', 'describe', '--tags', '--abbrev=0', '--match', 'alondra-v*', 'HEAD', capture=True, check=False).strip()
    if not rule:
        raise RuntimeError(f'No commit of this history adds {CHANGED_FILES_RULE}: the checkout is not complete')
    if tag:
        common = run('git', 'merge-base', rule, tag, capture=True).strip()
        if common == rule:
            return tag
    return rule


def spec_listing():
    """What `alondra-spec`, built from this commit, lists as left to validate since the last release."""
    bazel('build', SPEC_VALIDATOR)
    listing = json.loads(run(bazel_file(SPEC_VALIDATOR), 'validate', '--json', '--base', changed_since(), capture=True, check=False))
    if listing.get('status') == 'unreadable':
        raise RuntimeError(f'The specs of this commit cannot be read: {"; ".join(problem["message"] for problem in listing["problems"])}')
    return listing


def refuse_files_without_spec(listing):
    files = [item['subject'] for item in listing['items'] if item['kind'] == 'file']
    if files:
        raise RuntimeError(f'These changed files have no spec: {", ".join(files)}')


def unvalidated_suites():
    """The commands that run the tests Probata lists as not valid on this commit: one `alondra spec run`,
    which runs each expired test once and records it. Compositions and judgments are recorded by a
    session that judges them, never by a release."""
    listing = json.loads(run('alondra', 'spec', 'validate', '--json', capture=True, check=False))
    if any(item['kind'] == 'test' and item['state'] != 'valid' for item in listing['items']):
        return [['alondra', 'spec', 'run']]
    return []


def run_mac_tests():
    """Linux never runs the tests of the apps nor those that need macOS: the Mac that publishes does."""
    try:
        run(sys.executable, MAC_TESTS, 'mac', *CACHE.configs, *CACHE.reports, *CACHE.last, env=bazel_environment())
    except subprocess.CalledProcessError:
        raise RuntimeError('A test of the apps or of macOS did not pass') from None


def release_checks():
    for command in unvalidated_suites():
        run(*command)
    bazel('test', TEST_WRAPPER, '//deploy/brew/...', WRAPPER_TEST)
    run_mac_tests()


def local_guard():
    release.refuse_in_actions()


def preflight(ver, retry_source=None):
    local_guard()
    return check_source(ver, retry_source)


def check_source(ver, retry_source=None, on_main=True):
    release.version(ver)
    data = tomllib.loads((ROOT / 'Cargo.toml').read_text())
    if data['workspace']['package']['version'] != ver:
        raise RuntimeError('Bump Cargo version in a reviewed PR first')
    if run('git', 'status', '--porcelain', capture=True).strip():
        raise RuntimeError('Working tree must be clean')
    run('git', 'fetch', 'origin', 'main')
    source = run('git', 'rev-parse', 'HEAD', capture=True).strip()
    if retry_source is not None and source != retry_source:
        raise RuntimeError('Retry from a clean checkout of the original manifest source commit')
    if on_main:
        try:
            run('git', 'merge-base', '--is-ancestor', 'HEAD', 'origin/main')
        except subprocess.CalledProcessError:
            raise RuntimeError('Release source must be a commit already on origin/main') from None
    return source


def tag_state(ver, source, retry):
    tag = f'alondra-v{ver}'
    remote = run('git', 'ls-remote', 'origin', f'refs/tags/{tag}',
                 f'refs/tags/{tag}^{{}}', capture=True)
    local = run('git', 'tag', '--list', tag, capture=True).strip()
    if not retry and (remote.strip() or local):
        raise RuntimeError('Tag exists; use --retry-publish with the original prepared artifacts')
    if retry:
        refs = dict(line.split()[::-1] for line in remote.splitlines())
        remote_source = refs.get(f'refs/tags/{tag}^{{}}', refs.get(f'refs/tags/{tag}'))
        if remote_source and remote_source != source:
            raise RuntimeError('Remote tag points to another source; refusing publication')
        if local and run('git', 'rev-parse', f'{tag}^{{commit}}', capture=True).strip() != source:
            raise RuntimeError('Local tag points to another source; refusing publication')
    return bool(local), bool(remote.strip())


def require_disk_space(path):
    ancestor = path
    while not ancestor.exists():
        ancestor = ancestor.parent
    free = shutil.disk_usage(ancestor).free
    if free < LOW_FREE:
        raise RuntimeError(f'At least 8 GiB must be free on the volume containing {path}; '
                           f'only {free / 1024**3:.1f} GiB is available')


def manifest(ver, source, output, notarized=False):
    return {'schema': 1, 'version': ver, 'source': source,
            'validation': 'ARM native only; Apple Silicon exclusive release',
            'notarized': notarized,
            'archives': {f'alondra-{ver}-{target}.tar.gz': release.sha(output / f'alondra-{ver}-{target}.tar.gz')
                         for target in release.TARGETS}}


def bazel_file(label, *flags):
    execroot = pathlib.Path(bazel('info', 'execution_root', capture=True).strip())
    files = [line for line in bazel('cquery', *flags, '--output=files', label, capture=True).split()
             if not line.endswith('.ok') and not line.endswith('.manifest.json')]
    if len(files) != 1:
        raise RuntimeError(f'{label} does not build exactly one file: {files}')
    return execroot / files[0]


def release_build(ver):
    """Finds what ships among the outputs the tests just built: with the tests' flags, Bazel runs
    no new compile action for the Rust binaries."""
    bazel('build', *RELEASE_TARGETS.values())
    built = {name: bazel_file(label) for name, label in RELEASE_TARGETS.items()}
    check_versions(ver, built)
    for name in ('alondra-host', 'alondra-codex-host', 'alondra-antigravity-host'):
        built[name + '.json'] = built[name].with_name(name + '.manifest.json')
    return built


def closed_port():
    with socket.socket() as probe:
        probe.bind(('127.0.0.1', 0))
        return probe.getsockname()[1]


def check_versions(ver, built):
    """Never sign binaries that would report another version than the one being released."""
    with tempfile.TemporaryDirectory(prefix='alondra-release-version-') as home:
        environment = {'HOME': home, 'ALONDRA_HOME': str(pathlib.Path(home) / '.alondra'), 'ALONDRA_LANG': 'en',
                       'ALONDRA_PORT': str(closed_port()), 'PATH': '/usr/bin:/bin'}
        daemon = run(built['alondrad'], '--version', capture=True, env=environment).strip()
        cli = run(built['alondra'], '--version', capture=True, env=environment).strip()
    if daemon != f'alondrad {ver}':
        raise RuntimeError(f'alondrad reports {daemon!r}, not {ver}: bump version.bzl with Cargo.toml')
    if not cli.startswith(f'alondra {ver} '):
        raise RuntimeError(f'alondra reports {cli!r}, not {ver}: bump version.bzl with Cargo.toml')


def rehearse_upgrade(ver, output, signed=True):
    """The previous release must replace itself with these bytes on homes the two write, and the
    nodes it leaves keep their sessions. `signed` is False for a dry run's ad hoc signature."""
    archive = output / f'alondra-{ver}-{release.TARGETS[0]}.tar.gz'
    bazel('build', *SDK_REHEARSAL.values())
    artifacts = [value for flag, label in SDK_REHEARSAL.items() for value in (flag, bazel_file(label))]
    try:
        run(sys.executable, ROOT / 'deploy/brew/upgrade-rehearsal.py', '--new', archive, *artifacts,
            '--sdk-fixtures', ROOT / 'agent-host', '--output', output / REHEARSAL, *(() if signed else ('--ad-hoc',)), errors=True)
    except subprocess.CalledProcessError as error:
        raise RuntimeError(f'The upgrade rehearsal did not pass: {(error.stderr or "").strip()}') from None


def verify_rehearsal(ver, output):
    path = output / REHEARSAL
    if not path.is_file():
        raise RuntimeError('No upgrade rehearsal passed for these artifacts; prepare them again')
    saved = json.loads(path.read_text())
    archive = f'alondra-{ver}-{release.TARGETS[0]}.tar.gz'
    rehearsed = saved.get('archive') or {}
    if saved.get('to') != ver or rehearsed.get('name') != archive or rehearsed.get('sha256') != release.sha(output / archive):
        raise RuntimeError('The upgrade rehearsal ran on other bytes than the prepared archive; prepare them again')
    cases = saved.get('cases') or {}
    planned = rehearsal.chosen_cases(release.version(saved.get('from') or ''), sdk=True)
    missing = [case for case in planned if case not in cases]
    if missing:
        raise RuntimeError(f'The result of the upgrade rehearsal lacks {", ".join(missing)}; prepare the artifacts again')
    if not (cases[FRESH_SDK] or {}).get('session'):
        raise RuntimeError('The upgrade rehearsal did not run a task of a fresh install through its own Agent SDK host; prepare them again')
    reader = cases[PREVIOUS_DOCTOR] or {}
    if reader.get('doctor_exit_code') != 0 or not reader.get('options_sha256'):
        raise RuntimeError('The previous doctor did not read the HOME written by the new daemon; prepare them again')


def verify_prepared(ver, source, output):
    saved = json.loads((output / MANIFEST).read_text())
    expected = manifest(ver, source, output, saved.get('notarized', False))
    if 'notarized' not in saved:
        del expected['notarized']
    if saved != expected or not isinstance(expected.get('notarized', False), bool):
        raise RuntimeError('Prepared manifest/source/version/checksums differ; never rebuild a published version')
    release.render(ver, output)  # Same strict archive allowlist as the publisher.
    verify_rehearsal(ver, output)


def discard_unfinished_preparation(ver, output):
    """A preparation that stopped before its manifest was never publishable: only what a preparation
    itself writes is removed, so anything else in the directory stops the retry untouched."""
    if not output.exists():
        return
    if (output / MANIFEST).exists():
        raise RuntimeError(f'{output.name} holds a finished preparation; it is verified, never rebuilt over')
    owned = {REHEARSAL, UNFINISHED_MANIFEST, *(f'alondra-{ver}-{target}.tar.gz' for target in release.TARGETS)}
    strangers = sorted(entry.name for entry in output.iterdir() if entry.name not in owned)
    if strangers:
        raise RuntimeError(f'The release directory holds files no preparation writes ({", ".join(strangers)}); '
                           'move that directory aside before preparing again')
    for entry in output.iterdir():
        entry.unlink()


def finished_preparation(ver, source, output):
    """True when a complete preparation of exactly this source is already there to publish; a
    preparation that does not match is never replaced, whoever might have published its bytes."""
    if not (output / MANIFEST).exists():
        return False
    try:
        verify_prepared(ver, source, output)
    except (RuntimeError, ValueError, OSError) as error:
        raise RuntimeError(f'The prepared artifacts of {ver} do not match this source ({error}); '
                           'they are kept as they are: move the release directory aside to prepare again') from None
    return True


def smoke(ver, target, archive):
    release.validate_archive(archive)
    with tempfile.TemporaryDirectory(prefix='alondra-local-install-') as temp:
        prefix = pathlib.Path(temp).resolve()
        unpack = prefix / 'unpack'
        unpack.mkdir()
        with tarfile.open(archive) as tar:
            tar.extractall(unpack, filter='data')
        keg = prefix / 'Cellar/alondra' / ver
        binaries = keg / 'bin'
        assets = keg / 'libexec/alondra'
        binaries.mkdir(parents=True)
        assets.mkdir(parents=True)
        for name in SIGNED:
            shutil.move(unpack / name, binaries / name)
        for name in ('.claude-plugin', 'plugin', 'plugin-orchestrator', 'sdk', 'codex', 'antigravity'):
            shutil.move(unpack / name, assets / name)
        opt = prefix / 'opt/alondra'
        opt.parent.mkdir()
        opt.symlink_to(keg, target_is_directory=True)
        if target != 'aarch64-apple-darwin':
            raise RuntimeError(f'Unsupported release target: {target}; Alondra ships Apple Silicon only')
        arch = 'arm64'
        for name in SIGNED:
            binary = binaries / name
            if run('lipo', '-archs', binary, capture=True).strip() != arch:
                raise RuntimeError(f'Wrong architecture for {name}: expected {arch}')
            run('codesign', '--verify', '--strict', binary)
            run('/usr/bin/arch', f'-{arch}', binary, '--version' if name == 'alondrad-launcher' else '--help')
        for name, refusal in HOST_REFUSALS.items():
            host_smoke(assets / name, refusal)
        run(sys.executable, ROOT / 'deploy/brew/smoke-setup.py', opt)


# What each signed host prints when it starts with no bootstrap (agent-host/persistent-main.ts,
# agent-host/codex-main.ts, agent-host/antigravity-main.ts).
HOST_REFUSALS = {release.HOST: 'Alondra host startup refused', release.CODEX_HOST: 'Alondra Codex host startup refused',
                 release.ANTIGRAVITY_HOST: 'Alondra Antigravity host startup refused'}


def host_smoke(host, refusal):
    """The signed host runs under the hardened runtime with no Node on PATH: it starts, compiles its
    JavaScript and refuses a start that brings no bootstrap."""
    run('codesign', '--verify', '--strict', host)
    result = subprocess.run([str(host)], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                            env={'PATH': '/usr/bin:/bin'}, timeout=60)
    if result.returncode != 1 or refusal not in result.stdout + result.stderr:
        raise RuntimeError(f'The SDK host did not start under its signature: exit {result.returncode}, {(result.stdout + result.stderr).strip()[-300:]}')


# alondrad is a launchd agent: macOS shows its Local Network reason only from the Info.plist its
# build embeds and binds into the signature (crates/alondrad/build.rs, TN3179).
WITH_INFO_PLIST = {'com.bitomule.alondrad'}
# The launcher launchd runs carries alondrad's identity: macOS keeps the Local Network permission
# for that identity at the launcher's fixed path, and the privacy settings keep naming alondrad.
SIGNED = {'alondra': 'com.bitomule.alondra', 'alondrad': 'com.bitomule.alondrad', 'alondrad-launcher': 'com.bitomule.alondrad',
          'alondra-spec': 'com.bitomule.alondra-spec'}


def check_signature(details, identifier):
    if not all(value in details for value in (f'TeamIdentifier={TEAM}',
                'Authority=Developer ID Application:', 'Timestamp=')):
        raise RuntimeError('Unexpected signing identity/team or missing secure timestamp')
    if f'Identifier={identifier}\n' not in details + '\n':
        raise RuntimeError(f'Signed with another identifier than {identifier}')
    if identifier in WITH_INFO_PLIST and 'Info.plist entries=' not in details:
        raise RuntimeError(f'{identifier} lost its embedded Info.plist: macOS would not show why it needs Local Network')


def sign(binary, identifier, entitlements=None, signing=DEVELOPER_ID):
    ad_hoc = signing.identity == AD_HOC.identity
    run('codesign', '--force', '--options', 'runtime', '--timestamp=none' if ad_hoc else '--timestamp',
        '--sign', signing.identity, *(('--keychain', signing.keychain) if signing.keychain else ()),
        '--identifier', identifier, *(('--entitlements', entitlements) if entitlements else ()), binary)
    run('codesign', '--verify', '--strict', binary)
    details = subprocess.run(['codesign', '--display', '--verbose=4', str(binary)],
                             check=True, text=True, capture_output=True).stderr
    if not ad_hoc:
        check_signature(details, identifier)
    granted = subprocess.run(['codesign', '--display', '--entitlements', ':-', str(binary)],
                             check=True, capture_output=True).stdout
    expected = plistlib.loads(entitlements.read_bytes()) if entitlements else {}
    if (plistlib.loads(granted) if granted.strip() else {}) != expected:
        raise RuntimeError(f'{identifier} carries other entitlements than {entitlements or "none"}')



def notary_credentials(environment=None):
    """The API key a release notarizes with, or None when none is set: a local release then only signs."""
    environment = os.environ if environment is None else environment
    if not environment.get(NOTARY_KEY):
        return None
    if not (environment.get(NOTARY_KEY_ID) and environment.get(NOTARY_ISSUER)):
        raise RuntimeError(f'{NOTARY_KEY} needs {NOTARY_KEY_ID} and {NOTARY_ISSUER}')
    return environment[NOTARY_KEY], environment[NOTARY_KEY_ID], environment[NOTARY_ISSUER]


def scratch(prefix):
    """A directory that is removed when its block ends; in a job it lives under the runner's own."""
    return tempfile.TemporaryDirectory(prefix=prefix, dir=os.environ.get('RUNNER_TEMP') or None)


def notarize(payload, names, credentials):
    """Sends the signed binaries of one target to Apple's notary service as one zip and waits for the
    verdict; nothing is packaged unless it is Accepted."""
    key, key_id, issuer = credentials
    with scratch('alondra-notary-') as temp:
        temp = pathlib.Path(temp)
        key_file = temp / 'AuthKey.p8'
        descriptor = os.open(key_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, 'w') as handle:
            handle.write(key)
        submission = temp / 'signed.zip'
        with zipfile.ZipFile(submission, 'w', zipfile.ZIP_DEFLATED) as bundle:
            for name in names:
                bundle.write(payload / name, name)
        output = run('xcrun', 'notarytool', 'submit', submission, '--key', key_file, '--key-id', key_id,
                     '--issuer', issuer, '--wait', '--output-format', 'json', capture=True, check=False)
    try:
        verdict = json.loads(output)
    except ValueError:
        raise RuntimeError('notarytool returned no verdict') from None
    if verdict.get('status') != ACCEPTED:
        raise RuntimeError(f'Notarization was not accepted: {verdict.get("status")} (submission {verdict.get("id")})')


def sign_payload(built, payload, signing):
    for name, identifier in SIGNED.items():
        shutil.copyfile(built[name], payload / name)
        (payload / name).chmod(0o755)
        sign(payload / name, identifier, signing=signing)
    for name, identifier in SIGNED_HOSTS.items():
        shutil.copyfile(built[name], payload / name)
        (payload / name).chmod(0o755)
        sign(payload / name, identifier, HOST_ENTITLEMENTS, signing)


def quiet(name):
    return contextlib.nullcontext()


def package_targets(ver, built, output, signing, credentials, step=quiet):
    """Signs, notarizes when there is a key, packages and smoke-tests the archive of every target;
    `step` is entered around each stage so a caller can time them."""
    for target in release.TARGETS:
        with scratch('alondra-local-sign-') as temp:
            payload = pathlib.Path(temp)
            with step('sign'):
                sign_payload(built, payload, signing)
            if credentials:
                with step('notarize'):
                    notarize(payload, [*SIGNED, *SIGNED_HOSTS], credentials)
            with step('package'):
                run('bash', 'deploy/brew/package-cli.sh', ver, target, payload / 'alondra', payload / 'alondrad',
                    payload / 'alondrad-launcher', payload / 'alondra-spec', payload / 'alondra-host', built['alondra-host.json'],
                    payload / 'alondra-codex-host', built['alondra-codex-host.json'],
                    payload / 'alondra-antigravity-host', built['alondra-antigravity-host.json'], output,
                    env={**os.environ, PACKAGE_AD_HOC: '1'} if signing == AD_HOC else None)
        with step('smoke'):
            smoke(ver, target, output / f'alondra-{ver}-{target}.tar.gz')


def write_manifest(ver, source, output, notarized):
    unfinished = output / UNFINISHED_MANIFEST
    unfinished.write_text(json.dumps(manifest(ver, source, output, notarized), indent=2) + '\n')
    unfinished.replace(output / MANIFEST)


def prepare(ver, source, output):
    local_guard()
    if platform.system() != 'Darwin' or platform.machine() != 'arm64':
        raise RuntimeError('Preparation requires this Apple Silicon Mac')
    # Check the destination volume before creating artifacts or starting tests/builds.
    require_disk_space(output)
    identities = run('security', 'find-identity', '-v', '-p', 'codesigning', capture=True)
    if not any(len(parts := line.split()) > 1 and parts[1] == IDENTITY for line in identities.splitlines()):
        raise RuntimeError('The approved Developer ID identity is not available in the local keychain')
    credentials = notary_credentials()
    discard_unfinished_preparation(ver, output)
    output.mkdir(parents=True, exist_ok=True)
    output.chmod(0o700)
    refuse_files_without_spec(spec_listing())
    release_checks()
    built = release_build(ver)
    package_targets(ver, built, output, DEVELOPER_ID, credentials)
    rehearse_upgrade(ver, output)
    write_manifest(ver, source, output, credentials is not None)
    verify_prepared(ver, source, output)
    print(f'Prepared immutable release artifacts: {output}')


def publish(ver, source, output, retry=False):
    local_guard()
    verify_prepared(ver, source, output)
    # Repeat immediately before tag creation: the source may have changed during builds.
    if preflight(ver, retry_source=source if retry else None) != source:
        raise RuntimeError('Source changed during preparation')
    local, remote = tag_state(ver, source, retry=retry)
    tag = f'alondra-v{ver}'
    if not local:
        run('git', 'tag', '-a', tag, source, '-m', f'Alondra {ver}')
    if not remote:
        run('git', 'push', 'origin', f'refs/tags/{tag}')
    release.publish(ver, output)


def apple_beta():
    """deploy/apple/beta.py, loaded only by a release of this Mac: the one GitHub makes has no beta."""
    spec = importlib.util.spec_from_file_location('apple_beta', APPLE_BETA)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def publish_beta(ver, beta, notes):
    """The TestFlight beta of a release that is already complete, which no fault of the beta changes."""
    try:
        print(beta.publish(notes), flush=True)
        return 0
    except Exception as error:
        reason = str(error)
    with contextlib.suppress(OSError):
        run('osascript', '-e', NOTIFICATION, reason, f'Alondra {ver}: no TestFlight beta', check=False)
    print(f'Alondra {ver} is published, but its TestFlight beta is not: {reason}. Retry with: make beta', file=sys.stderr)
    return BETA_FAILED


def worktree_lock_state():
    """Whether this checkout is a linked worktree, and whether something locked it already."""
    listing = run('git', 'worktree', 'list', '--porcelain', capture=True)
    root = os.path.realpath(ROOT)
    for index, block in enumerate(listing.strip().split('\n\n')):
        lines = block.splitlines()
        if lines and os.path.realpath(lines[0].removeprefix('worktree ')) == root:
            return index > 0, any(line == 'locked' or line.startswith('locked ') for line in lines)
    return False, False


@contextlib.contextmanager
def locked_worktree(ver):
    """Locks the linked worktree the release runs in until it ends, however it ends, so no sweep
    removes it once its branch is pushed. A lock someone else holds stays theirs."""
    linked, locked = worktree_lock_state()
    if not linked or locked:
        yield
        return
    run('git', 'worktree', 'lock', '--reason', f'the release of Alondra {ver} runs here', ROOT)
    try:
        yield
    finally:
        run('git', 'worktree', 'unlock', ROOT, check=False)


def main():
    local_guard()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version')
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument('--prepare', action='store_true', help='Build, verify and preserve artifacts without tagging or publishing')
    modes.add_argument('--retry-publish', action='store_true', help='Publish only the original prepared bytes; never rebuild or sign')
    parser.add_argument('--beta-notes', type=pathlib.Path, help='What testers read if the apps changed and a TestFlight beta goes out, one [locale] section per language')
    args = parser.parse_args()
    ver = release.version(args.version)
    beta = apple_beta()
    beta_notes = beta.read_notes(args.beta_notes) if args.beta_notes else None
    output = pathlib.Path(os.environ.get('ALONDRA_RELEASE_DIR', str(pathlib.Path.home() / 'Library/Caches/Alondra/releases' / ver))).expanduser().resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with open(output.parent / (output.name + '.release.lock'), 'a') as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError('Another local release of this version is running') from None
        with locked_worktree(ver):
            retry_source = None
            if args.retry_publish:
                retry_source = json.loads((output / MANIFEST).read_text())['source']
                verify_prepared(ver, retry_source, output)
            source = preflight(ver, retry_source=retry_source)
            tag_state(ver, source, args.retry_publish)
            if not args.retry_publish:
                if finished_preparation(ver, source, output):
                    print(f'Reusing the verified artifacts already prepared: {output}')
                else:
                    prepare(ver, source, output)
            if args.prepare:
                return 0
            publish(ver, source, output, retry=args.retry_publish)
            return publish_beta(ver, beta, beta_notes)


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (RuntimeError, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f'Local release stopped: {error}', file=sys.stderr)
        sys.exit(1)
