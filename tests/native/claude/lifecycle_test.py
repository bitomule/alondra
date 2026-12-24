# implements: outside-world
"""Owned Python stand-ins test fixture teardown and scripts, never SDK/native behavior."""
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('native_harness', Path(__file__).with_name('run.py'))
harness = importlib.util.module_from_spec(spec)
spec.loader.exec_module(harness)

spec = importlib.util.spec_from_file_location('model_fixture', Path(__file__).with_name('model_double.py'))
model = importlib.util.module_from_spec(spec)
spec.loader.exec_module(model)

DESCENDANT_FAKE_CLAUDE = Path(os.environ['DESCENDANT_FAKE_CLAUDE']).resolve(strict=True)


class ModelToolScripts(unittest.TestCase):
    def test_follow_up_waits_for_success_and_runs_once_across_subagent_notifications(self):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            folder = Path(directory) / 'model-tools'
            folder.mkdir()
            call = {'when': '', 'after_tool_result': 'agent', 'id': 'ready', 'name': 'ask', 'input': {}}
            (folder / 'ready.json').write_text(json.dumps(call))
            body = {'tools': [{'name': 'ask'}], 'messages': []}
            calls = lambda: model.task_calls(str(Path(directory) / 'requests.jsonl'), body, model.batch_text(body))
            self.assertEqual(calls(), [], 'A follow-up cannot run before its prerequisite result')
            result = {'type': 'tool_result', 'tool_use_id': 'agent', 'content': 'returned', 'is_error': True}
            body['messages'].append({'role': 'user', 'content': [result]})
            self.assertEqual(calls(), [], 'A refused prerequisite does not release the follow-up')
            result['is_error'] = False
            body['messages'].append({'role': 'user', 'content': 'Subagent notification'})
            self.assertEqual(calls(), [('ready', 'ask', {})])
            body['messages'].append({'role': 'user', 'content': [{'type': 'tool_result', 'tool_use_id': 'ready', 'content': 'asked'}]})
            body['messages'].append({'role': 'user', 'content': 'Deliver the draft now'})
            self.assertEqual(calls(), [], 'A new prompt cannot repeat an already completed follow-up')

    def test_existing_prompt_scripts_still_match_each_new_prompt(self):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            folder = Path(directory) / 'model-tools'
            folder.mkdir()
            call = {'when': 'Draft', 'id': 'draft', 'name': 'Write', 'input': {'content': 'draft'}}
            (folder / 'draft.json').write_text(json.dumps(call))
            body = {'tools': [{'name': 'Write'}], 'messages': []}
            log = str(Path(directory) / 'requests.jsonl')
            self.assertEqual(model.task_calls(log, body, 'Unrelated prompt'), [])
            body['messages'].append({'role': 'user', 'content': [{'type': 'tool_result', 'tool_use_id': 'draft', 'content': 'written'}]})
            self.assertEqual(model.task_calls(log, body, 'Draft again'), [('draft', 'Write', {'content': 'draft'})])

    def test_deferred_tool_is_loaded_with_tool_search_before_its_call(self):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            folder = Path(directory) / 'model-tools'
            folder.mkdir()
            call = {'when': 'Draft', 'id': 'draft', 'name': 'mcp__plugin_alondra_alondra__ask', 'input': {'q': 1}}
            (folder / 'draft.json').write_text(json.dumps(call))
            log = str(Path(directory) / 'requests.jsonl')
            body = {'tools': [{'name': 'Read'}, {'name': 'ToolSearch'}], 'messages': []}
            self.assertEqual(model.task_calls(log, body, 'Draft'), [('toolu_search_draft', 'ToolSearch', {'query': 'select:mcp__plugin_alondra_alondra__ask', 'max_results': 1})])
            body['tools'].append({'name': 'mcp__plugin_alondra_alondra__ask'})
            self.assertEqual(model.task_calls(log, body, 'Draft'), [('draft', 'mcp__plugin_alondra_alondra__ask', {'q': 1})])
            self.assertEqual(model.task_calls(log, {'tools': [{'name': 'Read'}], 'messages': []}, 'Draft'), [])


