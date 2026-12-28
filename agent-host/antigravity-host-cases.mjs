import assert from 'node:assert/strict';
import { appendFileSync, chmodSync, existsSync, lstatSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, watch, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { AntigravitySession, ANTIGRAVITY_CAPABILITIES, ANTIGRAVITY_VERSION, alondraMcpEnvironment, antigravityEnvironment, parseAgyVersion, agyVersionSupported, readKeyFile } from './antigravity-session.js';
import { ROOT, SESSION, input, KEY, MCP_COMMAND, method, notOffered, fixture, prompts, keyFolder, credentials } from './antigravity-session-fixture.mjs';

// spec: antigravity-host/host-opening/announces-itself [unit]
// spec: antigravity-host/host-opening/minimum-version [unit]
test('the host announces its own version and capabilities and agy versions are read strictly', () => {
  assert.equal(ANTIGRAVITY_VERSION, 'antigravity-acp-1');
  assert.deepEqual([...ANTIGRAVITY_CAPABILITIES], ['streaming_input', 'exact_decisions', 'owner_attach', 'commit_ack', 'interrupt', 'force_stop', 'set_model', 'set_permission_mode']);
  assert.deepEqual(parseAgyVersion('1.5.14')?.parts, [1, 5, 14]);
  assert.equal(parseAgyVersion('1.10.0 (build 7)')?.text, '1.10.0');
  assert.equal(parseAgyVersion('1.5.14-beta')?.text, '1.5.14');
  assert.equal(parseAgyVersion('1.5.14+build.7')?.text, '1.5.14');
  for (const unreadable of ['v1.5.14', 'agy 1.5.14', '1.5', '1.5.14beta', '1.5.14-', '01.5.14', '', undefined, 1.5]) assert.equal(parseAgyVersion(unreadable), undefined, String(unreadable));
  assert.equal(agyVersionSupported([1, 5, 12]), true);
  assert.equal(agyVersionSupported([1, 10, 0]), true);
  assert.equal(agyVersionSupported([2, 0, 0]), true);
  assert.equal(agyVersionSupported([1, 5, 11]), false);
  assert.equal(agyVersionSupported([0, 9, 99]), false);
});

// spec: antigravity-host/host-opening/starts-agy-acp-and-initializes [unit]
// spec: antigravity-host/host-opening/session-ready-says-what-opened [unit]
// spec: antigravity-host/host-opening/no-mcp-controls [unit]
// spec: antigravity-sessions/sessions/prompt-turn-sequence [unit]
// spec: antigravity-sessions/sessions/session-stored-privately [unit]
// spec: antigravity-sessions/sessions/close-is-orderly [unit]
test('a node opens a new session, streams its prompt and observes the contract sequence', { timeout: 30000 }, async (t) => {
  // assumption: agy reports a step's reasoning as `agent_thought_chunk` updates before its answer.
  // assumption: agy runs a `run_command` whose `BypassSandbox` is false without asking, reports it `in_progress`, then `completed` with its output and exit code in `rawOutput` and the output again as text content.
  const f = fixture(t, { script: [[{ thought: 'Thinking about it' }, { message: 'Hello from Antigravity' }, { tool: 'echo hi' }, { end: 'end_turn' }]], worker: { handoff_context: 'Handoff the daemon already gave this launch' }, config: { processGeneration: 'first-host' } });
  await f.session.offer(input(3), 'Fix the parser');
  const ended = await f.next(method('alondra/promptEnded'));
  const messages = f.messages();
  const initialize = messages.find((message) => message.method === 'initialize');
  assert.equal(initialize.jsonrpc, '2.0');
  assert.deepEqual(initialize.params, { protocolVersion: 1, clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false }, clientInfo: { name: 'alondra', title: 'Alondra', version: 'fixture-release' } });
  assert.equal(messages.some((message) => message.method === 'authenticate'), false, 'agy signs a Google account in by itself');
  const created = messages.find((message) => message.method === 'session/new').params;
  assert.equal(created.cwd, f.home);
  assert.deepEqual(created._meta, { antigravity: { systemPrompt: { append: 'Node instructions' } } });
  assert.equal(messages.some((message) => ['session/resume', 'session/load', 'session/set_config_option'].includes(message.method)), false);
  assert.deepEqual(messages.filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId), ['accept-edits'], 'Alondra\'s default mode runs in agy\'s accept-edits');
  const [prompt] = prompts(messages);
  assert.deepEqual(prompt.params, { sessionId: 'fixture-acp-session-1', prompt: [{ type: 'text', text: 'Fix the parser' }] }, 'a first launch gets neither instructions nor a handoff of the host');
  const starts = f.starts();
  assert.equal(starts.length, 1, 'agy acp is the only process the host starts');
  assert.deepEqual(starts[0].argv, ['acp', '--sandbox'], 'agy always runs in its sandbox and never skips permissions');

  const ready = f.events.find(method('alondra/sessionReady'));
  assert.equal(ready.kind, 'initialized');
  assert.deepEqual(ready.native, {});
  assert.deepEqual(ready.payload.params, { sessionId: 'fixture-acp-session-1', logicalConversationId: SESSION, cwd: f.home, model: 'gemini-4-carbon', processGeneration: 'first-host', resumed: false, agyVersion: '1.5.14' });
  const sent = f.events.find(method('alondra/promptSent'));
  assert.deepEqual(sent.payload.params, { sessionId: 'fixture-acp-session-1', inputId: input(3), turnId: prompt.id });
  assert.match(prompt.id, /^alondra:\d+$/);
  assert.deepEqual(sent.native, { turn_id: prompt.id });
  const updates = f.events.filter(method('session/update'));
  assert.deepEqual(updates.map((event) => event.payload.params.update.sessionUpdate), ['agent_thought_chunk', 'agent_message_chunk', 'tool_call', 'tool_call_update', 'usage_update']);
  assert(updates.every((event) => event.kind === 'message' && event.native.turn_id === prompt.id && event.payload.jsonrpc === '2.0'));
  assert.deepEqual(updates[2].payload.params.update, { sessionUpdate: 'tool_call', toolCallId: 'call_1', name: 'run_command', args: { BypassSandbox: false, CommandLine: 'echo hi' }, status: 'in_progress', kind: 'execute', title: 'echo hi', rawInput: { BypassSandbox: false, CommandLine: 'echo hi' } });
  const { usage, ...end } = ended.payload.params;
  assert.deepEqual(end, { sessionId: 'fixture-acp-session-1', inputId: input(3), turnId: prompt.id, stopReason: 'end_turn', model: 'gemini-4-carbon', modelUsed: true });
  assert.deepEqual(usage, {});
  assert.deepEqual(ended.native, { turn_id: prompt.id });
  const order = [f.events.indexOf(ready), f.events.indexOf(sent), ...updates.map((event) => f.events.indexOf(event)), f.events.indexOf(ended)];
  assert.deepEqual(order, [...order].sort((a, b) => a - b));

  const mappingPath = join(f.home, 'hosts', 'native-sessions', SESSION);
  assert.equal(lstatSync(mappingPath).mode & 0o777, 0o600);
  assert.equal(lstatSync(join(f.home, 'hosts', 'native-sessions')).mode & 0o777, 0o700);
  assert.deepEqual(JSON.parse(readFileSync(mappingPath, 'utf8')), { acpSessionId: 'fixture-acp-session-1', account: 'default', access: 'google', agyVersion: '1.5.14' });
  assert.deepEqual(await f.session.supportedModels(), [{ value: 'gemini-4-carbon' }, { value: 'gemini-4-neon' }, { value: 'fixture-model-extra' }]);
  await assert.rejects(f.session.mcpServerStatus());
  await assert.rejects(f.session.reconnectMcpServer('alondra'));
  await assert.rejects(f.session.mcpAuthenticate('alondra'));
  await assert.rejects(f.session.mcpClearAuth('alondra'));

  f.session.close(); await f.session.finished;
  assert.equal(f.session.failure, undefined);
  assert(f.messages().some((message) => message.method === 'session/close'), 'the advertised session/close is sent before the process ends');
  assert.equal(f.events.some(method('alondra/transportFailed')), false);
  assert.equal(f.events.filter((event) => event.type === 'process_exited').length, 1);
});

