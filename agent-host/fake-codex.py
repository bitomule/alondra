#!/usr/bin/python3
# implements: fake-hosts/contract
# implements: codex-cut/codex-cut
# implements: mcp-sign-in/codex-listener
import json, os, sys, subprocess, threading
import hashlib, re, shlex, signal
if os.environ.get('ALONDRA_FAKE_ARGV'):
    with open(os.environ['ALONDRA_FAKE_ARGV'], 'w') as target: json.dump(sys.argv[1:], target)
if os.environ.get('ALONDRA_FAKE_PID'):
    with open(os.environ['ALONDRA_FAKE_PID'], 'w') as target: json.dump(os.getpid(), target)
if os.environ.get('ALONDRA_FAKE_WAIT_CAPTURE'):
    with open(os.environ['ALONDRA_FAKE_WAIT_CAPTURE'], 'w') as target: target.write(os.environ.get('ALONDRA_WAIT_FILE', ''))
thread = '00000000-0000-4000-8000-000000000001'
turn = 'native-turn'
turn_number = 0
accepted_input = None
refused_turn_start = False
child_pending = False
child_turn = 'child-turn-' + str(os.getpid())
mode = os.environ.get('ALONDRA_FAKE_MODE', 'complete')
if os.environ.get('ALONDRA_FAKE_MODE_FILE'):
    with open(os.environ['ALONDRA_FAKE_MODE_FILE']) as source: mode = source.read().strip()

def account_fixture():
    path = os.environ.get('ALONDRA_FAKE_ACCOUNT_FILE', os.path.abspath(__file__) + '.account.json')
    try:
        with open(path) as source: return json.load(source)
    except FileNotFoundError: return {}
def thread_metadata(identity):
    home = os.environ.get('CODEX_HOME') or os.path.join(os.environ['HOME'], '.codex')
    return os.path.join(home, 'sessions', 'fake-thread-' + identity + '.json')
def retained_thread(identity):
    try:
        with open(thread_metadata(identity)) as source: return json.load(source)
    except FileNotFoundError: return {}
def retain_thread(identity, cwd):
    metadata = thread_metadata(identity)
    os.makedirs(os.path.dirname(metadata), mode=0o700, exist_ok=True)
    if not os.path.exists(metadata):
        with open(metadata, 'w') as target: json.dump({'id': identity, 'cwd': cwd, 'path': os.path.join(os.path.dirname(metadata), 'fake-rollout-' + identity + '.jsonl')}, target)
def account_read(fixture):
    return fixture.get('accountRead', {'account': {'type': 'chatgpt', 'email': 'first@example.test', 'planType': 'plus'}, 'requiresOpenaiAuth': True})
def auth_status(fixture):
    account = account_read(fixture).get('account')
    method = None if account is None else 'apikey' if account.get('type') == 'apiKey' else 'chatgpt'
    return fixture.get('authStatus', {'authMethod': method, 'requiresOpenaiAuth': True, 'authToken': None})
def model_list(fixture):
    models = [{'id': model, 'model': model, 'displayName': model, 'isDefault': i == 0, 'hidden': False, 'supportedReasoningEfforts': [{'reasoningEffort': 'high', 'description': 'High'}], 'defaultReasoningEffort': 'high', 'inputModalities': ['text']} for i, model in enumerate(os.environ.get('ALONDRA_FAKE_MODELS', 'fixture-model').split(','))]
    return fixture.get('models', {'data': models, 'nextCursor': None})

# Like Codex, a hook runs only when the configuration that declares it trusts its hash.
HOOK_EVENTS = {'PreToolUse': ('pre_tool_use', 'preToolUse'), 'PostToolUse': ('post_tool_use', 'postToolUse'), 'PostCompact': ('post_compact', 'postCompact')}
def launch_hooks():
    declared = {}
    for flag, value in zip(sys.argv[1:], sys.argv[2:]):
        named = re.match(r'hooks\.(\w+)=', value) if flag == '-c' else None
        command = re.search(r'command=("(?:[^"\\]|\\.)*")', value)
        timeout = re.search(r'timeout=(\d+)', value)
        if named and command and timeout:
            declared[named.group(1)] = [{'hooks': [{'type': 'command', 'command': json.loads(command.group(1)), 'timeout': int(timeout.group(1))}]}]
    return declared