class OrchestratorScripts(unittest.TestCase):
    def test_every_scripted_task_is_created_with_a_mission_the_daemon_accepts(self):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            script = {'request_id': 'req-1', 'tasks': [{'task_id': 't-1', 'title': 'Write the changelog'}]}
            (Path(directory) / 'req-1.json').write_text(json.dumps(script))
            calls = model.orchestrator_calls(directory, 'request req-1 (opened now) (no task of its own): Plan the changelog first\n\nThe user created Request req-1: turn it into Tasks')
            created = [arguments for _, tool, arguments in calls if tool == 'create_task']
            self.assertEqual(len(created), 1)
            mission = created[0]['launch'].get('mission', '')
            self.assertGreaterEqual(len([line for line in mission.splitlines() if line.strip()]), 2, mission)
            self.assertIn('Write the changelog', mission)
            self.assertIn('Plan the changelog first', mission)

    def test_create_task_carries_a_two_line_mission(self):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            scripts = Path(directory) / 'fakes' / 'scripts'
            scripts.mkdir(parents=True)
            (scripts / 'a.json').write_text(json.dumps({'request_id': 'r1', 'tasks': [{'task_id': 't1', 'title': 'Do it'}]}))
            calls = model.orchestrator_calls(str(scripts), 'The user created Request r1 now')
            create = next(arguments for _, tool, arguments in calls if tool == 'create_task')
            mission = create['launch']['mission']
            self.assertGreaterEqual(len([line for line in mission.splitlines() if line.strip()]), 2)


# Stands in for the Node SDK client: its Claude leaves a descendant in the leader's group, then the
# leader ends without running its finally (crash) or exits cleanly without stopping it (exit).
LEADER = r'''
import json, os, signal, subprocess, sys
claude = subprocess.Popen([sys.executable, '-I', sys.argv[1], '--session-id=00000000-0000-4000-8000-000000000300'],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE)
def send(value):
    claude.stdin.write((json.dumps(value) + '\n').encode())
    claude.stdin.flush()
def until(kind):
    while json.loads(claude.stdout.readline())['type'] != kind:
        pass
try:
    send({'type': 'control_request', 'request_id': 'init', 'request': {'subtype': 'initialize'}})
    until('system')
    send({'type': 'user', 'uuid': '00000000-0000-4000-8000-000000000301', 'message': {'role': 'user', 'content': 'fixture'}})
    until('result')
    print('ready', flush=True)
    if sys.argv[2] == 'crash':
        os.kill(os.getpid(), signal.SIGKILL)
    os._exit(0)
finally:
    claude.kill()
'''

# A client that is still alive when the leader ends: it exits only when its group is signalled.
LINGERING_CLIENT = r'''
import os, runpy, sys
client = os.getpid()
real_exit = os._exit
def linger_then_exit(code):
    if os.getpid() == client:
        os.read(os.pipe()[0], 1)
    real_exit(code)
os._exit = linger_then_exit
sys.argv = [os.environ['LINGERING_TARGET']] + sys.argv[1:]
runpy.run_path(sys.argv[0], run_name='__main__')
'''


def await_completion(state):
    # The descendant holds this lock until the kernel closes its files, which can follow NOTE_EXIT.
    with open(state / 'completion', 'rb') as completion:
        fcntl.flock(completion, fcntl.LOCK_EX)