// spec: antigravity-host/host-opening/versions-read-from-initialize [unit]
// spec: antigravity-host/host-opening/refused-version-sends-nothing-else [unit]
for (const [version, code] of [['1.5.11', 'native_version_unsupported'], ['unknown', 'native_version_unreadable'], ['', 'native_version_unreadable']]) {
  test(`agy reporting version "${version}" is refused with ${code} before any input is offered`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { env: { ALONDRA_FAKE_AGY_VERSION: version } });
    await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered(code));
    await f.session.finished;
    assert.equal(f.session.failure, code);
    const refused = f.events.find(method('alondra/inputRefused'));
    assert.deepEqual(refused.payload.params, { sessionId: null, inputId: input(3), nativeSubmitted: false, code });
    assert.equal(refused.kind, 'diagnostic');
    assert.deepEqual(refused.native, {});
    assert.deepEqual(f.events.find(method('alondra/transportFailed')).payload.params, { code });
    assert.equal(f.events.at(-1).type, 'process_exited');
    assert.equal(f.messages().some((message) => message.method !== 'initialize'), false);
    assert.deepEqual(f.starts().map((start) => start.argv), [['acp', '--sandbox']], 'the version comes from initialize, never from a second process');
    assert.throws(() => f.session.offer(input(4), 'After the end'), notOffered(code));
  });
}

