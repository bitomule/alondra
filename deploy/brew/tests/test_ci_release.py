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
EVERY_SECRET = (*SECRETS, 'GH_TOKEN')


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
                                                   'GITHUB_STEP_SUMMARY': str(self.summary)})
        self.environment.start()
        self.addCleanup(self.environment.stop)
        for name in EVERY_SECRET:
            os.environ.pop(name, None)
        patch.object(local, 'smoke', side_effect=lambda ver, target, archive: self.smoked.append(archive.name)).start()
        patch.object(local, 'UPLOAD_CONFIG', local.UPLOAD_CONFIG).start()
        self.addCleanup(patch.stopall)

    def with_secrets(self):
        os.environ.update(SECRETS)

    def job(self, *arguments, version='0.4.0'):
        self.runs += 1
        os.environ['ALONDRA_RELEASE_DIR'] = str(self.root / f'release-{self.runs}')
        with patch.object(sys, 'argv', ['ci-release.py', version, *arguments]), contextlib.redirect_stdout(io.StringIO()):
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
        self.assertEqual(self.world.tap.mutations(), [])
        self.assertEqual(self.world.tags, set())

    def manifest(self):
        return json.loads(self.world.tap.asset_files(TAG)[release.MANIFEST])


class CiReleaseTests(Job):
    # spec: ci/release-from-ci/ci-leaves-a-draft [unit]
    def test_a_release_job_leaves_a_draft_with_signed_notarized_archives(self):
        self.with_secrets()
        self.job()
        tap = self.world.tap
        self.assertTrue(tap.draft(TAG)['draft'])
        files = tap.asset_files(TAG)
        self.assertEqual(set(files), {ARCHIVE, release.MANIFEST})
        manifest = self.manifest()
        self.assertEqual((manifest['source'], manifest['notarized']), ('c0ffee', True))
        self.assertEqual(manifest['archives'], {ARCHIVE: release.hashlib.sha256(files[ARCHIVE]).hexdigest()})
        self.assertEqual({method for method, _ in tap.mutations()}, {'POST'})
        self.assertIsNone(tap.formula)
        self.assertEqual(self.world.tags, set())
        self.assertFalse([call for call in self.world.commands('git') if call[1] == 'push' or call[:3] == ('git', 'tag', '-a')])

    # spec: ci/release-from-ci/ci-needs-the-ledger [unit]
    def test_a_commit_whose_suites_were_not_validated_is_refused_before_building(self):
        self.with_secrets()
        self.world.ledger = ['legacy/all-tests']
        self.refused(RuntimeError, 'The spec ledger does not validate this commit: legacy/all-tests')
        self.assert_nothing_built_or_sent()

    # spec: ci/changed-files/release-refuses-uncovered [unit]
    def test_a_changed_file_without_a_spec_is_refused_before_building(self):
        self.with_secrets()
        self.world.without_spec = ['tools/report.py']
        self.refused(RuntimeError, 'These changed files have no spec: tools/report.py')
        self.assert_nothing_built_or_sent()

    def test_specs_or_a_base_that_cannot_be_read_never_pass_as_nothing_left(self):
        self.with_secrets()
        self.world.unreadable = [{'code': 'unreadable_base', 'path': '.', 'line': 0, 'message': 'git finds no commit `ru1e`'}]
        self.refused(RuntimeError, 'The specs of this commit cannot be read: git finds no commit `ru1e`')
        self.assert_nothing_built_or_sent()

    # spec: ci/changed-files/release-base [unit]
    def test_a_release_compares_with_the_later_of_the_previous_release_and_the_rule(self):
        for released, base in ((False, 'ru1e'), (True, 'alondra-v0.3.105')):
            with self.subTest(released):
                self.world.rule_released = released
                self.assertEqual(local.changed_since(), base)
                local.spec_listing()
                self.assertEqual(self.world.compared_with, base)

    # spec: ci/release-from-ci/ci-refuses-other-sources [unit]
    def test_a_source_that_is_not_the_reviewed_version_on_main_is_refused(self):
        self.with_secrets()
        cases = {
            'Bump Cargo version in a reviewed PR first': lambda: (self.world.checkout / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.3.102"\n'),
            'Release source must be a commit already on origin/main': lambda: setattr(self.world, 'on_main', False),
            'Tag exists; release a new version': lambda: self.world.tags.add(TAG),
        }
        for message, setup in cases.items():
            with self.subTest(message):
                setup()
                self.refused(RuntimeError, message)
                self.assertEqual(self.shipped(), [])
                self.assertEqual(self.world.tap.mutations(), [])
                self.world.on_main = True
                self.world.tags.clear()
                (self.world.checkout / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.4.0"\n')

    # spec: ci/release-from-ci/same-draft-again [unit]
    def test_a_job_run_again_keeps_a_draft_with_the_same_archives(self):
        self.with_secrets()
        self.job()
        before = {name: asset['id'] for name, asset in self.world.tap.assets[42].items()}
        uploads = len([request for request in self.world.tap.requests if request[0] == 'POST'])
        self.job()
        self.assertEqual({name: asset['id'] for name, asset in self.world.tap.assets[42].items()}, before)
        self.assertEqual(len([request for request in self.world.tap.requests if request[0] == 'POST']), uploads)
        self.assertTrue(self.world.tap.draft(TAG)['draft'])

    # spec: ci/release-from-ci/same-draft-again [unit]
    def test_a_job_run_again_never_replaces_an_archive_of_other_bytes(self):
        self.with_secrets()
        self.world.tap.seed(TAG, {ARCHIVE: b'other bytes'})
        self.refused(ValueError, 'Immutable asset differs')
        self.assertEqual(self.world.tap.asset_files(TAG), {ARCHIVE: b'other bytes'})
        self.assertEqual(self.world.tap.mutations(), [])

    # spec: ci/release-from-ci/same-draft-again [unit]
    def test_a_job_never_touches_a_published_release(self):
        self.with_secrets()
        self.world.tap.seed(TAG, {ARCHIVE: b'published'}, draft=False)
        self.refused(RuntimeError, 'Published release is immutable; release a new version')
        self.assertEqual(self.world.tap.mutations(), [])
        self.assertEqual(self.shipped(), [])

    # spec: ci/release-from-ci/ci-needs-the-key [unit]
    def test_a_release_job_refuses_to_run_without_the_notary_key(self):
        self.with_secrets()
        del os.environ['ALONDRA_NOTARY_KEY']
        self.refused(RuntimeError, 'A release in GitHub Actions needs ALONDRA_NOTARY_KEY, ALONDRA_NOTARY_KEY_ID and ALONDRA_NOTARY_ISSUER')
        self.assert_nothing_built_or_sent()

    def test_the_release_job_runs_only_inside_github_actions(self):
        os.environ['GITHUB_ACTIONS'] = 'false'
        self.refused(RuntimeError, 'runs only inside GitHub Actions')
        self.assertEqual(self.world.calls, [])

    # spec: ci/release-from-ci/temporary-keychain [unit]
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

    # spec: ci/release-from-ci/temporary-keychain [unit]
    def test_another_identity_is_never_used_and_the_keychain_goes_anyway(self):
        self.with_secrets()
        self.world.imported = ['0' * 40]
        self.refused(RuntimeError, 'The imported identity is not the approved Developer ID identity')
        [keychain] = self.world.keychains
        self.assertEqual(self.world.deleted_keychains, [keychain])
        self.assertEqual(self.world.signed, [])
        self.assertEqual(list(self.runner.iterdir()), [])

    # spec: ci/release-from-ci/temporary-keychain [unit]
    def test_the_keychain_goes_when_the_job_fails_after_signing(self):
        self.with_secrets()
        self.world.notary_status = 'Invalid'
        self.refused(RuntimeError, 'Notarization was not accepted')
        [keychain] = self.world.keychains
        self.assertEqual(self.world.deleted_keychains, [keychain])
        self.assertEqual(list(self.runner.iterdir()), [])

    # spec: ci/release-from-ci/notarize-with-api-key [unit]
    def test_the_signed_binaries_of_a_target_are_notarized_before_they_are_packaged(self):
        self.with_secrets()
        self.job()
        world = self.world
        self.assertEqual(world.notarized, [sorted([*local.SIGNED, *local.SIGNED_HOSTS])])
        self.assertEqual(world.key_files, [{'key': SECRETS['ALONDRA_NOTARY_KEY'], 'key_id': 'KEYID00001', 'issuer': SECRETS['ALONDRA_NOTARY_ISSUER']}])
        order = [call[0] for call in world.calls if call[0] in ('xcrun', 'bash')]
        self.assertEqual(order, ['xcrun', 'bash'])
        self.assertTrue(self.manifest()['notarized'])

    # spec: ci/release-from-ci/notarization-rejected [unit]
    def test_a_rejected_notarization_stops_the_release(self):
        self.with_secrets()
        self.world.notary_status = 'Invalid'
        self.refused(RuntimeError, 'Notarization was not accepted: Invalid \\(submission 00000000-0000-0000-0000-000000000001\\)')
        self.assertEqual(self.world.commands('bash'), [])
        self.assertEqual(self.world.tap.requests, [('GET', f'repos/{programs.TAP}'), ('GET', f'repos/{programs.TAP}/releases?per_page=100&page=1')])
        self.assertEqual(self.world.tags, set())

    # spec: ci/release-from-ci/dry-run-without-secrets [unit]
    def test_a_dry_run_without_secrets_signs_ad_hoc_and_publishes_nothing(self):
        output = self.job('--dry-run')
        world = self.world
        self.assertTrue(world.signed)
        self.assertEqual({(entry['identity'], entry['keychain'], entry['timestamp']) for entry in world.signed}, {('-', None, False)})
        self.assertEqual(world.commands('xcrun'), [])
        self.assertEqual(world.commands('security'), [])
        self.assertEqual(world.tap.requests, [])
        self.assertEqual(world.tags, set())
        self.assertEqual(self.smoked, [ARCHIVE])
        self.assertTrue((output / ARCHIVE).is_file())
        self.assertFalse(json.loads((output / release.MANIFEST).read_text())['notarized'])
        seconds = json.loads((output / ci.TIMINGS).read_text())
        self.assertEqual(list(seconds), ['checks', 'build', 'sign', 'notarize', 'package', 'smoke', 'upload'])
        self.assertEqual({name for name, value in seconds.items() if value is None}, {'notarize', 'upload'})
        table = self.summary.read_text()
        for name in seconds:
            self.assertIn(f'| {name} |', table)
        self.assertIn('| notarize | skipped |', table)

    # spec: ci/release-from-ci/dry-run-with-secrets [unit]
    def test_a_dry_run_with_secrets_signs_and_notarizes_for_real_and_publishes_nothing(self):
        self.with_secrets()
        output = self.job('--dry-run')
        world = self.world
        self.assertEqual({entry['identity'] for entry in world.signed}, {local.IDENTITY})
        self.assertEqual(len(world.notarized), 1)
        self.assertEqual(world.tap.requests, [])
        self.assertEqual(world.tags, set())
        self.assertTrue(json.loads((output / release.MANIFEST).read_text())['notarized'])
        seconds = json.loads((output / ci.TIMINGS).read_text())
        self.assertEqual({name for name, value in seconds.items() if value is None}, {'upload'})
        self.assertTrue(all(isinstance(value, (int, float)) for name, value in seconds.items() if name != 'upload'))

    def test_a_dry_run_with_only_part_of_the_secrets_is_refused(self):
        os.environ['ALONDRA_SIGNING_P12'] = SECRETS['ALONDRA_SIGNING_P12']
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


class LocalReleaseTests(Job):
    def local_release(self, *arguments):
        os.environ['GITHUB_ACTIONS'] = 'false'
        os.environ['ALONDRA_RELEASE_DIR'] = str(self.root / 'local-release')
        self.environment_patches = [patch.object(platform, 'system', return_value='Darwin'),
                                    patch.object(platform, 'machine', return_value='arm64'),
                                    patch.object(local, 'release_checks')]
        for item in self.environment_patches:
            item.start()
            self.addCleanup(item.stop)
        with patch.object(sys, 'argv', ['local-release.py', '0.4.0', *arguments]), contextlib.redirect_stdout(io.StringIO()):
            local.main()
        return self.root / 'local-release'

    # spec: ci/release-from-ci/local-without-key-signs-only [unit]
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


class FromDraftTests(Job):
    def draft(self):
        self.with_secrets()
        self.job()
        for name in EVERY_SECRET:
            os.environ.pop(name, None)
        self.after_ci = len(self.world.tap.requests)

    def mac(self):
        os.environ['GITHUB_ACTIONS'] = 'false'
        os.environ['ALONDRA_RELEASE_DIR'] = str(self.root / 'mac-release')
        for item in (patch.object(platform, 'system', return_value='Darwin'), patch.object(platform, 'machine', return_value='arm64')):
            item.start()
            self.addCleanup(item.stop)
        with patch.object(sys, 'argv', ['local-release.py', '0.4.0', '--from-draft']), contextlib.redirect_stdout(io.StringIO()):
            local.main()

    def replace_manifest(self, **changes):
        tap = self.world.tap
        asset = tap.assets[42][release.MANIFEST]
        asset['data'] = json.dumps({**json.loads(asset['data']), **changes}).encode()

    def assert_refused(self, message):
        calls_before = len(self.world.calls)
        with self.assertRaisesRegex(RuntimeError, message):
            self.mac()
        self.assertEqual(self.world.tags, set())
        self.assertFalse([call for call in self.world.calls[calls_before:] if call[:2] in (('git', 'push'),) or call[:3] == ('git', 'tag', '-a')])
        self.assertTrue(self.world.tap.draft(TAG)['draft'])
        self.assertEqual(len(self.world.tap.mutations()), len([r for r in self.world.tap.requests[:self.after_ci] if r[0] != 'GET']))
        self.assertIsNone(self.world.tap.formula)

    # spec: ci/release-from-ci/mac-publishes-the-draft [unit]
    def test_the_mac_publishes_the_bytes_the_draft_holds(self):
        self.draft()
        world = self.world
        signed_by_ci, notarized_by_ci = len(world.signed), len(world.notarized)
        calls_before = len(world.calls)
        self.mac()
        calls = world.calls[calls_before:]
        published = world.tap.asset_files(TAG)
        self.assertEqual((self.root / 'mac-release' / ARCHIVE).read_bytes(), published[ARCHIVE])
        self.assertEqual(world.tags, {TAG})
        self.assertIn(('git', 'tag', '-a', TAG, 'c0ffee', '-m', 'Alondra 0.4.0'), calls)
        self.assertFalse(world.tap.draft(TAG)['draft'])
        formula = base64.b64decode(world.tap.formula['content']).decode()
        self.assertIn(release.hashlib.sha256(published[ARCHIVE]).hexdigest(), formula)
        tests = [call for call in calls if call[:2] == ('bazelisk', 'test')]
        self.assertEqual(len(tests), 1)
        self.assertTrue(set(local.RELEASE_ONLY_TESTS) <= set(tests[0]))
        rehearsals = [call for call in calls if call[0] == sys.executable]
        self.assertEqual(len(rehearsals), 1)
        self.assertLess(calls.index(tests[0]), calls.index(rehearsals[0]))
        self.assertLess(calls.index(rehearsals[0]), calls.index(('git', 'tag', '-a', TAG, 'c0ffee', '-m', 'Alondra 0.4.0')))
        self.assertEqual((len(world.signed), len(world.notarized)), (signed_by_ci, notarized_by_ci))
        self.assertEqual([call for call in calls if call[0] in ('codesign', 'xcrun', 'bash') and '--sign' in call or call[0] == 'xcrun'], [])
        self.assertEqual([call for call in calls if call[0] == 'bazelisk' and set(call) & set(local.RELEASE_TARGETS.values())], [])
        self.assertEqual(self.world.commands('bash')[1:], [])

    # spec: ci/release-from-ci/draft-mismatch-refused [unit]
    def test_an_archive_that_differs_from_the_manifest_is_refused(self):
        self.draft()
        self.world.tap.assets[42][ARCHIVE]['data'] = b'tampered'
        self.assert_refused('Draft archive differs from its manifest')

    # spec: ci/release-from-ci/draft-mismatch-refused [unit]
    def test_a_draft_prepared_from_another_commit_is_refused(self):
        self.draft()
        self.replace_manifest(source='another-commit')
        self.assert_refused('The draft was prepared from another commit')

    # spec: ci/release-from-ci/draft-mismatch-refused [unit]
    def test_a_draft_that_is_not_notarized_is_refused(self):
        self.draft()
        self.replace_manifest(notarized=False)
        self.assert_refused('The draft is not notarized')

    # spec: ci/release-from-ci/draft-mismatch-refused [unit]
    def test_a_draft_without_a_manifest_is_refused(self):
        self.draft()
        del self.world.tap.assets[42][release.MANIFEST]
        self.assert_refused('The draft has no manifest')


class WorkflowTests(unittest.TestCase):
    def setUp(self):
        self.workflow = json.loads((REPO_ROOT / '.github/workflows/release.yml').read_text())
        self.jobs = self.workflow['jobs']

    def triggered_by(self, event):
        return [job for job in self.jobs.values() if event in job['if']]

    # spec: ci/release-from-ci/workflow-shape [unit]
    def test_the_triggers_are_a_dispatch_with_its_inputs_and_pull_requests_to_the_release_files(self):
        triggers = self.workflow['on']
        self.assertEqual(set(triggers), {'workflow_dispatch', 'pull_request'})
        self.assertEqual(set(triggers['workflow_dispatch']['inputs']), {'version', 'dry_run'})
        self.assertEqual(triggers['pull_request']['branches'], ['main'])
        self.assertEqual(triggers['pull_request']['paths'], ['.github/workflows/release.yml', 'deploy/brew/**'])

    # spec: ci/release-from-ci/workflow-shape [unit]
    def test_the_pull_request_job_has_no_environment_no_secret_and_a_dry_run(self):
        [job] = self.triggered_by('pull_request')
        self.assertNotIn('environment', job)
        self.assertNotIn('secrets.', json.dumps(job))
        self.assertNotIn('secrets[', json.dumps(job))
        commands = ' '.join(step.get('run', '') for step in job['steps'])
        self.assertIn('ci-release.py', commands)
        self.assertIn('--dry-run', commands)

    # spec: ci/release-from-ci/workflow-shape [unit]
    def test_secrets_are_read_only_by_the_release_job_in_its_environment_on_dispatch(self):
        holders = {name: job for name, job in self.jobs.items() if 'secrets.' in json.dumps(job)}
        [(name, job)] = holders.items()
        self.assertEqual(job['environment'], 'release')
        self.assertEqual(job['if'].split(' && ')[0], "github.event_name == 'workflow_dispatch'")
        self.assertNotIn('pull_request', job['if'])
        text = json.dumps(job)
        for secret in ('ALONDRA_SIGNING_P12', 'ALONDRA_NOTARY_KEY', 'ALONDRA_TAP_TOKEN'):
            self.assertIn(f'secrets.{secret}', text)
        self.assertNotIn('secrets.', json.dumps({**self.workflow, 'jobs': {}}))

    # spec: ci/release-from-ci/workflow-shape [unit]
    def test_every_job_grants_the_token_read_only_contents_and_runs_of_a_version_queue(self):
        self.assertEqual(self.workflow['permissions'], {'contents': 'read'})
        for job in self.jobs.values():
            self.assertEqual(job['permissions'], {'contents': 'read'})
        concurrency = self.workflow['concurrency']
        self.assertIs(concurrency['cancel-in-progress'], False)
        self.assertIn('inputs.version', concurrency['group'])


if __name__ == '__main__':
    unittest.main()