class OwnedClientTeardown(unittest.TestCase):
    def exercise(self, after_started, expected, running=True):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            config = {'work': directory, 'env': {'HOME': directory, 'PATH': '/usr/bin:/bin', 'PYTHONNOUSERSITE': '1'}}
            script = 'import signal; print("ready", flush=True); ' + ('signal.pause()' if running else 'raise SystemExit(0)')
            children, observed = [], {}
            def ready(child):
                children.append(child)
                self.assertEqual(child.stdout.readline(), b'ready\n')
                after_started(child)
            try:
                with harness.Interruptions() as interruptions:
                    if expected is None:
                        result = harness._owned_client([sys.executable, '-I', '-u', '-c', script], config, subprocess.PIPE, subprocess.PIPE, interruptions, observed, ready)
                        self.assertEqual(result, 0)
                    else:
                        with self.assertRaises(type(expected)) as failure:
                            harness._owned_client([sys.executable, '-I', '-u', '-c', script], config, subprocess.PIPE, subprocess.PIPE, interruptions, observed, ready)
                        if not isinstance(expected, harness.HarnessInterrupted):
                            self.assertIs(failure.exception, expected, 'Cleanup must preserve the original failure object')
                    self.assertTrue(observed['client_exit_waited'], 'Interruption/error must positively wait for its actual owned client')
                    self.assertEqual(observed['group_survivors'], [])
                    self.assertEqual(len(children), 1)
                    with self.assertRaises(ChildProcessError):
                        os.waitpid(children[0].pid, os.WNOHANG)
                    return observed, list(interruptions.received)
            finally:
                # Also owns cleanup when a deliberate guard ablation makes the assertions fail.
                for child in children:
                    if child.poll() is None:
                        child.kill()
                    child.wait()
                    child.stdout.close()
                    child.stderr.close()

    def abandoned_descendant(self, ending, lingering_client=False):
        state = Path(tempfile.mkdtemp(prefix='nc-', dir='/tmp')).resolve()
        self.addCleanup(shutil.rmtree, state)
        config = {'work': str(state), 'env': {'HOME': str(state), 'PATH': '/usr/bin:/bin', 'FIXTURE_STATE': str(state)}}
        client = DESCENDANT_FAKE_CLAUDE
        if lingering_client:
            client = state / 'lingering_client.py'
            client.write_text(LINGERING_CLIENT)
            config['env']['LINGERING_TARGET'] = str(DESCENDANT_FAKE_CLAUDE)
        children, descendant, observed, failure = [], {}, {}, None
        def ready(child):
            children.append(child)
            self.assertEqual(child.stdout.readline(), b'ready\n')
            captured = json.loads((state / 'capture.json').read_text())['descendant_pid']
            descendant.update(harness.process_identity(captured) or {})
            self.assertEqual(descendant.get('pgid'), child.pid, 'The descendant must start in the leader group')
        self.addCleanup(self.release, children, state, descendant)
        with harness.Interruptions() as interruptions:
            try:
                harness._owned_client([sys.executable, '-I', '-u', '-c', LEADER, str(client), ending], config, subprocess.PIPE, subprocess.PIPE, interruptions, observed, ready)
            except RuntimeError as error:
                failure = error
        self.assertTrue(descendant, 'The leader must report its live descendant first')
        self.assertNotEqual(harness.process_identity(descendant['pid']), descendant, 'descendant-fake-claude descendant ' + harness.describe(descendant) + ' survived the leader')
        await_completion(state)
        own_client = json.loads((state / 'capture.json').read_text())['root_pid']
        survivors = [member for member in observed['group_survivors'] if member['pid'] != own_client]
        self.assertEqual(survivors, [descendant], 'Only the leader group members other than its still-exiting client count')
        if lingering_client:
            self.assertIn(own_client, [member['pid'] for member in observed['group_survivors']])
        self.assertIn('Owned client left live process group members: ' + harness.describe(descendant), str(failure))
        self.assertTrue(observed['client_exit_waited'])
        return observed

    def release(self, children, state, descendant):
        # A survivor (guard ablation) is stopped through its own socket, never by a PID that may be reused.
        if descendant and harness.process_identity(descendant['pid']) == descendant:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.connect(str(state / 'd'))
                connection.sendall(b'stop\n')
                connection.recv(64)
            await_completion(state)
        for child in children:
            child.wait()
            child.stdout.close()
            child.stderr.close()

    def test_leader_killed_before_its_finally_leaves_no_live_descendant(self):
        observed = self.abandoned_descendant('crash')
        self.assertEqual(observed['client_exit_code'], -signal.SIGKILL)

    def test_clean_leader_exit_that_abandons_a_descendant_fails_and_kills_it(self):
        observed = self.abandoned_descendant('exit')
        self.assertEqual(observed['client_exit_code'], 0)

    def test_client_still_alive_when_the_leader_ends_is_swept_without_counting_as_the_descendant(self):
        observed = self.abandoned_descendant('crash', lingering_client=True)
        self.assertEqual(observed['client_exit_code'], -signal.SIGKILL)

    def test_group_is_never_signalled_after_its_leader_is_reaped(self):
        child = subprocess.Popen(['/usr/bin/true'], start_new_session=True)
        child.wait()
        with self.assertRaises(RuntimeError):
            harness._signal_group(child)

    def test_sandbox_profile_stays_deny_default_without_mach_lookup(self):
        profile = harness.sandbox_profile(Path('/fixture/runtime'), 4242).splitlines()
        self.assertEqual(profile[:3], ['(version 1)', '(deny default)', '(deny mach-lookup)'])
        self.assertIn('(allow signal (target same-sandbox))', profile)
        self.assertEqual([line for line in profile if 'network' in line], ['(allow network-outbound (remote ip "localhost:4242"))'])
        self.assertIn('(allow file-read-data (literal "/"))', profile)
        self.assertIn('(allow file-read-metadata (literal "/fixture") (literal "/"))', profile)
        self.assertEqual([line for line in profile if line.startswith('(allow file-read') and '(subpath "/")' in line], [])

    def test_keyboard_interrupt_keeps_primary_and_reaps_actual_client(self):
        primary = KeyboardInterrupt('fixture interruption')
        def interrupt(_child):
            raise primary
        observed, _ = self.exercise(interrupt, primary)
        self.assertLess(observed['client_exit_code'], 0)

    def test_sigterm_is_handled_and_waits_actual_client(self):
        def interrupt(_child):
            os.kill(os.getpid(), signal.SIGTERM)
        observed, received = self.exercise(interrupt, harness.HarnessInterrupted('expected signal'))
        self.assertEqual(received, [signal.SIGTERM])
        self.assertLess(observed['client_exit_code'], 0)

    def test_reported_stop_error_and_repeated_signal_do_not_mask_primary_or_skip_wait(self):
        primary = RuntimeError('first fixture failure')
        real_stop = harness.stop_leader
        def reported_stop(child):
            real_stop(child)
            os.kill(os.getpid(), signal.SIGTERM)
            os.kill(os.getpid(), signal.SIGTERM)
            raise OSError('reported fixture stop error after actual request')
        harness.stop_leader = reported_stop
        self.addCleanup(setattr, harness, 'stop_leader', real_stop)
        def interrupt(_child):
            raise primary
        observed, received = self.exercise(interrupt, primary)
        self.assertEqual(received, [signal.SIGTERM])
        self.assertIn('reported fixture stop error', observed['cleanup_errors'][0])

    def test_actual_client_exit_does_not_substitute_for_native_exit_report(self):
        observed, _ = self.exercise(lambda _child: None, None, running=False)
        self.assertEqual(observed['client_exit_code'], 0)
        self.assertFalse(harness.native_exit_evidence(None))
        self.assertFalse(harness.native_exit_evidence({'cleanupKnown': True, 'actualSpawns': [observed['client_pid']], 'exits': []}))
        self.assertFalse(harness.native_exit_evidence({'cleanupKnown': True, 'actualSpawns': [observed['client_pid']], 'exits': [{'actualExit': True}]}))

    def test_failed_spawn_has_no_impossible_wait(self):
        with tempfile.TemporaryDirectory(dir=os.environ['TEST_TMPDIR']) as directory:
            observed = {}
            with harness.Interruptions() as interruptions:
                with self.assertRaises(FileNotFoundError):
                    harness._owned_client([str(Path(directory) / 'absent')], {'work': directory, 'env': {'HOME': directory}}, subprocess.PIPE, subprocess.PIPE, interruptions, observed)
            self.assertFalse(observed['client_started'])
            self.assertFalse(observed['client_exit_waited'])
            self.assertEqual(observed['cleanup_errors'], [])


if __name__ == '__main__':
    unittest.main()