// spec: antigravity-host/host-opening/another-agent-is-incompatible [unit]
for (const [name, env] of [['another agent', { ALONDRA_FAKE_AGY_AGENT_NAME: 'Other Agent' }], ['another protocol', { ALONDRA_FAKE_AGY_PROTOCOL: '2' }], ['no session resume', { ALONDRA_FAKE_AGY_NO_RESUME: '1' }]]) {
  test(`an agy with ${name} is refused as incompatible`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { env });
    await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_incompatible'));
    await f.session.finished;
    assert.equal(f.session.failure, 'native_incompatible');
    assert.equal(f.messages().some((message) => message.method !== 'initialize'), false);
  });
}

// spec: antigravity-host/host-opening/signed-out-account-blocks [unit]
test('a signed-out account refuses the input as never offered and blocks the account', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_AGY_AUTH: 'signed_out' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('authentication_required'));
  await f.session.finished;
  const refused = f.events.findIndex(method('alondra/inputRefused'));
  const blocked = f.events.findIndex(method('alondra/accountBlocked'));
  assert(refused >= 0 && refused < blocked);
  assert.deepEqual(f.events[refused].payload.params, { sessionId: null, inputId: input(3), nativeSubmitted: false, code: 'authentication_required' });
  assert.deepEqual(f.events[blocked].payload.params, { sessionId: null, code: 'authentication_required' });
  const messages = f.messages();
  assert.equal(messages.some((message) => message.method === 'authenticate' || message.method === 'session/prompt'), false);
  assert(messages.some((message) => message.method === 'session/new'));
  assert.equal(f.session.failure, 'authentication_required');
  assert.deepEqual(f.events.find(method('alondra/transportFailed')).payload.params, { code: 'authentication_required' });
});

// Each example is its own test, so each gets its own deadline and its own fake agy process: the work
// is spawning that process and two prompts over a pipe, and it is not shared between examples.
// spec: antigravity-host/host-opening/instructions-placement [unit]
for (const [title, advertised, meta, text] of [
  ['in session/new _meta when agy advertises appending to its system prompt', '1', { antigravity: { systemPrompt: { append: 'Node instructions' } } }, 'Fix the parser'],
  ['ahead of the first prompt when agy does not advertise it', '0', undefined, 'Node instructions\n\nFix the parser'],
]) {
  test(`instructions go ${title}`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { env: { ALONDRA_FAKE_AGY_SYSTEM_PROMPT: advertised } });
    await f.session.offer(input(3), 'Fix the parser');
    await f.next(method('alondra/promptEnded'));
    f.session.offer(input(4), 'Then the tests');
    await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
    const messages = f.messages();
    assert.deepEqual(messages.find((message) => message.method === 'session/new').params._meta, meta);
    assert.deepEqual(prompts(messages).map((message) => message.params.prompt[0].text), [text, 'Then the tests']);
  });
}

