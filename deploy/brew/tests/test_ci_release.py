#!/usr/bin/env python3
import base64
import contextlib
import importlib.util
import io
import json
import os
import pathlib
import platform
import sys
import tempfile
import unittest
from unittest.mock import patch

REPO_ROOT = (pathlib.Path(os.environ['TEST_SRCDIR']) / os.environ['TEST_WORKSPACE']
             if 'TEST_SRCDIR' in os.environ else pathlib.Path(__file__).resolve().parents[3])
BREW = REPO_ROOT / 'deploy/brew'
sys.path.insert(0, str(BREW))
sys.path.insert(0, str(BREW / 'tests/fakes'))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ci = load('ci_release', BREW / 'ci-release.py')
programs = load('programs', BREW / 'tests/fakes/programs.py')
local, release = ci.local, ci.release
TAG = 'alondra-v0.4.0'
ARCHIVE = f'alondra-0.4.0-{release.TARGETS[0]}.tar.gz'
SECRETS = {'ALONDRA_SIGNING_P12': 'aWRlbnRpdHk=', 'ALONDRA_SIGNING_P12_PASSWORD': 'p12-password',
           'ALONDRA_NOTARY_KEY': '-----BEGIN {0}-----\nkey\n-----END {0}-----\n'.format('PRIVATE KEY'),
           'ALONDRA_NOTARY_KEY_ID': 'KEYID00001', 'ALONDRA_NOTARY_ISSUER': '00000000-0000-0000-0000-0000000000aa'}
TOKENS = {'GH_TOKEN': 'tap-token', 'ALONDRA_SOURCE_TOKEN': 'source-token'}
CACHE_KEY = {'BUILDBUDDY_API_KEY': 'cache-key'}
COMMIT = '0123456789abcdef0123456789abcdef01234567'
EVERY_SECRET = (*SECRETS, *TOKENS, *CACHE_KEY)


