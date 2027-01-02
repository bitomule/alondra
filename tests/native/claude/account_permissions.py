# implements: node-environment/account
"""Opt-in: what the unmodified native Claude asks the user when a node of an added account reads its
own saved output, and which Keychain entry it signs in from. The model is a loopback double, and
`security` a script that only writes down what it is asked.

The account's folder links `projects` to the fixture's ~/.claude/projects, as Alondra prepares it. A
command the classifier would decide is denied here, because no classifier runs with the double: what
the test reads is whether Claude asks the user (`can_use_tool`) or not.
"""
import http.server
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import uuid

HERE = Path(__file__).resolve().parent
NATIVE_EXIT_SECONDS = 120
SECURITY = '#!/bin/sh\necho "$@" >> "$SECURITY_LOG"\nexit 44\n'


def harness():
    spec = importlib.util.spec_from_file_location('native_fixture', HERE / 'run.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def sse(content, stop):
    start = {'type': 'tool_use', 'id': content['id'], 'name': content['name'], 'input': {}} if content['type'] == 'tool_use' else {'type': 'text', 'text': ''}
    delta = {'type': 'input_json_delta', 'partial_json': json.dumps(content['input'])} if content['type'] == 'tool_use' else {'type': 'text_delta', 'text': content['text']}
    message = {'id': 'msg_' + uuid.uuid4().hex, 'type': 'message', 'role': 'assistant', 'model': 'fixture', 'content': [], 'stop_reason': None,
               'stop_sequence': None, 'usage': {'input_tokens': 1, 'output_tokens': 1}}
    events = [
        {'type': 'message_start', 'message': message},
        {'type': 'content_block_start', 'index': 0, 'content_block': start},
        {'type': 'content_block_delta', 'index': 0, 'delta': delta},
        {'type': 'content_block_stop', 'index': 0},
        {'type': 'message_delta', 'delta': {'stop_reason': stop, 'stop_sequence': None}, 'usage': {'output_tokens': 1}},
        {'type': 'message_stop'},
    ]
    return ''.join('event: ' + event['type'] + '\ndata: ' + json.dumps(event) + '\n\n' for event in events).encode()


class Model(http.server.ThreadingHTTPServer):
    """Asks for `command` in its first answer to a conversation and ends the turn in the next one."""
    daemon_threads = False

    def __init__(self):
        super().__init__(('127.0.0.1', 0), Handler)
        self.command = None


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.0'

    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['content-length'])))
        answered = 'tool_result' in json.dumps(body.get('messages'))
        if answered or not body.get('stream'):
            raw = sse({'type': 'text', 'text': 'done'}, 'end_turn')
        else:
            raw = sse({'type': 'tool_use', 'id': 'toolu_' + uuid.uuid4().hex, 'name': 'Bash', 'input': {'command': self.server.command, 'description': 'Read the saved output'}}, 'tool_use')
        self.send_response(200)
        self.send_header('content-type', 'text/event-stream')
        self.send_header('content-length', str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


def profile(runtime, native, port):
    quote = lambda value: json.dumps(str(value))
    return '\n'.join([
        '(version 1)', '(deny default)', '(deny mach-lookup)',
        '(allow process-fork)', '(allow signal (target same-sandbox))', '(allow process-info* (target self))', '(allow sysctl-read)',
        '(allow process-exec (literal ' + quote(native) + ') (literal ' + quote(runtime / 'bin/security') + ') (literal "/bin/sh") (literal "/bin/bash"))',
        '(allow file-read-data (literal "/"))',
        '(allow file-read-metadata ' + ' '.join('(literal ' + quote(parent) + ')' for parent in {*runtime.parents, *native.parents}) + ')',
        '(allow file-read* (subpath ' + quote(runtime) + ') (literal ' + quote(native) + ') (subpath "/System/Library") (subpath "/usr/lib") (subpath "/usr/share/icu") (subpath "/private/var/db/dyld") (literal "/bin/sh") (literal "/bin/bash") (literal "/private/var/select/sh") (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))',
        '(allow file-write* (subpath ' + quote(runtime / 'home') + ') (subpath ' + quote(runtime / 'tmp') + ') (subpath ' + quote(runtime / 'work') + ') (literal "/dev/null"))',
        '(allow network-outbound (remote ip "localhost:' + str(port) + '"))',
    ])


class Mac:
    def __init__(self, runtime, native, model):
        self.runtime, self.native, self.model = runtime, native, model
        self.home, self.work = runtime / 'home', runtime / 'work'
        self.account = self.home / '.alondra/accounts/work'
        self.shared = self.home / '.claude/projects'
        for folder in [self.account, self.shared, self.work, runtime / 'tmp', runtime / 'bin']:
            folder.mkdir(parents=True)
        (self.account / 'projects').symlink_to(self.shared)
        (self.account / '.claude').symlink_to('.')
        security = runtime / 'bin/security'
        security.write_text(SECURITY)
        security.chmod(0o700)
        (runtime / 'sandbox.sb').write_text(profile(runtime, native, model.server_port))

    def claude(self, arguments, environment, key):
        env = {'HOME': str(self.home), 'USER': 'ana', 'TMPDIR': str(self.runtime / 'tmp'), 'CLAUDE_CODE_TMPDIR': str(self.runtime / 'tmp'),
               'PATH': str(self.runtime / 'bin') + ':/usr/bin:/bin', 'SHELL': '/bin/bash', 'LANG': 'C.UTF-8', 'TZ': 'UTC', 'SECURITY_LOG': str(self.home / 'security.log'),
               'CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC': '1', 'DISABLE_AUTOUPDATER': '1', 'CLAUDE_CODE_MAX_RETRIES': '0', **environment}
        if key:
            env.update({'ANTHROPIC_API_KEY': key, 'ANTHROPIC_BASE_URL': 'http://127.0.0.1:' + str(self.model.server_port)})
        command = ['/usr/bin/sandbox-exec', '-f', str(self.runtime / 'sandbox.sb'), str(self.native), *arguments]
        return subprocess.Popen(command, cwd=self.work, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)

    def reads_its_output(self, key, environment, command, working_directory=False):
        """The reasons Claude gave the user when its session on the account ran `command`, which names
        the saved output as `{file}`."""
        session = str(uuid.uuid4())
        folder = Path(environment.get('CLAUDE_CONFIG_DIR', self.home / '.claude')) / 'projects' / re.sub('[^A-Za-z0-9]', '-', str(self.work)) / session
        file = folder / 'tool-results/output.txt'
        file.parent.mkdir(parents=True)
        file.write_text('one\ntwo\nthree\n')
        self.model.command = command.format(file=file)
        settings = {'permissions': {'additionalDirectories': [str(folder.resolve())]}} if working_directory else {}
        child = self.claude(['-p', '--input-format', 'stream-json', '--output-format', 'stream-json', '--verbose', '--permission-mode', 'auto',
                             '--permission-prompt-tool', 'stdio', '--session-id', session, '--settings', json.dumps(settings)], environment, key)
        asked, results = [], []
        watchdog = threading.Timer(NATIVE_EXIT_SECONDS, lambda: stop(child))
        watchdog.start()
        try:
            def send(message):
                child.stdin.write(json.dumps(message) + '\n')
                child.stdin.flush()
            send({'type': 'control_request', 'request_id': 'initialize', 'request': {'subtype': 'initialize', 'hooks': {}}})
            send({'type': 'user', 'session_id': '', 'parent_tool_use_id': None, 'message': {'role': 'user', 'content': 'Read the saved output'}})
            for line in child.stdout:
                message = json.loads(line)
                if message['type'] == 'control_request' and message['request']['subtype'] == 'can_use_tool':
                    asked.append(message['request'].get('decision_reason', ''))
                    send({'type': 'control_response', 'response': {'subtype': 'success', 'request_id': message['request_id'], 'response': {'behavior': 'deny', 'message': 'no'}}})
                if message['type'] == 'user':
                    results += [block for block in message['message']['content'] if isinstance(block, dict) and block.get('type') == 'tool_result']
                if message['type'] == 'result':
                    break
        finally:
            watchdog.cancel()
            stop(child)
        assert len(results) == 1, 'The command must reach the permission check exactly once: ' + json.dumps(results) + child.stderr.read()[-2000:]
        return asked

    def sign_in_entries(self, environment):
        log = self.home / 'security.log'
        log.unlink(missing_ok=True)
        child = self.claude(['auth', 'status', '--json'], environment, None)
        try:
            child.communicate(timeout=NATIVE_EXIT_SECONDS)
        finally:
            stop(child)
        return sorted(set(re.findall(r'find-generic-password .*-s (Claude Code-credentials\S*)', log.read_text() if log.exists() else '')))


def stop(child):
    """Ends the group of `child`. macOS answers EPERM for a group whose only member already exited."""
    try:
        os.killpg(child.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass
    child.wait()


def main():
    assert sys.platform == 'darwin' and os.uname().machine == 'arm64'
    fixture = harness()
    root = Path(tempfile.mkdtemp(prefix='claude-account-', dir=Path(os.environ['TEST_TMPDIR']).resolve(strict=True)))
    model = Model()
    thread = threading.Thread(target=model.serve_forever)
    thread.start()
    try:
        other = os.environ.get('ACCOUNT_PERMISSIONS_NATIVE')
        native = Path(other).resolve(strict=True) if other else root / 'claude'
        if not other:
            fixture.native_from_archive(Path(sys.argv[1]).resolve(strict=True), native)
        mac = Mac(root / 'runtime', native, model)
        folder = {'CLAUDE_CONFIG_DIR': str(mac.account)}
        node = {'CLAUDE_CONFIG_DIR': str(mac.account / '.claude'), 'CLAUDE_SECURESTORAGE_CONFIG_DIR': str(mac.account)}
        read = "sed -n '2,$p' {file}"
        observed = {
            'the folder': mac.reads_its_output(fixture.TOKEN, folder, read),
            'the folder, its session a working directory': mac.reads_its_output(fixture.TOKEN, folder, read, working_directory=True),
            'as a node starts': mac.reads_its_output(fixture.TOKEN, node, read),
            'as a node starts, through a variable': mac.reads_its_output(fixture.TOKEN, node, "T={file}; sed -n '2,$p' $T | head -5"),
            'the default account': mac.reads_its_output(fixture.TOKEN, {}, read),
        }
        entries = {'the folder': mac.sign_in_entries(folder), 'as a node starts': mac.sign_in_entries(node)}
        print(json.dumps({'asked': observed, 'sign_in': entries}, indent=2))
        for name in ['the folder', 'the folder, its session a working directory']:
            assert len(observed[name]) == 1 and 'resolves through a symlink' in observed[name][0], name + ': ' + json.dumps(observed[name])
        for name in ['as a node starts', 'as a node starts, through a variable', 'the default account']:
            assert observed[name] == [], name + ': ' + json.dumps(observed[name])
        assert len(entries['the folder']) == 1 and entries['as a node starts'] == entries['the folder'], entries
    finally:
        model.shutdown()
        model.server_close()
        thread.join()
        shutil.rmtree(root)


if __name__ == '__main__':
    main()