// spec: antigravity-host/host-opening/alondra-mcp-server-given [unit]
// spec: antigravity-host/host-opening/no-mcp-server-no-session [unit]
test('the Alondra MCP server is given with the role environment, and a node without it never opens a session', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { env: { GEMINI_API_KEY: 'inherited-key-must-not-pass', ALONDRA_PORT: '47811', ALONDRA_UNKNOWN: 'not forwarded' } });
  await f.next(method('alondra/sessionReady'));
  const servers = f.messages().find((message) => message.method === 'session/new').params.mcpServers;
  assert.deepEqual(servers, [{
    name: 'alondra', command: MCP_COMMAND, args: ['mcp-node'],
    env: [
      { name: 'ALONDRA_HOME', value: f.home }, { name: 'ALONDRA_DOMAIN_CAPABILITY', value: 'fixture-capability' }, { name: 'ALONDRA_DOMAIN_PROTOCOL', value: '2' },
      { name: 'ALONDRA_SESSION_ID', value: 'fixture-node' }, { name: 'ALONDRA_PORT', value: '47811' }, { name: 'ALONDRA_PROVIDER', value: 'antigravity' },
    ],
  }]);

  const missing = fixture(t, { settings: { mcp_servers: {} } });
  await assert.rejects(missing.session.offer(input(3), 'Never sent'), notOffered('alondra_mcp_missing'));
  await missing.session.finished;
  assert.equal(missing.messages().some((message) => message.method === 'session/new'), false);
});

// spec: antigravity-host/host-opening/nodes-only [unit]
// spec: antigravity-host/host-opening/role-environment-never-orchestrator [unit]
test('the role environment names the antigravity provider and never an orchestrator', () => {
  const env = { ALONDRA_HOME: '/Users/ana/.alondra', ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'node', ALONDRA_PROVIDER: 'antigravity', GEMINI_API_KEY: KEY };
  const config = { worker: { settings: {} }, env, stateDirectory: '/Users/ana/.alondra/hosts/execution', sessionId: SESSION };
  const role = alondraMcpEnvironment(config);
  assert.equal(role.GEMINI_API_KEY, undefined);
  assert.equal(role.ALONDRA_CODEX_THREAD_MAPPING, undefined);
  assert.throws(() => alondraMcpEnvironment({ ...config, env: { ...env, ALONDRA_PROVIDER: 'codex' } }), /invalid/);
  assert.throws(() => alondraMcpEnvironment({ ...config, env: { ...env, ALONDRA_ORCHESTRATOR: '1' } }), /cannot inherit/);
  let spawned = false;
  assert.throws(() => new AntigravitySession({ ...config, env: { ...env, ALONDRA_PROVIDER: 'codex' }, executable: '/never-spawn', cwd: '/', observe() {}, beforeSpawn() { spawned = true; } }), /invalid/);
  assert.throws(() => new AntigravitySession({ ...config, worker: undefined, orchestrator: { settings: {} }, executable: '/never-spawn', cwd: '/', observe() {}, beforeSpawn() { spawned = true; } }), /nodes only/);
  assert.equal(spawned, false);
});

const inherited = { HOME: '/Users/ana', PATH: '/usr/bin:/bin', GEMINI_API_KEY: 'inherited', GOOGLE_API_KEY: 'inherited', GOOGLE_APPLICATION_CREDENTIALS: '/Users/ana/other.json', GOOGLE_CLOUD_PROJECT: 'other', GOOGLE_CLOUD_LOCATION: 'other', GOOGLE_CLOUD_QUOTA_PROJECT: 'other', GOOGLE_GENAI_USE_VERTEXAI: 'true', AGY_ADC_AUTH: 'true', GOOGLE_GEMINI_BASE_URL: 'https://example.com', GEMINI_HOME: '/Users/ana/other', AGY_ACP_FORCE_FILE_STORAGE: '1', SSH_CONNECTION: '203.0.113.7 51022 203.0.113.8 22' };

const environmentFor = (antigravity, accountId = 'work') => antigravityEnvironment({ env: inherited, accountId, stateDirectory: '/Users/ana/.alondra/hosts/execution', worker: { settings: { antigravity } } }, '/Users/ana/.alondra/hosts/execution/native-tmp-1');