class Job(unittest.TestCase):
    """A release job on a runner, or the maintainer's Mac, with doubles for every program it runs."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = pathlib.Path(temp.name).resolve()
        self.runner = self.root / 'runner'
        self.runner.mkdir()
        self.summary = self.root / 'summary.md'
        self.runs = 0
        (self.root / 'world').mkdir()
        self.world = programs.World(self.root / 'world', release, local)
        self.world.install(self)
        self.smoked = []
        self.environment = patch.dict(os.environ, {'GITHUB_ACTIONS': 'true', 'RUNNER_TEMP': str(self.runner),
                                                   'GITHUB_STEP_SUMMARY': str(self.summary), 'GITHUB_SHA': COMMIT})
        self.environment.start()
        self.addCleanup(self.environment.stop)
        for name in EVERY_SECRET:
            os.environ.pop(name, None)
        patch.object(local, 'smoke', side_effect=lambda ver, target, archive: self.smoked.append(archive.name)).start()
        patch.object(local, 'CACHE', local.CACHE).start()
        self.addCleanup(patch.stopall)
        self.given = {'GH_TOKEN': 'read-token'}

    def with_secrets(self):
        self.given = {**SECRETS, **TOKENS}

    def job(self, *arguments, version='0.4.0', quiet=True):
        self.runs += 1
        for name in EVERY_SECRET:
            os.environ.pop(name, None)
        os.environ.update(self.given)
        os.environ['ALONDRA_RELEASE_DIR'] = str(self.root / f'release-{self.runs}')
        with patch.object(sys, 'argv', ['ci-release.py', version, *arguments]), \
             contextlib.redirect_stdout(io.StringIO()) if quiet else contextlib.nullcontext():
            ci.main()
        return pathlib.Path(os.environ['ALONDRA_RELEASE_DIR'])

    def refused(self, error, message, *arguments):
        with self.assertRaisesRegex(error, message):
            self.job(*arguments)

    def shipped(self):
        labels = set(local.RELEASE_TARGETS.values()) - {local.SPEC_VALIDATOR}
        return [call for call in self.world.commands('bazelisk') if labels & set(call)]

    def assert_nothing_built_or_sent(self):
        self.assertEqual(self.shipped(), [])
        self.assertEqual(self.world.signed, [])
        self.assert_only_reads()

    def assert_only_reads(self):
        self.assertEqual(self.world.tap.mutations(), [])
        self.assertEqual(self.world.repository.requests, [])
        self.assertEqual(self.world.tags, {})

    def seconds(self):
        return json.loads((self.root / f'release-{self.runs}' / ci.TIMINGS).read_text())

    def manifest(self):
        return json.loads(self.world.tap.asset_files(TAG)[release.MANIFEST])


class CiReleaseTests(Job):
    # spec: ci/release-from-ci/ci-publishes-the-release
    def test_a_release_job_publishes_signed_notarized_and_rehearsed_archives(self):
        self.with_secrets()
        entered = []
        step = ci.Timings.step
        with patch.object(ci.Timings, 'step', lambda timings, name: entered.append(name) or step(timings, name)):
            self.job()
        self.assertEqual(entered, ['checks', 'build', 'sign', 'notarize', 'package', 'smoke', 'tests', 'rehearsal', 'upload', 'tag', 'publish'])
        world, tap = self.world, self.world.tap
        self.assertEqual(world.tags, {TAG: 'c0ffee'})
        self.assertEqual(list(world.repository.objects.values()), [{'tag': TAG, 'message': 'Alondra 0.4.0', 'object': 'c0ffee', 'type': 'commit'}])
        self.assertIs(tap.draft(TAG)['draft'], False)
        files = tap.asset_files(TAG)
        self.assertEqual(set(files), {ARCHIVE, release.MANIFEST})
        digest = release.hashlib.sha256(files[ARCHIVE]).hexdigest()
        manifest = self.manifest()
        self.assertEqual((manifest['source'], manifest['notarized'], manifest['archives']), ('c0ffee', True, {ARCHIVE: digest}))
        formula = base64.b64decode(tap.formula['content']).decode()
        self.assertIn('version "0.4.0"', formula)
        self.assertIn(f'sha256 "{digest}"', formula)
        self.assertEqual([call for call in world.commands('git') if call[1] in ('push', 'tag')], [], 'the tag goes through the API')
        tested = [label for call in world.commands('bazelisk') if 'test' in call for label in call if label == local.WRAPPER_TEST]
        self.assertEqual(tested, [local.WRAPPER_TEST])

    # spec: ci/release-from-ci/ci-publishes-the-release
    def test_only_the_tag_is_written_with_the_token_of_the_source_repository(self):
        self.with_secrets()
        self.job()
        used = {(argv[4], environment['GH_TOKEN']) for argv, environment in self.world.environments if argv[0] == 'gh' and '--method' in argv}
        source = f'repos/{programs.SOURCE}/'
        self.assertEqual({endpoint for endpoint, token in used if token == 'source-token'}, {f'{source}git/tags', f'{source}git/refs'})
        self.assertEqual({token for endpoint, token in used if not endpoint.startswith(source)}, {'tap-token'})
        for argv in self.world.calls:
            self.assertFalse([value for value in TOKENS.values() if any(value in argument for argument in argv)], argv)

    # spec: ci/mac-tests-before-publishing/a-mac-test-that-fails-stops-what-was-going-to-be-published
    # spec: ci/release-from-ci/nothing-leaves-before-the-rehearsal
    def test_a_release_that_fails_its_tests_or_its_rehearsal_leaves_nothing_behind(self):
        failing = local.WRAPPER_TEST

        def without_fresh_sdk(record):
            del record['cases']['fresh-sdk']
            return record

        def of_other_bytes(record):
            record['archive']['sha256'] = '0' * 64
            return record
        same = self.world.rehearsed
        cases = {
            failing: {'failing_tests': {failing}},
            'A test of the apps or of macOS did not pass': {'failing_mac_tests': True},
            'case sdk-upgrade': {'failing_case': 'sdk-upgrade'},
            'lacks fresh-sdk': {'rehearsed': without_fresh_sdk},
            'ran on other bytes than the prepared archive': {'rehearsed': of_other_bytes},
        }
        self.with_secrets()
        for message, world in cases.items():
            with self.subTest(message):
                self.world.failing_tests, self.world.failing_case, self.world.rehearsed = set(), None, same
                self.world.failing_mac_tests = False
                for name, value in world.items():
                    setattr(self.world, name, value)
                self.refused(RuntimeError, message)
                self.assert_only_reads()
                self.assertTrue(self.world.signed, 'the archives were made before their tests')

    # spec: ci/release-from-ci/tests-hold-no-secret
    def test_the_tests_and_the_rehearsal_run_without_the_secrets_of_the_job(self):
        self.with_secrets()
        self.given |= CACHE_KEY
        self.job()
        held = lambda environment: {name for name in EVERY_SECRET if name in environment}
        tests = [environment for argv, environment in self.world.environments if argv[0] == 'bazelisk' and 'test' in argv]
        self.assertEqual(len(tests), 1)
        script = lambda name: [environment for argv, environment in self.world.environments if argv[0] == sys.executable and argv[1].endswith(name)]
        [mac_tests] = script('pending_tests.py')
        [rehearsal] = script('upgrade-rehearsal.py')
        self.assertEqual(held(mac_tests), set())
        [mac_call] = [call for call in self.world.commands(sys.executable) if call[1].endswith('pending_tests.py')]
        self.assertEqual(mac_call[-1], ci.NEVER_UPLOAD)
        self.assertEqual([held(environment) for environment in tests], [set()] * len(tests))
        self.assertEqual(held(rehearsal), {'GH_TOKEN'})
        self.assertEqual(rehearsal['GH_TOKEN'], 'tap-token')
        server = [held(environment) for argv, environment in self.world.environments if argv[0] == 'bazelisk']
        self.assertEqual(server, [set()] * len(server), 'the Bazel server a test runs under was started without them')

    # spec: ci/release-from-ci/build-reads-the-cache
    def test_with_the_key_every_bazel_call_reads_the_cache_and_never_writes_to_it(self):
        self.with_secrets()
        self.given |= CACHE_KEY
        seen = []
        real = self.world.bazel

        def bazel(args):
            key_file = pathlib.Path(self.world.environment['BUILDBUDDY_API_KEY_FILE'])
            seen.append((key_file, key_file.stat().st_mode & 0o777, key_file.read_text(), args))
            return real(args)
        for status in ('Accepted', 'Invalid'):
            self.world.notary_status = status
            seen.clear()
            with self.subTest(status), patch.object(self.world, 'bazel', bazel):
                if status == 'Accepted':
                    self.job()
                else:
                    self.world.tap.releases.clear()
                    self.world.tags.clear()
                    self.refused(RuntimeError, 'Notarization was not accepted')
                self.assertTrue(seen)
                for key_file, mode, text, args in seen:
                    self.assertTrue(key_file.is_relative_to(self.runner))
                    self.assertEqual((mode, text), (0o600, 'cache-key\n'))
                    self.assertLess(args.index('--config=ci'), args.index('--config=buildbuddy'))
                    self.assertIn('--config=buildbuddy-key', args)
                    self.assertLess(args.index('--config=ci'), args.index('--jobs=48'), 'the last --jobs wins')
                    self.assertIn('--local_resources=cpu=2', args)
                    self.assertEqual(args[-1], '--noremote_upload_local_results')
                    self.assertFalse(key_file.exists())
        self.assertEqual(list(self.runner.iterdir()), [])
        self.assertFalse([call for call in self.world.calls if any('cache-key' in argument for argument in call)])

    # spec: ci/buildbuddy/release-reports
    def test_with_the_key_every_build_and_test_is_reported_and_nothing_else(self):
        self.with_secrets()
        self.given |= CACHE_KEY
        self.job()
        reports = {}
        for call in self.world.commands('bazelisk'):
            options = [argument for argument in call if argument == '--config=report' or argument.startswith('--build_metadata=')]
            reports.setdefault(call[1], []).append(options)
        reported = ['--config=report', f'--build_metadata=COMMIT_SHA={COMMIT}']
        self.assertLessEqual({'build', 'test', 'info', 'cquery'}, set(reports))
        for command, options in reports.items():
            self.assertEqual(options, [reported if command in ('build', 'test') else []] * len(options), command)

    # spec: ci/buildbuddy/release-reports
    def test_without_the_key_nothing_is_reported(self):
        self.with_secrets()
        self.job()
        self.assertFalse([call for call in self.world.commands('bazelisk') if '--config=report' in call])

    # spec: ci/buildbuddy/key-is-never-an-option
    def test_the_key_is_neither_an_option_nor_a_variable_of_bazel(self):
        self.with_secrets()
        self.given |= CACHE_KEY
        self.job()
        runs_bazel = lambda argv: argv[0] == 'bazelisk' or (argv[0] == sys.executable and argv[1].endswith('pending_tests.py'))
        calls = [(argv, environment) for argv, environment in self.world.environments if runs_bazel(argv)]
        self.assertTrue(calls)
        for argv, environment in calls:
            self.assertFalse([argument for argument in argv if '_header' in argument or 'cache-key' in argument])
            self.assertNotIn('BUILDBUDDY_API_KEY', environment)
            self.assertNotIn('cache-key', environment.values())
        others = [environment for argv, environment in self.world.environments if not runs_bazel(argv)]
        self.assertFalse([environment for environment in others if 'BUILDBUDDY_API_KEY_FILE' in environment])

    # spec: ci/release-from-ci/build-reads-the-cache
    def test_without_the_key_every_bazel_call_compiles_from_scratch(self):
        self.with_secrets()
        self.job()
        calls = self.world.commands('bazelisk')
        self.assertTrue(calls)
        for call in calls:
            self.assertEqual([argument for argument in call if 'config' in argument or 'remote' in argument or 'bazelrc' in argument],
                             ['--config=release', '--config=ci'])

    # spec: ci/release-from-ci/ci-needs-the-ledger
    def test_a_commit_whose_suites_were_not_validated_is_refused_before_building(self):
        self.with_secrets()
        self.world.ledger = ['legacy/all-tests']
        self.refused(RuntimeError, 'The spec ledger does not validate this commit: legacy/all-tests')
        self.assert_nothing_built_or_sent()

    # spec: ci/changed-files/release-refuses-uncovered
    def test_a_changed_file_without_a_spec_is_refused_before_building(self):
        self.with_secrets()
        self.world.without_spec = ['tools/report.py']
        self.refused(RuntimeError, 'These changed files have no spec: tools/report.py')
        self.assert_nothing_built_or_sent()

    # spec: ci/changed-files/release-base
    def test_a_checkout_of_one_commit_brings_its_history_before_it_compares(self):
        self.with_secrets()
        self.world.shallow = True
        self.job()
        self.assertEqual(self.world.compared_with, 'ru1e')

    def test_a_history_that_cannot_be_read_stops_the_job_before_building(self):
        self.with_secrets()
        self.world.shallow = self.world.history_unreadable = True
        self.refused(RuntimeError, 'The history of this commit could not be read')
        self.assert_nothing_built_or_sent()

    def test_a_dry_run_names_the_files_without_a_spec_and_goes_on(self):
        self.world.without_spec = ['tools/report.py']
        said = io.StringIO()
        with contextlib.redirect_stderr(said):
            self.job('--dry-run')
        self.assertIn('These changed files have no spec: tools/report.py. A release would stop here.', said.getvalue())
        self.assertNotIn('ledger does not validate', said.getvalue())

    def test_specs_or_a_base_that_cannot_be_read_never_pass_as_nothing_left(self):
        self.with_secrets()
        self.world.unreadable = [{'code': 'unreadable_base', 'path': '.', 'line': 0, 'message': 'git finds no commit `ru1e`'}]
        self.refused(RuntimeError, 'The specs of this commit cannot be read: git finds no commit `ru1e`')
        self.assert_nothing_built_or_sent()

    # spec: ci/changed-files/release-base
    def test_a_release_compares_with_the_later_of_the_previous_release_and_the_rule(self):
        for released, base in ((False, 'ru1e'), (True, 'alondra-v0.3.105')):
            with self.subTest(released):
                self.world.rule_released = released
                self.assertEqual(local.changed_since(), base)
                local.spec_listing()
                self.assertEqual(self.world.compared_with, base)

    def test_a_dry_run_says_what_the_ledger_lacks_and_goes_on(self):
        self.world.ledger = ['legacy/all-tests']
        said = io.StringIO()
        with contextlib.redirect_stderr(said):
            self.job('--dry-run')
        self.assertIn('does not validate this commit: legacy/all-tests. A release would stop here.', said.getvalue())
        self.assertIsNotNone(self.seconds()['rehearsal'])

    # spec: ci/release-from-ci/ci-brings-the-ledger
    def test_the_job_fetches_the_ledger_before_it_reads_it(self):
        self.with_secrets()
        self.job()
        fetch = ('git', 'fetch', '--no-tags', 'origin', '+refs/probata/ledger:refs/probata/ledger',
                 '+refs/probata/ledger:refs/probata/remotes/origin/ledger')
        [validate] = [index for index, call in enumerate(self.world.calls) if call[0].endswith('alondra-spec')]
        self.assertLess(self.world.calls.index(fetch), validate)

    # spec: ci/release-from-ci/ci-brings-the-ledger
    def test_a_ledger_that_cannot_be_read_stops_the_job_before_building(self):
        self.with_secrets()
        self.world.ledger_unreadable = True
        self.refused(RuntimeError, 'The validation ledger of origin could not be read')
        self.assert_nothing_built_or_sent()

    # spec: ci/release-from-ci/ci-refuses-other-sources
    def test_a_source_that_is_not_the_reviewed_version_on_main_is_refused(self):
        self.with_secrets()
        cases = {
            'Bump Cargo version in a reviewed PR first': lambda: (self.world.checkout / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.3.102"\n'),
            'Release source must be a commit already on origin/main': lambda: setattr(self.world, 'on_main', False),
            'Tag exists; release a new version': lambda: self.world.tags.update({TAG: 'another-commit'}),
        }
        for message, setup in cases.items():
            with self.subTest(message):
                setup()
                self.refused(RuntimeError, message)
                self.assertEqual(self.shipped(), [])
                self.assertEqual(self.world.tap.mutations(), [])
                self.assertEqual(self.world.repository.requests, [])
                self.world.on_main = True
                self.world.tags.clear()
                (self.world.checkout / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.4.0"\n')

    def cut_job(self, at):
        """A job whose runner went away right before the first request `at` picks."""
        self.with_secrets()
        self.world.cut_at = at
        self.refused(programs.Cut, '')
        self.world.cut_at = None

    # spec: ci/release-from-ci/run-again-goes-on
    def test_a_job_run_again_goes_on_from_where_the_one_before_was_cut(self):
        tag_request = f'repos/{programs.SOURCE}/git/tags'
        formula = f'repos/{programs.TAP}/contents/Formula/alondra.rb'
        older = {'content': base64.b64encode(b'  version "0.3.104"\n').decode(), 'sha': 'blob'}
        cases = {
            'a draft and no tag': (lambda method, endpoint: endpoint == tag_request, True, {}, ['tag', 'publish']),
            'a draft and the tag': (lambda method, endpoint: method == 'PATCH', True, {TAG: 'c0ffee'}, ['publish']),
            'a public release and the old formula': (lambda method, endpoint: (method, endpoint) == ('PUT', formula), False, {TAG: 'c0ffee'}, ['publish']),
        }
        for name, (at, draft, tags, left) in cases.items():
            with self.subTest(name):
                world = self.world
                world.tap.releases.clear()
                world.tap.assets.clear()
                world.tags.clear()
                world.tap.formula = dict(older)
                self.cut_job(at)
                self.assertEqual((world.tap.draft(TAG)['draft'], world.tags, world.tap.formula), (draft, tags, older))
                uploaded = world.tap.asset_files(TAG)
                asked, called, signed, notarized = len(world.tap.requests), len(world.calls), len(world.signed), len(world.notarized)
                self.job()
                calls = world.calls[called:]
                self.assertEqual((len(world.signed), len(world.notarized)), (signed, notarized))
                self.assertEqual([call for call in calls if call[0] in ('bash', 'xcrun', 'codesign', 'security')], [])
                self.assertEqual([call for call in calls if call[0] == 'bazelisk' and set(call) & (set(local.RELEASE_TARGETS.values()) - {local.SPEC_VALIDATOR})], [])
                self.assertEqual([label for call in calls if 'test' in call for label in call if label == local.WRAPPER_TEST], [local.WRAPPER_TEST])
                [rehearsal] = [call for call in calls if call[0] == sys.executable and call[1].endswith('upgrade-rehearsal.py')]
                rehearsed = pathlib.Path(rehearsal[rehearsal.index('--new') + 1])
                self.assertEqual(rehearsed.read_bytes(), uploaded[ARCHIVE])
                self.assertEqual({step for step, seconds in self.seconds().items() if seconds is not None}, {'checks', 'tests', 'rehearsal', *left})
                self.assertEqual(world.tap.asset_files(TAG), uploaded)
                self.assertNotIn('POST', {method for method, _ in world.tap.requests[asked:]})
                self.assertEqual((world.tap.draft(TAG)['draft'], world.tags), (False, {TAG: 'c0ffee'}))
                self.assertIn(release.hashlib.sha256(uploaded[ARCHIVE]).hexdigest(), base64.b64decode(world.tap.formula['content']).decode())

    # spec: ci/release-from-ci/run-again-when-done
    def test_a_job_run_again_after_the_release_is_complete_changes_nothing(self):
        self.with_secrets()
        self.job()
        world = self.world
        asked, written, called = len(world.tap.requests), len(world.repository.requests), len(world.calls)
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            self.job(quiet=False)
        self.assertIn('alondra-v0.4.0 is already published', said.getvalue())
        self.assertEqual({method for method, _ in world.tap.requests[asked:]}, {'GET'})
        self.assertEqual(len(world.repository.requests), written)
        self.assertEqual([call for call in world.calls[called:] if call[0] not in ('git', 'gh')], [], 'nothing is built, tested or signed')

    def uploaded(self, **changes):
        """A tap that holds the release a cut job of this commit left, with these manifest fields changed."""
        self.cut_job(lambda method, endpoint: endpoint == f'repos/{programs.SOURCE}/git/tags')
        assets = self.world.tap.assets[42]
        assets[release.MANIFEST]['data'] = json.dumps({**json.loads(assets[release.MANIFEST]['data']), **changes}).encode()
        return assets

    # spec: ci/release-from-ci/uploaded-mismatch-refused
    def test_an_uploaded_release_that_does_not_match_is_refused_and_left_as_it_was(self):
        def tampered(assets):
            assets[ARCHIVE]['data'] = b'tampered'

        def without(name):
            return lambda assets: assets.pop(name)
        cases = [
            ('Uploaded archive differs from its manifest', {}, tampered),
            ('The release was prepared from another commit', {'source': 'another-commit'}, None),
            ('The uploaded release is not notarized', {'notarized': False}, None),
            ('The uploaded release has no manifest', {}, without(release.MANIFEST)),
            ('The uploaded release is incomplete', {}, without(ARCHIVE)),
            ('The uploaded release is incomplete', {'archives': {'alondra-0.4.0-x86_64-apple-darwin.tar.gz': '0' * 64}}, None),
        ]
        for message, changes, damage in cases:
            with self.subTest(message, changes=changes):
                world = self.world
                world.tap.releases.clear()
                world.tap.assets.clear()
                assets = self.uploaded(**changes)
                if damage:
                    damage(assets)
                before = (dict(world.tap.releases[42]), world.tap.asset_files(TAG))
                built, mutations, writes = len(self.shipped()), len(world.tap.mutations()), len(world.repository.requests)
                self.refused(RuntimeError, message)
                self.assertEqual((dict(world.tap.releases[42]), world.tap.asset_files(TAG)), before)
                self.assertEqual((len(self.shipped()), len(world.tap.mutations()), len(world.repository.requests)), (built, mutations, writes))
                self.assertEqual(world.tags, {})

    # spec: ci/release-from-ci/ci-needs-the-key
    def test_a_release_job_refuses_to_run_without_the_notary_key(self):
        self.with_secrets()
        del self.given['ALONDRA_NOTARY_KEY']
        self.refused(RuntimeError, 'A release in GitHub Actions needs ALONDRA_NOTARY_KEY, ALONDRA_NOTARY_KEY_ID and ALONDRA_NOTARY_ISSUER')
        self.assert_nothing_built_or_sent()

    def test_a_release_job_refuses_to_run_without_the_tokens_it_publishes_with(self):
        for name in TOKENS:
            with self.subTest(name):
                self.with_secrets()
                del self.given[name]
                self.refused(RuntimeError, f'A release in GitHub Actions needs {name}')
                self.assert_nothing_built_or_sent()

    def test_the_release_job_runs_only_inside_github_actions(self):
        os.environ['GITHUB_ACTIONS'] = 'false'
        self.refused(RuntimeError, 'runs only inside GitHub Actions')
        self.assertEqual(self.world.calls, [])

    # spec: ci/release-from-ci/temporary-keychain
    def test_the_identity_lives_in_a_keychain_that_only_the_job_has(self):
        self.with_secrets()
        self.job()
        world = self.world
        self.assertEqual(world.p12, b'identity')
        [keychain] = world.keychains
        self.assertTrue(pathlib.Path(keychain).is_relative_to(self.runner))
        self.assertEqual(world.deleted_keychains, [keychain])
        self.assertFalse(pathlib.Path(keychain).parent.exists())
        self.assertEqual(world.search_list, [programs.LOGIN_KEYCHAIN])
        self.assertTrue(world.signed)
        self.assertEqual({(entry['identity'], entry['keychain']) for entry in world.signed}, {(local.IDENTITY, keychain)})
        self.assertEqual(list(self.runner.iterdir()), [])

    # spec: ci/release-from-ci/temporary-keychain
    def test_another_identity_is_never_used_and_the_keychain_goes_anyway(self):
        self.with_secrets()
        self.world.imported = ['0' * 40]
        self.refused(RuntimeError, 'The imported identity is not the approved Developer ID identity')
        [keychain] = self.world.keychains
        self.assertEqual(self.world.deleted_keychains, [keychain])
        self.assertEqual(self.world.signed, [])
        self.assertEqual(list(self.runner.iterdir()), [])

    # spec: ci/release-from-ci/temporary-keychain
    def test_a_certificate_without_its_private_key_is_refused_by_name(self):
        self.with_secrets()
        self.world.imported = []
        self.refused(RuntimeError, 'The imported identity is not the approved Developer ID identity: '
                                   'ALONDRA_SIGNING_P12 holds no certificate with its private key')
        [keychain] = self.world.keychains
        self.assertEqual(self.world.deleted_keychains, [keychain])
        self.assertEqual(self.world.signed, [])

    def test_a_failed_keychain_command_never_shows_a_password(self):
        for verb in ('create-keychain', 'unlock-keychain', 'import', 'set-key-partition-list'):
            with self.subTest(verb):
                self.with_secrets()
                self.world.security_failure = verb
                with patch.object(ci.secrets, 'token_urlsafe', return_value='keychain-password'), \
                     self.assertRaises(RuntimeError) as stopped:
                    self.job()
                self.assertEqual(str(stopped.exception), f'security {verb} failed with exit code 1')
                self.assertTrue(stopped.exception.__suppress_context__)

    # spec: ci/release-from-ci/temporary-keychain
    def test_the_keychain_goes_when_the_job_fails_after_signing(self):
        self.with_secrets()
        self.world.notary_status = 'Invalid'
        self.refused(RuntimeError, 'Notarization was not accepted')
        [keychain] = self.world.keychains
        self.assertEqual(self.world.deleted_keychains, [keychain])
        self.assertEqual(list(self.runner.iterdir()), [])

    # spec: ci/release-from-ci/notarize-with-api-key
    def test_the_signed_binaries_of_a_target_are_notarized_before_they_are_packaged(self):
        self.with_secrets()
        self.job()
        world = self.world
        self.assertEqual(world.notarized, [sorted([*local.SIGNED, *local.SIGNED_HOSTS])])
        self.assertEqual(world.key_files, [{'key': SECRETS['ALONDRA_NOTARY_KEY'], 'key_id': 'KEYID00001', 'issuer': SECRETS['ALONDRA_NOTARY_ISSUER']}])
        order = [call[0] for call in world.calls if call[0] in ('xcrun', 'bash')]
        self.assertEqual(order, ['xcrun', 'bash'])
        self.assertTrue(self.manifest()['notarized'])

    # spec: ci/release-from-ci/notarization-rejected
    def test_a_rejected_notarization_stops_the_release(self):
        self.with_secrets()
        self.world.notary_status = 'Invalid'
        self.refused(RuntimeError, 'Notarization was not accepted: Invalid \\(submission 00000000-0000-0000-0000-000000000001\\)')
        self.assertEqual(self.world.commands('bash'), [])
        self.assert_only_reads()

    # spec: ci/release-from-ci/dry-run-without-secrets
    def test_a_dry_run_without_secrets_signs_ad_hoc_and_publishes_nothing(self):
        output = self.job('--dry-run')
        world = self.world
        self.assertTrue(world.signed)
        self.assertEqual({(entry['identity'], entry['keychain'], entry['timestamp']) for entry in world.signed}, {('-', None, False)})
        self.assertEqual(world.commands('xcrun'), [])
        self.assertEqual(world.commands('security'), [])
        self.assertEqual(world.tap.requests, [('GET', f'the published release {programs.PREVIOUS}')])
        self.assert_only_reads()
        self.assertEqual(self.smoked, [ARCHIVE])
        [rehearsal] = world.rehearsals()
        self.assertIn('--ad-hoc', rehearsal)
        self.assertEqual([label for call in world.calls if 'test' in call for label in call if label == local.WRAPPER_TEST], [local.WRAPPER_TEST])
        self.assertTrue((output / ARCHIVE).is_file())
        self.assertFalse(json.loads((output / release.MANIFEST).read_text())['notarized'])
        seconds = json.loads((output / ci.TIMINGS).read_text())
        self.assertEqual(list(seconds), ['checks', 'build', 'sign', 'notarize', 'package', 'smoke', 'tests', 'rehearsal', 'upload', 'tag', 'publish'])
        self.assertEqual({name for name, value in seconds.items() if value is None}, {'notarize', 'upload', 'tag', 'publish'})
        table = self.summary.read_text()
        for name in seconds:
            self.assertIn(f'| {name} |', table)
        self.assertIn('| notarize | skipped |', table)

    # spec: ci/release-from-ci/dry-run-with-secrets
    def test_a_dry_run_with_secrets_signs_and_notarizes_for_real_and_publishes_nothing(self):
        self.with_secrets()
        output = self.job('--dry-run')
        world = self.world
        self.assertEqual({entry['identity'] for entry in world.signed}, {local.IDENTITY})
        self.assertEqual(len(world.notarized), 1)
        self.assertEqual(world.tap.requests, [('GET', f'the published release {programs.PREVIOUS}')])
        self.assert_only_reads()
        [rehearsal] = world.rehearsals()
        self.assertNotIn('--ad-hoc', rehearsal)
        self.assertTrue(json.loads((output / release.MANIFEST).read_text())['notarized'])
        seconds = json.loads((output / ci.TIMINGS).read_text())
        self.assertEqual({name for name, value in seconds.items() if value is None}, {'upload', 'tag', 'publish'})
        self.assertTrue(all(isinstance(value, (int, float)) for value in seconds.values() if value is not None))

    def test_a_dry_run_with_only_part_of_the_secrets_is_refused(self):
        self.given['ALONDRA_SIGNING_P12'] = SECRETS['ALONDRA_SIGNING_P12']
        self.refused(RuntimeError, 'needs ALONDRA_NOTARY_KEY', '--dry-run')
        self.assertEqual(self.shipped(), [])

    def test_a_step_adds_up_its_seconds_and_a_step_that_never_ran_stays_empty(self):
        ticks = iter([0, 1.5, 2, 4])
        timings = ci.Timings(clock=lambda: next(ticks))
        with timings.step('sign'):
            pass
        with timings.step('sign'):
            pass
        self.assertEqual(timings.seconds['sign'], 3.5)
        self.assertIsNone(timings.seconds['upload'])


class Beta:
    """What deploy/apple/beta.py answers a release, and what the tap held when it was asked."""

    def __init__(self, tap, answer='Beta 0.3.0 (72) is on TestFlight for iPhone and Mac'):
        self.tap, self.answer = tap, answer
        self.asked = []
        self.read_notes = local.apple_beta().read_notes

    def publish(self, notes):
        self.asked.append({'notes': notes, 'public': self.tap.draft(TAG)['draft'] is False,
                           'formula': base64.b64decode(self.tap.formula['content']).decode() if self.tap.formula else ''})
        if isinstance(self.answer, Exception):
            raise self.answer
        return self.answer


class MacRelease(Job):
    def setUp(self):
        super().setUp()
        self.beta = Beta(self.world.tap)

    def local_release(self, *arguments):
        os.environ['GITHUB_ACTIONS'] = 'false'
        os.environ['ALONDRA_RELEASE_DIR'] = str(self.root / 'local-release')
        self.environment_patches = [patch.object(platform, 'system', return_value='Darwin'),
                                    patch.object(platform, 'machine', return_value='arm64'),
                                    patch.object(local, 'release_checks')]
        for item in self.environment_patches:
            item.start()
            self.addCleanup(item.stop)
        said = io.StringIO()
        with patch.object(sys, 'argv', ['local-release.py', '0.4.0', *arguments]), contextlib.redirect_stdout(said), \
             patch.object(local, 'apple_beta', return_value=self.beta):
            self.exit = local.main()
        self.said = said.getvalue()
        return self.root / 'local-release'


class LocalReleaseTests(MacRelease):

    # spec: ci/release-from-ci/local-without-key-signs-only
    def test_a_local_release_without_an_api_key_signs_and_does_not_notarize(self):
        output = self.local_release('--prepare')
        self.assertEqual({entry['identity'] for entry in self.world.signed}, {local.IDENTITY})
        self.assertEqual(self.world.commands('xcrun'), [])
        self.assertIs(json.loads((output / release.MANIFEST).read_text())['notarized'], False)

    def test_a_local_release_with_an_api_key_notarizes(self):
        os.environ.update({name: value for name, value in SECRETS.items() if name.startswith('ALONDRA_NOTARY')})
        output = self.local_release('--prepare')
        self.assertEqual(len(self.world.notarized), 1)
        self.assertIs(json.loads((output / release.MANIFEST).read_text())['notarized'], True)

    def test_an_api_key_without_its_id_and_issuer_is_refused_before_building(self):
        os.environ['ALONDRA_NOTARY_KEY'] = SECRETS['ALONDRA_NOTARY_KEY']
        with self.assertRaisesRegex(RuntimeError, 'ALONDRA_NOTARY_KEY needs ALONDRA_NOTARY_KEY_ID and ALONDRA_NOTARY_ISSUER'):
            self.local_release('--prepare')
        self.assertEqual(self.shipped(), [])


    # spec: ci/release-from-ci/mac-is-the-reserve
    def test_a_release_made_whole_on_the_mac_still_works(self):
        output = self.local_release()
        world, tap = self.world, self.world.tap
        self.assertEqual({entry['identity'] for entry in world.signed}, {local.IDENTITY})
        built = world.calls.index(self.shipped()[0])
        [rehearsal] = [index for index, call in enumerate(world.calls) if call[0] == sys.executable]
        tag = world.calls.index(('git', 'tag', '-a', TAG, 'c0ffee', '-m', 'Alondra 0.4.0'))
        pushed = world.calls.index(('git', 'push', 'origin', f'refs/tags/{TAG}'))
        self.assertEqual(sorted((built, rehearsal, tag, pushed)), [built, rehearsal, tag, pushed])
        self.assertEqual(world.tags, {TAG: 'c0ffee'})
        self.assertIs(tap.draft(TAG)['draft'], False)
        self.assertEqual(tap.asset_files(TAG)[ARCHIVE], (output / ARCHIVE).read_bytes())
        self.assertIn(release.sha(output / ARCHIVE), base64.b64decode(tap.formula['content']).decode())

    # spec: ci/release-from-ci/mac-is-the-reserve
    def test_the_mac_no_longer_publishes_what_github_prepared(self):
        said = io.StringIO()
        with contextlib.redirect_stderr(said), self.assertRaises(SystemExit) as refusal:
            self.local_release('--from-draft')
        self.assertEqual(refusal.exception.code, 2)
        self.assertIn('unrecognized arguments: --from-draft', said.getvalue())
        self.assertEqual(self.world.calls, [])


class BetaOfTheReleaseTests(MacRelease):
    def complete(self):
        return self.world.tap.draft(TAG)['draft'] is False and \
            'version "0.4.0"' in base64.b64decode(self.world.tap.formula['content']).decode()

    # spec: apple-beta/with-each-release/published-after-the-release
    def test_the_beta_is_asked_for_once_the_release_is_public_and_the_formula_names_it(self):
        self.local_release()
        [asked] = self.beta.asked
        self.assertTrue(asked['public'])
        self.assertIn('version "0.4.0"', asked['formula'])
        self.assertEqual(self.exit, 0)
        self.assertIn('Beta 0.3.0 (72)', self.said.splitlines()[-1])

    # spec: apple-beta/with-each-release/nothing-changed
    def test_without_changes_in_the_apps_the_release_ends_well_and_says_it(self):
        self.beta.answer = 'The apps have not changed since beta 0.3.0 (71)'
        self.local_release()
        self.assertEqual((self.exit, self.said.splitlines()[-1]), (0, self.beta.answer))

    # spec: apple-beta/with-each-release/only-a-complete-release
    def test_a_prepared_or_failed_release_asks_for_no_beta(self):
        self.local_release('--prepare')
        self.assertEqual((self.exit, self.beta.asked), (0, []))
        self.world.cut_at = lambda method, endpoint: method == 'PUT' or 'contents/Formula' in endpoint and method != 'GET'
        with self.assertRaises(programs.Cut):
            self.local_release()
        self.assertIsNone(self.world.tap.formula)
        self.assertEqual(self.beta.asked, [])

    # spec: apple-beta/with-each-release/notes-from-the-releaser
    def test_the_notes_given_to_the_release_reach_the_beta(self):
        notes = self.root / 'notes'
        notes.write_text('[en-US]\n- Faster inbox\n')
        self.local_release('--beta-notes', str(notes))
        self.assertEqual(self.beta.asked[0]['notes'], notes.read_text())

    # spec: apple-beta/with-each-release/notes-from-the-releaser
    def test_unusable_notes_stop_the_release_before_it_runs_anything(self):
        empty = self.root / 'empty'
        empty.write_text('[en-US]\n')
        for path in (empty, self.root / 'nowhere'):
            with self.assertRaisesRegex(RuntimeError, path.name):
                self.local_release('--beta-notes', str(path))
        self.assertEqual(self.world.calls, [])

    # spec: apple-beta/with-each-release/failed-beta-keeps-the-release
    def test_a_beta_that_fails_leaves_the_release_complete_and_says_so(self):
        for reason in ('the build failed', 'the Mac app did not reach its groups'):
            with self.subTest(reason):
                self.world.tap.__init__()
                self.world.tags.clear()
                self.beta.answer = RuntimeError(reason)
                self.fails_with(reason)

    # spec: apple-beta/with-each-release/failed-beta-keeps-the-release
    def test_the_real_beta_without_app_store_connect_leaves_the_release_complete(self):
        self.beta = local.apple_beta()
        self.beta.LOCK = self.root / 'beta.lock'
        with patch.object(self.beta, 'clone_of_main', lambda: contextlib.nullcontext(self.root)):
            self.fails_with('App Store Connect could not be read')

    def fails_with(self, reason):
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            self.local_release()
        self.assertTrue(self.complete())
        self.assertEqual(self.exit, 3)
        self.assertEqual(errors.getvalue().splitlines()[-1],
                         f'Alondra 0.4.0 is published, but its TestFlight beta is not: {reason}. Retry with: make beta')
        self.assertEqual(self.world.notifications[-1], reason)


class WorkflowTests(unittest.TestCase):
    def setUp(self):
        self.workflow = json.loads((REPO_ROOT / '.github/workflows/release.yml').read_text())
        self.jobs = self.workflow['jobs']

    def triggered_by(self, event):
        def first_attempt(job):
            return first_attempt(self.jobs[job['needs']]) if 'needs' in job else job

        return [job for job in self.jobs.values() if event in first_attempt(job)['if']]

    # spec: ci/release-from-ci/workflow-shape
    def test_the_triggers_are_a_dispatch_with_its_inputs_and_pull_requests_to_the_release_files(self):
        triggers = self.workflow['on']
        self.assertEqual(set(triggers), {'workflow_dispatch', 'pull_request'})
        self.assertEqual(set(triggers['workflow_dispatch']['inputs']), {'version', 'dry_run'})
        self.assertEqual(triggers['pull_request']['branches'], ['main'])
        self.assertEqual(triggers['pull_request']['paths'], ['.github/workflows/release.yml', 'deploy/brew/**'])

    # spec: ci/release-from-ci/workflow-shape
    def test_the_pull_request_jobs_have_no_environment_no_secret_and_a_dry_run(self):
        for job in self.triggered_by('pull_request'):
            self.assertNotIn('environment', job)
            self.assertNotIn('secrets.', json.dumps(job))
            self.assertNotIn('secrets[', json.dumps(job))
            self.assertEqual(job['permissions'], {'contents': 'read'})
            commands = ' '.join(step.get('run', '') for step in job['steps'])
            self.assertIn('ci-release.py', commands)
            self.assertIn('--dry-run', commands)

    # spec: ci/release-from-ci/workflow-shape
    def test_secrets_are_read_only_by_the_release_job_in_its_environment_on_dispatch(self):
        holders = {name: job for name, job in self.jobs.items() if 'secrets.' in json.dumps(job)}
        [(name, job)] = holders.items()
        self.assertEqual(self.triggered_by('workflow_dispatch'), [job])
        self.assertEqual(job['environment'], 'release')
        self.assertEqual(job['if'], "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'")
        given = {}
        for step in job['steps']:
            given |= step.get('env', {})
        for secret in (*SECRETS, *CACHE_KEY):
            self.assertEqual(given[secret], f'${{{{ secrets.{secret} }}}}')
        self.assertEqual(given['GH_TOKEN'], '${{ secrets.ALONDRA_TAP_TOKEN }}')
        self.assertEqual(given[ci.SOURCE_TOKEN], '${{ github.token }}')
        self.assertNotIn('secrets.', json.dumps({**self.workflow, 'jobs': {}}))

    # spec: ci/release-from-ci/workflow-shape
    def test_only_the_release_job_may_write_and_runs_of_a_version_queue(self):
        self.assertEqual(self.workflow['permissions'], {'contents': 'read'})
        [release_job] = self.triggered_by('workflow_dispatch')
        self.assertEqual(release_job['permissions'], {'contents': 'write'})
        self.assertEqual(len(self.triggered_by('pull_request')), len(self.jobs) - 1)
        concurrency = self.workflow['concurrency']
        self.assertIs(concurrency['cancel-in-progress'], False)
        self.assertIn('inputs.version', concurrency['group'])

    # spec: ci/release-from-ci/workflow-shape
    def test_every_job_checks_out_one_commit_and_keeps_no_credential(self):
        for name, job in self.jobs.items():
            [checkout] = [step for step in job['steps'] if step.get('uses', '').startswith('actions/checkout@')]
            self.assertEqual(checkout['with'], {'fetch-depth': 1, 'persist-credentials': False}, name)

    # spec: ci/release-from-ci/no-machine-tries-again
    def test_a_job_that_got_no_machine_is_tried_again_at_most_three_times(self):
        for workflow, first in (('release.yml', 'dry-run'), ('warm-remote-cache.yml', 'warm')):
            with self.subTest(workflow=workflow):
                lines = (REPO_ROOT / '.github/workflows' / workflow).read_text().splitlines()
                jobs = json.loads('\n'.join(line for line in lines if not line.startswith('#')))['jobs']
                attempts = [first, f'{first}-2', f'{first}-3']
                self.assertEqual([name for name in jobs if name.startswith(first)], attempts)
                shared = [{key: value for key, value in jobs[name].items() if key not in ('name', 'needs', 'if')}
                          for name in attempts]
                self.assertEqual(shared[1:], shared[:-1])
                marker = jobs[first]['steps'][0]
                self.assertEqual(marker['run'], 'echo started=true >> "$GITHUB_OUTPUT"')
                self.assertEqual(jobs[first]['outputs'], {'started': f'${{{{ steps.{marker["id"]}.outputs.started }}}}'})
                self.assertNotIn('needs', jobs[first])
                for before, name in zip(attempts, attempts[1:]):
                    self.assertEqual(jobs[name]['needs'], before)
                    self.assertEqual(jobs[name]['if'], f"!cancelled() && needs.{before}.result != 'skipped' "
                                                       f"&& needs.{before}.outputs.started != 'true'")


if __name__ == '__main__':
    unittest.main()