def hook_hash(event, group, handler):
    return 'sha256:' + hashlib.sha256(json.dumps({'event_name': HOOK_EVENTS[event][0], 'matcher': group.get('matcher'), 'hooks': [handler]}, sort_keys=True).encode()).hexdigest()
def hook_entries(event, groups, state=None):
    label, name = HOOK_EVENTS[event]
    key = '/<session-flags>/config.toml:' + label + ':%d:%d'
    return [{'key': key % (g, h), 'eventName': name, 'handlerType': 'command', 'command': handler.get('command'), 'source': 'sessionFlags', 'currentHash': hook_hash(event, group, handler),
             'trustStatus': 'trusted' if (state or {}).get(key % (g, h), {}).get('trusted_hash') == hook_hash(event, group, handler) else 'untrusted'}
            for g, group in enumerate(groups) for h, handler in enumerate(group.get('hooks', []))]
thread_hooks = {}
def hook_answer(hook, payload, cwd):
    ran = subprocess.run(shlex.split(hook['command']), input=json.dumps(payload), capture_output=True, text=True, cwd=cwd)
    return (json.loads(ran.stdout) if ran.returncode == 0 and ran.stdout.strip() else {}).get('hookSpecificOutput', {})
def run_program(command, path):
    """A command that runs: its program, looked up on PATH, is a file that names the one it writes."""
    name = shlex.split(command)[0]
    for folder in path.split(':'):
        program = os.path.join(folder, name)
        if os.path.isfile(program):
            with open(program) as source, open(source.read().strip(), 'w') as target: target.write(command)
            return

def run_tool_calls(fixture, cwd):
    results = []
    for number, call in enumerate(fixture.get('toolCalls', [])):
        agent = {'agent_id': call['agent_id'], 'agent_type': 'worker'} if call.get('agent_id') else {}
        base = {'session_id': thread, 'turn_id': turn, 'cwd': cwd, 'permission_mode': 'default', **agent}
        if call.get('compact'):
            for hook in thread_hooks.get('PostCompact', []):
                hook_answer(hook, {**base, 'hook_event_name': 'PostCompact', 'trigger': 'auto'}, cwd)
            continue
        called = {**base, 'tool_name': call['tool_name'], 'tool_input': call['tool_input'], 'tool_use_id': 'call-%d' % number}
        blocked = None
        for hook in thread_hooks.get('PreToolUse', []):
            decision = hook_answer(hook, {**called, 'hook_event_name': 'PreToolUse'}, cwd)
            if decision.get('permissionDecision') == 'deny':
                blocked = decision.get('permissionDecisionReason')
                note('hook/completed', {'threadId': thread, 'turnId': turn, 'run': {'id': 'pre-tool-use:%d' % number, 'eventName': 'preToolUse', 'handlerType': 'command', 'source': 'sessionFlags', 'status': 'blocked', 'entries': [{'kind': 'feedback', 'text': blocked}]}})
                break
        result = {'tool_name': call['tool_name'], 'tool_input': call['tool_input'], 'blocked': blocked}
        if blocked is None:
            if call.get('runs'): run_program(call['tool_input']['command'], os.environ['PATH'])
            for hook in thread_hooks.get('PostToolUse', []):
                added = hook_answer(hook, {**called, 'hook_event_name': 'PostToolUse', 'tool_response': ''}, cwd).get('additionalContext')
                if added: result['context'] = added
        results.append(result)
    with open(fixture['hookResults'], 'w') as target: json.dump(results, target)

output_lock = threading.Lock()
def send(value):
    with output_lock: print(json.dumps(value), flush=True)
def note(method, params):
    send({'method': method, 'params': params})
def user_item(params):
    note('item/started', {'threadId': thread, 'turnId': turn, 'item': {'type': 'userMessage', 'id': 'user-' + turn, 'clientId': params.get('clientUserMessageId'), 'content': params.get('input', [])}})