// spec: antigravity-host/host-opening/environment-of-each-access [unit]
// spec: antigravity-host/host-opening/environment-always-set [unit]
test('each access builds its own environment and inherits no Google credential', (t) => {
  const { key } = keyFolder(t);
  const folder = '/Users/ana/.alondra/provider-accounts/antigravity/work';
  const google = environmentFor({ access: 'google' }, 'default');
  assert.deepEqual(credentials(google), {});
  assert.equal(google.AGY_CLI_DISABLE_AUTO_UPDATE, '1');
  assert.equal(google.TMPDIR, '/Users/ana/.alondra/hosts/execution/native-tmp-1');
  assert.equal(google.HOME, '/Users/ana');
  assert.deepEqual(credentials(environmentFor({ access: 'google', account_folder: folder })), { GEMINI_HOME: folder, AGY_ACP_FORCE_FILE_STORAGE: '1', SSH_CONNECTION: '127.0.0.1 0 127.0.0.1 0' });
  assert.deepEqual(credentials(environmentFor({ access: 'enterprise', account_folder: folder, project: 'fixture-project', location: 'global' })), { GEMINI_HOME: folder, AGY_ACP_FORCE_FILE_STORAGE: '1', SSH_CONNECTION: '127.0.0.1 0 127.0.0.1 0', GOOGLE_CLOUD_QUOTA_PROJECT: 'fixture-project', GOOGLE_CLOUD_LOCATION: 'global' });
  assert.deepEqual(credentials(environmentFor({ access: 'enterprise' }, 'default')), {});
  assert.deepEqual(credentials(environmentFor({ access: 'api_key', account_folder: folder, key_file: key })), { GEMINI_HOME: folder, GEMINI_API_KEY: KEY });
  assert.deepEqual(credentials(environmentFor({ access: 'cloud_project', account_folder: folder, key_file: key, project: 'fixture-project', location: 'us-central1' })), { GEMINI_HOME: folder, GOOGLE_API_KEY: KEY, GOOGLE_CLOUD_PROJECT: 'fixture-project', GOOGLE_CLOUD_QUOTA_PROJECT: 'fixture-project', GOOGLE_CLOUD_LOCATION: 'us-central1' });
  assert.deepEqual(credentials(environmentFor({ access: 'cloud_project', account_folder: folder, project: 'fixture-project', location: 'us-central1', credentials_file: '/Users/ana/service-account.json' })), { GEMINI_HOME: folder, AGY_ADC_AUTH: 'true', GOOGLE_CLOUD_PROJECT: 'fixture-project', GOOGLE_CLOUD_QUOTA_PROJECT: 'fixture-project', GOOGLE_CLOUD_LOCATION: 'us-central1', GOOGLE_APPLICATION_CREDENTIALS: '/Users/ana/service-account.json' });
  assert.deepEqual(credentials(environmentFor({ access: 'cloud_project', project: 'fixture-project' }, 'default')), { AGY_ADC_AUTH: 'true', GOOGLE_CLOUD_PROJECT: 'fixture-project', GOOGLE_CLOUD_QUOTA_PROJECT: 'fixture-project' });
  assert.throws(() => environmentFor({ access: 'other' }), /native_initialization_failed/);
});

// spec: antigravity-host/host-opening/host-reads-the-key-file [unit]
test('a key file is read only when it is a private regular file of the user', (t) => {
  const { folder, key } = keyFolder(t);
  assert.equal(readKeyFile(key), KEY);
  assert.throws(() => readKeyFile(join(folder, 'missing')), notOffered('authentication_required'));
  assert.throws(() => environmentFor({ access: 'api_key' }), notOffered('authentication_required'));
  const link = join(folder, 'link'); symlinkSync(key, link);
  assert.throws(() => readKeyFile(link), /native_initialization_failed/);
  const open = join(folder, 'open'); writeFileSync(open, KEY, { mode: 0o644 }); chmodSync(open, 0o644);
  assert.throws(() => readKeyFile(open), /native_initialization_failed/);
  const empty = join(folder, 'empty'); writeFileSync(empty, '\n', { mode: 0o600 });
  assert.throws(() => readKeyFile(empty), notOffered('authentication_required'));
  const large = join(folder, 'large'); writeFileSync(large, 'k'.repeat(5000), { mode: 0o600 });
  assert.throws(() => readKeyFile(large), /native_initialization_failed/);
  assert.throws(() => readKeyFile(folder), /native_initialization_failed/);
});

// spec: antigravity-host/host-opening/named-account-runs-on-its-folder [unit]
test('a named Google account runs agy on its own folder and file storage', { timeout: 30000 }, async (t) => {
  const account = '/Users/ana/.alondra/provider-accounts/antigravity/work';
  const f = fixture(t, { config: { accountId: 'work' }, settings: { account_folder: account }, env: { GEMINI_API_KEY: 'inherited-key-must-not-pass', GOOGLE_CLOUD_PROJECT: 'inherited-project', GEMINI_HOME: '/Users/ana/.gemini' } });
  await f.next(method('alondra/sessionReady'));
  const [start] = f.starts();
  assert.deepEqual(start.argv, ['acp', '--gemini-dir', account, '--sandbox']);
  assert.equal(start.values.GEMINI_HOME, account);
  assert.equal(start.values.AGY_ACP_FORCE_FILE_STORAGE, '1');
  assert.equal(start.values.SSH_CONNECTION, '127.0.0.1 0 127.0.0.1 0');
  assert.equal(start.values.AGY_CLI_DISABLE_AUTO_UPDATE, '1');
  assert.equal(start.geminiKeyMatches, null);
  assert.equal(start.names.includes('GOOGLE_CLOUD_PROJECT'), false);
  assert.equal(start.cwd, realpathSync(f.home));
});

// spec: antigravity-host/host-opening/api-key-reaches-only-agy [unit]
// spec: antigravity-nodes/nodes/key-reaches-only-its-agy [unit]
test('an API key reaches only agy\'s environment, never an observation, the MCP server or agy\'s input', { timeout: 30000 }, async (t) => {
  const { key } = keyFolder(t);
  const account = '/Users/ana/.alondra/provider-accounts/antigravity/paid';
  const f = fixture(t, { config: { accountId: 'paid' }, settings: { access: 'api_key', account_folder: account, key_file: key }, env: { GEMINI_API_KEY: 'inherited-key-must-not-pass', GOOGLE_API_KEY: 'inherited-key-must-not-pass' } });
  await f.session.offer(input(3), 'Use the key');
  await f.next(method('alondra/promptEnded'));
  const [start] = f.starts();
  assert.deepEqual(start.argv, ['acp', '--gemini-dir', account, '--sandbox']);
  assert.equal(start.values.GEMINI_HOME, account);
  assert.equal(start.geminiKeyMatches, true);
  assert.equal(start.googleKeyMatches, null);
  assert.equal(start.values.AGY_ACP_FORCE_FILE_STORAGE, undefined);
  assert.deepEqual(f.messages().find((message) => message.method === 'authenticate').params, { methodId: 'gemini-api-key' });
  f.session.close(); await f.session.finished;
  assert.equal(JSON.stringify(f.events).includes(KEY), false);
  assert.equal(readFileSync(join(f.record, 'messages.jsonl'), 'utf8').includes(KEY), false);
  assert.equal(readFileSync(join(f.home, 'hosts', 'native-sessions', SESSION), 'utf8').includes(KEY), false);
});

// spec: antigravity-host/host-opening/missing-key-refused-before-agy-starts [unit]
test('an API key account without its key is refused as signed out before agy starts', { timeout: 30000 }, async (t) => {
  const { folder } = keyFolder(t);
  const f = fixture(t, { settings: { access: 'api_key', key_file: join(folder, 'missing') } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('authentication_required'));
  await f.session.finished;
  assert.deepEqual(f.starts(), []);
  const blocked = f.events.findIndex(method('alondra/accountBlocked'));
  const failed = f.events.findIndex(method('alondra/transportFailed'));
  assert(blocked !== -1 && blocked < failed, 'the account is blocked before the transport fails');
  assert.deepEqual(f.events[failed].payload.params, { code: 'authentication_required' });
  assert.deepEqual(f.events.at(-1), { type: 'process_exited', exit_code: null, signal: null });
});

// spec: antigravity-host/host-opening/private-tmpdir [unit]
test('agy runs with a private TMPDIR of the host that is removed when the session fails', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_AGY_AUTH: 'signed_out' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('authentication_required'));
  await f.session.finished;
  const [start] = f.starts();
  const temporary = start.values.TMPDIR;
  assert.equal(start.tmpdirMode, 0o700);
  assert(temporary.startsWith(join(f.state, 'native-tmp-')));
  assert.equal(existsSync(temporary), false);
});