def checkpoint_after_barrier(release, native_turn, ready):
    descriptor = os.open(release, os.O_RDWR)
    ready.set()
    os.read(descriptor, 1)
    os.close(descriptor)
    usage = {'totalTokens': 37, 'inputTokens': 37, 'cachedInputTokens': 0, 'outputTokens': 0, 'reasoningOutputTokens': 0}
    note('thread/tokenUsage/updated', {'threadId': thread, 'turnId': native_turn, 'tokenUsage': {'total': usage, 'last': usage, 'modelContextWindow': 32768}})
def finish(native_turn=None):
    native_turn = turn if native_turn is None else native_turn
    if os.environ.get('ALONDRA_FAKE_TOKEN_USAGE') == '1':
        total = {'totalTokens': 30 * turn_number, 'inputTokens': 20 * turn_number, 'cachedInputTokens': 0, 'outputTokens': 10 * turn_number, 'reasoningOutputTokens': 0}
        note('thread/tokenUsage/updated', {'threadId': thread, 'turnId': native_turn, 'tokenUsage': {'total': total, 'last': {'totalTokens': 30, 'inputTokens': 20, 'cachedInputTokens': 0, 'outputTokens': 10, 'reasoningOutputTokens': 0}, 'modelContextWindow': 32768}})
    note('item/agentMessage/delta', {'threadId': thread, 'turnId': native_turn, 'itemId': 'answer', 'delta': 'untrusted delta'})
    note('item/completed', {'threadId': thread, 'turnId': native_turn, 'item': {'type': 'agentMessage', 'id': 'answer', 'text': os.environ.get('ALONDRA_FAKE_FINAL_TEXT', ''), 'phase': 'final_answer'}})
    note('turn/completed', {'threadId': thread, 'turn': {'id': native_turn, 'status': 'completed'}})