// spec: antigravity-host/host-opening/tmpdir-left-behind-is-not-fatal [unit]
test('a TMPDIR the host cannot empty never keeps the end of the session from being reported', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_AGY_LOCKED_TMPDIR: '1' } });
  await f.next(method('alondra/sessionReady'));
  const locked = join(f.starts()[0].values.TMPDIR, 'locked');
  // In the host binary an uncaught exception ends the process before it reports anything more.
  const uncaught = [];
  const monitor = (error) => uncaught.push(error);
  process.on('uncaughtExceptionMonitor', monitor);
  try {
    f.session.close();
    await f.session.finished;
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(uncaught, [], 'the host never throws from its end');
    assert(f.events.some((event) => event.type === 'process_exited'));
    assert(existsSync(join(locked, 'kept')), 'what the host could not remove stays');
  } finally {
    process.off('uncaughtExceptionMonitor', monitor);
    if (existsSync(locked)) chmodSync(locked, 0o700);
  }
});

// spec: antigravity-host/host-opening/model-then-thinking-level [unit]
// spec: antigravity-sessions/models/levels-and-efforts [unit]
test('the model is applied before the thinking level, and a later model change applies both again', { timeout: 30000 }, async (t) => {
  // assumption: agy falls back to the thinking level `medium` when a new model does not offer the one it had.
  // assumption: agy offers a model whose thinking levels include one with the value `extra`.
  const f = fixture(t, { settings: { initial_mode: 'plan' }, worker: { model: 'gemini-4-neon', effort: 'xhigh' } });
  const ready = await f.next(method('alondra/sessionReady'));
  assert.equal(ready.payload.params.model, 'gemini-4-neon');
  const options = () => f.messages().filter((message) => message.method === 'session/set_config_option').map((message) => message.params);
  const set = (configId, value) => ({ sessionId: 'fixture-acp-session-1', configId, value });
  assert.deepEqual(options(), [set('model', 'gemini-4-neon'), set('thought_level', 'xhigh')]);
  const opened = f.messages();
  const modeSet = opened.findIndex((message) => message.method === 'session/set_mode');
  assert.deepEqual(opened[modeSet]?.params, { sessionId: 'fixture-acp-session-1', modeId: 'plan' }, 'a node that starts in plan mode sets a mode agy offers');
  assert(opened.findLastIndex((message) => message.method === 'session/set_config_option') < modeSet, 'the model and the level come before the mode');
  await f.session.setModel('gemini-4-carbon');
  assert.deepEqual(options().slice(2), [set('model', 'gemini-4-carbon')], 'a level the model does not offer is not applied');
  await f.session.setModel('fixture-model-extra');
  assert.deepEqual(options().slice(3), [set('model', 'fixture-model-extra'), set('thought_level', 'extra')], 'xhigh falls back to an extra level');
});

// spec: antigravity-host/host-opening/refused-option-fails-opening [unit]
test('a session/set_config_option agy refuses fails the opening session', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses a model or a thinking level it does not offer with -32602.
  const f = fixture(t, { worker: { model: 'fixture-model-unknown' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_failed'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_initialization_failed');
  assert.equal(f.messages().some((message) => message.method === 'session/prompt'), false);
});

// A silent agy writes nothing after the message, so no write may be lost. macOS watches a folder
// through FSEvents, which starts after watch() returns and drops a write made meanwhile; a file is
// watched with kqueue, registered at the loop's next poll, so the check after it sees what came first.
async function recorded(f, name) {
  let check; let failed;
  const file = join(f.record, 'messages.jsonl');
  appendFileSync(file, '');
  const changed = watch(file, () => check());
  try {
    await new Promise((resolve, reject) => {
      failed = reject;
      check = () => { try { if (f.messages().some((message) => message.method === name)) resolve(); } catch (error) { reject(error); } };
      check();
      setImmediate(check);
    });
  } finally { changed.close(); }
  return failed;
}

// spec: antigravity-host/host-opening/opening-timeout-names-step [unit]
for (const [silentOn, step, options] of [
  ['initialize', 'initialize', {}], ['session/new', 'session_new', {}],
  ['authenticate', 'authenticate', { settings: { access: 'cloud_project', project: 'fixture-project' } }],
  ['session/set_config_option', 'configure', { worker: { model: 'gemini-4-neon' } }],
]) {
  test(`an agy that never answers ${silentOn} refuses the input as never offered and names the step`, { timeout: 30000 }, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const f = fixture(t, { ...options, env: { ALONDRA_FAKE_AGY_SILENT_ON: silentOn }, config: { openingTimeoutMs: 200 } });
    const refused = assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_timeout'));
    await recorded(f, silentOn);
    t.mock.timers.tick(200);
    await refused;
    await f.session.finished;
    assert.deepEqual(f.events.find(method('alondra/transportFailed')).payload.params, { code: 'native_initialization_timeout', step });
    assert.equal(f.messages().some((message) => message.method === 'session/prompt'), false);
  });
}

/** A Cloud project account without a key, its credentials file `credentials` unless settings name another. */
function cloudProject(t, settings) {
  const folder = mkdtempSync(join(ROOT, 'agy-adc-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const credentials = join(folder, 'service-account.json'); writeFileSync(credentials, '{}', { mode: 0o600 });
  return { access: 'cloud_project', project: 'fixture-project', credentials_file: credentials, ...settings };
}

function signedInWithAgentPlatform(f, location) {
  assert.deepEqual(f.messages().filter((message) => message.method === 'authenticate').map((message) => message.params), [{ methodId: 'agent-platform' }]);
  const values = f.starts()[0].values;
  assert.equal(values.AGY_ADC_AUTH, 'true');
  assert.equal(values.GOOGLE_CLOUD_PROJECT, 'fixture-project');
  assert.equal(values.GOOGLE_CLOUD_LOCATION, location);
}

async function refusedAtSignIn(f) {
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_failed'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_initialization_failed');
  assert.equal(f.messages().some((message) => message.method === 'session/new' || message.method === 'session/prompt'), false);
}

// spec: antigravity-host/host-opening/cloud-project-signs-in-with-project-location-and-credentials [unit]
test('a Cloud project account without a key and with a project, a location and a credentials file signs in with agent-platform: the turn runs', { timeout: 30000 }, async (t) => {
  // assumption: agy accepts `agent-platform` once it finds Application Default Credentials, without opening a browser sign-in.
  const f = fixture(t, { settings: cloudProject(t, { location: 'us-central1' }) });
  await f.session.offer(input(3), 'Sent');
  await f.next(method('alondra/promptEnded'));
  assert.equal(prompts(f.messages()).length, 1);
  signedInWithAgentPlatform(f, 'us-central1');
});

// spec: antigravity-host/host-opening/cloud-project-signs-in-with-project-location-and-credentials [unit]
test('a Cloud project account without a key and with a project and a credentials file, but no location signs in with agent-platform: agy refuses it', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses `agent-platform` with -32602 when `GOOGLE_CLOUD_LOCATION` is missing, as its error text says.
  const f = fixture(t, { settings: cloudProject(t, {}) });
  await refusedAtSignIn(f);
  signedInWithAgentPlatform(f, undefined);
});

// spec: antigravity-host/host-opening/cloud-project-signs-in-with-project-location-and-credentials [unit]
test('a Cloud project account without a key and with a project and a location, but no default credentials found signs in with agent-platform: agy refuses it', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { settings: cloudProject(t, { location: 'us-central1', credentials_file: '/Users/ana/no-such-service-account.json' }) });
  await refusedAtSignIn(f);
  signedInWithAgentPlatform(f, 'us-central1');
});