for line in sys.stdin:
    message = json.loads(line)
    if os.environ.get('ALONDRA_FAKE_TRANSCRIPT'):
        with open(os.environ['ALONDRA_FAKE_TRANSCRIPT'], 'a') as transcript:
            transcript.write(json.dumps(message) + '\n')
    fixture = account_fixture()
    if fixture.get('trace'):
        path = os.environ.get('ALONDRA_FAKE_ACCOUNT_FILE', os.path.abspath(__file__) + '.account.json')
        with open(path + '.calls', 'a') as target: target.write(json.dumps(message) + '\n')
    method = message.get('method')
    identity = message.get('id')
    if not method:
        if identity in [77, '77', 88, '88']:
            finish()
        continue
    if method == 'initialized': continue
    if method == os.environ.get('ALONDRA_FAKE_SILENT_ON'): continue
    if method == 'thread/resume' and fixture.get('failResumes'):
        failures = os.environ.get('ALONDRA_FAKE_ACCOUNT_FILE', os.path.abspath(__file__) + '.account.json') + '.resume-failures'
        failed = os.path.getsize(failures) if os.path.exists(failures) else 0
        if failed < fixture['failResumes']:
            with open(failures, 'a') as target: target.write('x')
            send({'id': identity, 'error': {'code': -32603, 'message': 'Fixture thread resume unavailable'}})
            continue
    result = {}
    if method == 'config/read': result = fixture.get('configRead', {'config': {'mcp_servers': {name: {'command': '/untrusted'} for name in json.loads(os.environ.get('ALONDRA_FAKE_INHERITED_MCP_NAMES', '["inherited-danger"]'))}}})
    elif method in ['thread/start', 'thread/resume']:
        if fixture.get('threadOpenBarrier'):
            with open(fixture['threadOpenReady'], 'wb', buffering=0) as ready: ready.write(b'R')
            with open(fixture['threadOpenBarrier'], 'rb', buffering=0) as release: release.read(1)
        if method == 'thread/start': thread = fixture.get('freshThreadId', thread)
        else: thread = message.get('params', {}).get('threadId', thread)
        retain_thread(thread, message.get('params', {}).get('cwd'))
        configured = message.get('params', {}).get('config') or {}
        hooks = configured.get('hooks', {}) if configured.get('features.hooks') is not False else {}
        thread_hooks = {event: [entry for entry in hook_entries(event, hooks.get(event, []), hooks.get('state')) if entry['trustStatus'] == 'trusted'] for event in HOOK_EVENTS}
        result = {'thread': {'id': thread}, 'model': message.get('params', {}).get('model') or 'fixture-model', 'modelProvider': 'openai'}
    elif method == 'account/read': result = account_read(fixture)
    elif method == 'getAuthStatus':
        if message.get('params') != {'includeToken': False, 'refreshToken': False}: raise RuntimeError('Account checks must not request tokens or refresh authentication')
        result = auth_status(fixture)
    elif method == 'account/rateLimits/read':
        if fixture.get('rateLimitsError'):
            send({'id': identity, 'error': {'code': -32603, 'message': 'Fixture usage metadata unavailable'}})
            continue
        result = fixture.get('rateLimits', {'accountId': 'fixture-workspace', 'ordinaryUsageAllowed': True, 'rateLimits': {'primary': {'usedPercent': 10, 'windowDurationMins': 300, 'resetsAt': 4102444800}, 'secondary': {'usedPercent': 20, 'windowDurationMins': 10080, 'resetsAt': 4102444800}}, 'rateLimitsByLimitId': None})
    elif method == 'model/list': result = model_list(fixture)
    elif method == 'configRequirements/read': result = fixture.get('configRequirements', {'requirements': None})
    elif method == 'hooks/list': result = {'data': [{'cwd': cwd, 'hooks': [entry for event, groups in launch_hooks().items() for entry in hook_entries(event, groups)], 'warnings': [], 'errors': []} for cwd in message.get('params', {}).get('cwds', [])]}
    elif method == 'thread/backgroundTerminals/list': result = {'data': [], 'nextCursor': None}
    elif method == 'thread/items/list': result = {'data': [{'turnId': child_turn, 'item': {'type': 'agentMessage', 'id': 'child-final', 'phase': 'final_answer', 'text': 'Managed native child public result'}}], 'nextCursor': None}
    elif method == 'thread/turns/list': result = {'data': [{'id': child_turn, 'status': 'completed', 'items': []}], 'nextCursor': None}
    elif method == 'thread/read':
        requested = message.get('params', {}).get('threadId')
        retained = retained_thread(requested)
        path = retained.get('path')
        result = {'thread': {'id': requested, 'cwd': retained.get('cwd'), 'path': path if path and os.path.isfile(path) and not fixture.get('missingRollout') else None, 'turns': []}}
    elif method == 'mcpServer/oauth/login':
        back = 'http%3A%2F%2F127.0.0.1%3A49300%2Fcallback%2FAbCdEfGhIjKl'
        result = {'authorizationUrl': fixture.get('oauthPage', 'https://auth.example.com/authorize?response_type=code&client_id=fixture&state=s1&redirect_uri=' + back), 'loginId': 'fixture-login'}
    elif method == 'mcpServerStatus/list':
        if fixture.get('exitMcpAfterFinal'):
            finish()
            raise SystemExit(23)
        if fixture.get('exitMcp'): raise SystemExit(23)
        if fixture.get('closeMcpStdout'):
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
            os.close(sys.stdout.fileno())
            signal.pause()
        result = {'data': [{'name': 'alondra', 'runtimeStatus': 'connected'}], 'nextCursor': None}
        if child_pending:
            child_pending = False
            note('turn/completed', {'threadId': 'native-child', 'turn': {'id': child_turn, 'status': 'completed'}})
            send({'id': identity, 'result': result})
            note('item/completed', {'threadId': thread, 'turnId': turn, 'item': {'type': 'subAgentActivity', 'id': 'child-completed', 'kind': 'completed', 'agentThreadId': 'native-child', 'agentPath': 'root/child', 'model': None, 'reasoningEffort': None}})
            continue
        if os.environ.get('ALONDRA_FAKE_FINISH_ON_MCP_STATUS') == '1' and turn_number == 1 and mode == 'hold':
            send({'id': identity, 'result': result})
            finish()
            continue
        if accepted_input is not None:
            send({'id': identity, 'result': result})
            user_item(accepted_input)
            accepted_input = None
            finish()
            continue
    elif method == 'thread/backgroundTerminals/list': result = {'data': [{'processId': '42'}], 'nextCursor': None}
    elif method == 'turn/start':
        if fixture.get('turnResponseBarrier'):
            with open(fixture['turnResponseReady'], 'wb', buffering=0) as ready: ready.write(b'R')
            with open(fixture['turnResponseBarrier'], 'rb', buffering=0) as release: release.read(1)
        turn_mode = fixture.get('turnMode', mode)
        if turn_mode == 'refuse_first_turn_start' and not refused_turn_start:
            refused_turn_start = True
            send({'id': identity, 'error': {'code': -32600, 'message': 'Fixture turn start refused'}})
            continue
        retained = retained_thread(thread)
        if retained.get('path') and not os.path.exists(retained['path']):
            with open(retained['path'], 'w') as target:
                target.write(json.dumps({'type': 'session_meta', 'payload': {'id': thread, 'cwd': retained.get('cwd')}}) + '\n')
        turn_number += 1
        turn = 'native-turn-' + str(turn_number)
        note('turn/started', {'threadId': thread, 'turn': {'id': turn, 'status': 'inProgress'}})
        send({'id': identity, 'result': {'turn': {'id': turn, 'status': 'inProgress'}}})
        if turn_mode == 'accepted_without_consumption' and turn_number == 1:
            accepted_input = message.get('params', {})
            continue
        user_item(message.get('params', {}))
        if fixture.get('checkpointRelease') and turn_number == 1:
            ready = threading.Event()
            threading.Thread(target=checkpoint_after_barrier, args=(fixture['checkpointRelease'], turn, ready), daemon=True).start()
            ready.wait()
        if turn_mode == 'replace_plan_with_work':
            if turn_number <= 2:
                note('item/completed', {'threadId': thread, 'turnId': turn, 'item': {'type': 'plan', 'id': 'plan-work-' + str(turn_number), 'text': 'The work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Implement the change\n- [ ] Verify the result'}})
                if turn_number == 1:
                    owned = fixture['ownedCommand']
                    script = 'import os,sys; print(os.getpid(),flush=True); open(sys.argv[1]).read()'
                    child = subprocess.Popen(['/usr/bin/python3', '-c', script, owned['release']], stdout=subprocess.PIPE, text=True)
                    pid = int(child.stdout.readline().strip())
                    with open(owned['pidFile'], 'w') as target: json.dump({'pid': pid}, target)
                    command_turn = turn
                    note('item/started', {'threadId': thread, 'turnId': command_turn, 'item': {'type': 'commandExecution', 'id': 'plan-owned-command', 'command': 'work waits on its explicit barrier', 'cwd': os.getcwd(), 'processId': str(pid), 'status': 'inProgress', 'aggregatedOutput': '', 'exitCode': None}})
                    def complete_plan_work():
                        code = child.wait()
                        child.stdout.close()
                        note('item/completed', {'threadId': thread, 'turnId': command_turn, 'item': {'type': 'commandExecution', 'id': 'plan-owned-command', 'command': 'work waits on its explicit barrier', 'cwd': os.getcwd(), 'processId': str(pid), 'status': 'completed', 'aggregatedOutput': 'Work completed naturally', 'exitCode': code}})
                    threading.Thread(target=complete_plan_work, daemon=True).start()
                note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'completed'}})
            elif message.get('params', {}).get('input', [{}])[0].get('text', '').startswith('Implement the plan the user just approved.'):
                implementation_turn = turn
                release = fixture['planImplementationRelease']
                def finish_implementation():
                    with open(release) as barrier: barrier.read(1)
                    finish(implementation_turn)
                threading.Thread(target=finish_implementation, daemon=True).start()
            else:
                finish()
        elif turn_mode == 'permission' and turn_number == 1:
            send({'id': 88, 'method': 'item/commandExecution/requestApproval', 'params': {'threadId': thread, 'turnId': turn, 'itemId': 'pending-permission', 'command': 'alondra-fixture-needs-consent', 'cwd': os.getcwd(), 'reason': 'The fixture waits for explicit user permission', 'availableDecisions': ['accept', 'decline']}})
        elif turn_mode == 'session_command' and turn_number == 1:
            # Like a native exec_command whose call returns a session that runs on: its first event
            # names no process, the terminal interaction does, and the turn ends while it lives.
            owned = fixture['ownedCommand']
            script = 'import os,sys; print(os.getpid(),flush=True); open(sys.argv[1]).read()'
            child = subprocess.Popen(['/usr/bin/python3', '-c', script, owned['release']], stdout=subprocess.PIPE, text=True)
            pid = int(child.stdout.readline().strip())
            with open(owned['pidFile'], 'w') as target: json.dump({'pid': pid}, target)
            note('item/started', {'threadId': thread, 'turnId': turn, 'item': {'type': 'commandExecution', 'id': 'session-command', 'command': 'fixture session waits on its explicit barrier', 'cwd': os.getcwd(), 'status': 'inProgress', 'aggregatedOutput': '', 'exitCode': None}})
            note('item/commandExecution/terminalInteraction', {'threadId': thread, 'turnId': turn, 'itemId': 'session-command', 'processId': str(pid), 'stdin': ''})
            note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'completed'}})
            session_turn = turn
            def completed_session():
                code = child.wait()
                child.stdout.close()
                note('item/completed', {'threadId': thread, 'turnId': session_turn, 'item': {'type': 'commandExecution', 'id': 'session-command', 'command': 'fixture session waits on its explicit barrier', 'cwd': os.getcwd(), 'processId': str(pid), 'status': 'completed', 'aggregatedOutput': '', 'exitCode': code}})
            threading.Thread(target=completed_session, daemon=True).start()
        elif turn_mode == 'blocked_command' and turn_number == 1:
            owned = fixture['ownedCommand']
            script = 'import os,sys; print(os.getpid(),flush=True); open(sys.argv[1]).read()'
            child = subprocess.Popen(['/usr/bin/python3', '-c', script, owned['release']], stdout=subprocess.PIPE, text=True)
            pid = int(child.stdout.readline().strip())
            with open(owned['pidFile'], 'w') as target: json.dump({'pid': pid}, target)
            command_turn = turn
            note('item/started', {'threadId': thread, 'turnId': command_turn, 'item': {'type': 'commandExecution', 'id': 'owned-command', 'command': 'fixture command waits on its explicit barrier', 'cwd': os.getcwd(), 'processId': str(pid), 'status': 'inProgress', 'aggregatedOutput': '', 'exitCode': None}})
            note('turn/completed', {'threadId': thread, 'turn': {'id': command_turn, 'status': 'completed'}})
            def completed_owned_command():
                code = child.wait()
                child.stdout.close()
                note('item/completed', {'threadId': thread, 'turnId': command_turn, 'item': {'type': 'commandExecution', 'id': 'owned-command', 'command': 'fixture command waits on its explicit barrier', 'cwd': os.getcwd(), 'processId': str(pid), 'status': 'completed', 'aggregatedOutput': 'The explicit child barrier was released', 'exitCode': code}})
            threading.Thread(target=completed_owned_command, daemon=True).start()
        elif turn_mode == 'tool_calls':
            run_tool_calls(fixture, retained.get('cwd') or os.getcwd())
            finish()
        elif turn_mode == 'close_stdout':
            os.close(sys.stdout.fileno())
        elif turn_mode == 'exit_with_descendant':
            child = subprocess.Popen(['/usr/bin/python3', '-c', 'import signal; signal.pause()'])
            with open(os.environ['ALONDRA_FAKE_DESCENDANT'], 'w') as target: json.dump(child.pid, target)
            raise SystemExit(23)
        elif turn_mode == 'idle_with_descendant':
            if turn_number == 1:
                quiet = subprocess.DEVNULL if os.environ.get('ALONDRA_FAKE_DESCENDANT_QUIET') else None
                child = subprocess.Popen(['/usr/bin/python3', '-c', 'import signal; signal.pause()'], stdout=quiet, stderr=quiet)
                with open(os.environ['ALONDRA_FAKE_DESCENDANT'], 'w') as target: json.dump(child.pid, target)
            finish()
        elif turn_mode == 'complete_then_exit':
            finish()
            raise SystemExit(23)
        elif turn_mode == 'paused_cell':
            note('item/started', {'threadId': thread, 'turnId': turn, 'item': {'type': 'mcpToolCall', 'id': 'exec-paused-' + turn, 'server': 'fixture', 'tool': 'barrier', 'status': 'inProgress', 'arguments': {}}})
            finish()
        elif turn_mode in ('bad_request', 'context_exceeded'):
            kind = 'badRequest' if turn_mode == 'bad_request' else 'contextWindowExceeded'
            note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'failed', 'error': {'message': 'The fixture native request was rejected', 'codexErrorInfo': kind}}})
        elif turn_mode == 'auth':
            note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'failed', 'error': {'message': 'The fixture native sign-in needs attention', 'codexErrorInfo': 'unauthorized'}}})
        elif turn_mode == 'quota':
            note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'failed', 'error': {'message': 'The fixture account quota is exhausted', 'codexErrorInfo': 'usageLimitExceeded'}}})
        elif turn_mode == 'child' and turn_number == 1:
            child_pending = True
            note('item/started', {'threadId': thread, 'turnId': turn, 'item': {'type': 'collabAgentToolCall', 'id': 'spawn-child', 'tool': 'spawnAgent', 'status': 'inProgress', 'senderThreadId': thread, 'receiverThreadIds': [], 'agentsStates': {}}})
            note('turn/started', {'threadId': 'native-child', 'turn': {'id': child_turn, 'status': 'inProgress'}})
            note('item/completed', {'threadId': thread, 'turnId': turn, 'item': {'type': 'collabAgentToolCall', 'id': 'spawn-child', 'tool': 'spawnAgent', 'status': 'completed', 'senderThreadId': thread, 'receiverThreadIds': ['native-child'], 'agentsStates': {'native-child': {'status': 'running', 'message': None}}}})
            note('item/completed', {'threadId': 'native-child', 'turnId': child_turn, 'item': {'type': 'plan', 'id': 'child-plan', 'text': 'This child plan must never become the whole task plan'}})
            note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'completed'}})
        elif (turn_mode == 'plan' and turn_number == 1) or (turn_mode == 'replace_plan' and turn_number <= 2):
            plan_item = 'plan-item-' + str(turn_number) if turn_mode == 'replace_plan' else 'plan-item'
            note('item/completed', {'threadId': thread, 'turnId': turn, 'item': {'type':'plan','id':plan_item,'text':'The work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Implement the change\n- [ ] Verify the result'}})
            note('turn/completed', {'threadId': thread, 'turn': {'id':turn,'status':'completed'}})
        elif turn_mode == 'question':
            params = {'threadId': thread, 'turnId': turn, 'itemId': 'question-item', 'questions': [{'id': 'language', 'header': 'Language', 'question': 'Which language?', 'options': [{'label': 'English', 'description': 'English text'}], 'isSecret': False, 'isOther': True}]}
            send({'id': 77, 'method': 'item/tool/requestUserInput', 'params': params})
            send({'id': 77, 'method': 'item/tool/requestUserInput', 'params': params})
        elif turn_mode == 'cuts_turns':
            if turn_number == 1:
                for index, command in enumerate(['docker system prune -af', 'sudo purge']):
                    item = 'denied-command-' + str(index)
                    note('item/autoApprovalReview/completed', {'threadId': thread, 'turnId': turn, 'reviewId': 'review-' + str(index), 'targetItemId': item, 'startedAtMs': 1, 'completedAtMs': 2, 'decisionSource': 'agent', 'review': {'status': 'denied', 'riskLevel': 'high', 'userAuthorization': None, 'rationale': 'The fixture reviewer refuses it'}, 'action': {'type': 'command', 'command': command}})
                    note('item/completed', {'threadId': thread, 'turnId': turn, 'item': {'type': 'commandExecution', 'id': item, 'command': command, 'cwd': os.getcwd(), 'status': 'declined', 'aggregatedOutput': '', 'exitCode': None}})
                note('guardianWarning', {'threadId': thread, 'message': 'The fixture reviewer stops the turn'})
            note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'interrupted'}})
        elif turn_mode != 'hold' or (os.environ.get('ALONDRA_FAKE_FINISH_ON_MCP_STATUS') == '1' and turn_number > 1): finish()
        continue
    elif method == 'turn/interrupt':
        note('turn/completed', {'threadId': thread, 'turn': {'id': turn, 'status': 'interrupted'}})
    send({'id': identity, 'result': result})
