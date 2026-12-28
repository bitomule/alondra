import assert from 'node:assert/strict';
import { appendFileSync, chmodSync, existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, watch, writeFileSync, readdirSync, closeSync, openSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { antigravityRefusal } from './antigravity-veto.js';
import { EDIT_NOTICE_HOOK_ARGUMENT } from './edit-notice.js';
import { AntigravitySession, ANTIGRAVITY_CAPABILITIES, ANTIGRAVITY_VERSION, CREDENTIAL_ENVIRONMENT, alondraMcpEnvironment, antigravityEnvironment, parseAgyVersion, agyVersionSupported, readKeyFile, confinedBySandbox, readableInput, loggedRefusal, sessionLogPath } from './antigravity-session.js';
import { InputNotOffered } from './host-session.js';
import { APP_DATA_REFUSAL, INSTALLED_PROGRAM_REFUSAL, SIGNING_KEY_REFUSAL, USER_COMMANDS_REFUSAL, WALK_REFUSAL } from './node-veto.js';
import { vetoCases } from './node-veto-cases.mjs';
import { createHash, randomBytes } from 'node:crypto';
import { createConnection } from 'node:net';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { Channel } from './channel.js';
import { PROTOCOL_VERSION } from './frame.js';
import { ownerProof } from './ownership.js';

const ROOT = process.env.TEST_TMPDIR ?? tmpdir();
const FAKE = resolve('agent-host/fake-agy-acp.mjs');
// The Node binary itself: process.execPath is rules_js's launcher, which needs the test's environment.
const NODE = realpathSync(process.env.JS_BINARY__NODE_BINARY ?? process.execPath);
const SESSION = '00000000-0000-4000-8000-000000000002';
const input = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const KEY = 'fixture-key-0001';
const MCP_COMMAND = '/Users/ana/.alondra/bin/alondra';
const method = (name) => (event) => event.type === 'sdk' && event.payload.method === name;
const notOffered = (code) => (error) => error instanceof InputNotOffered && error.code === code;

function lines(path) {
  try { return readFileSync(path, 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line)); }
  catch (error) { if (error.code === 'ENOENT') return []; throw error; }
}

const SOURCE = readFileSync(resolve('agent-host/antigravity-session.test.mjs'), 'utf8').split('\n');
const namedAssumptions = (text) => [...text.matchAll(/^\s*\/\/ assumption: (.+)$/gm)].map((match) => match[1].trim());
/** The text of the test whose code is at `line`: from its `test(` to the next one. */
function testAt(line) {
  let start = line - 1;
  while (start > 0 && !/^\s*test\(/.test(SOURCE[start])) start -= 1;
  let end = line;
  while (end < SOURCE.length && !/^\s*test\(/.test(SOURCE[end])) end += 1;
  return SOURCE.slice(start, end).join('\n');
}

function fixture(t, { env = {}, settings = {}, worker = {}, config = {}, script, scriptOf, depth = 1 } = {}) {
  // The test that asks for this fixture names, with `// assumption:` comments, the claims the fake
  // makes for it; a helper that asks for it on a test's behalf passes how deep that test is.
  const caller = new Error().stack.split('\n').filter((frame) => frame.includes('antigravity-session.test.mjs'))[depth];
  const named = new Set(namedAssumptions(testAt(Number(/:(\d+):\d+\)?$/.exec(caller)[1]))));
  const home = mkdtempSync(join(ROOT, 'agy-'));
  const record = join(home, 'record'); mkdirSync(record);
  const state = join(home, 'hosts', 'execution'); mkdirSync(state, { recursive: true, mode: 0o700 });
  chmodSync(join(home, 'hosts'), 0o700);
  const events = []; const waiting = []; const sessions = [];
  const base = {
    executable: NODE, cwd: home,
    env: {
      HOME: home, PATH: '/usr/bin:/bin', ALONDRA_HOME: home, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2',
      ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'antigravity', ALONDRA_FAKE_AGY_RECORD: record, ALONDRA_FAKE_AGY_EXPECTED_KEY: KEY,
      ...(script || scriptOf ? { ALONDRA_FAKE_AGY_SCRIPT: JSON.stringify(scriptOf ? scriptOf(realpathSync(home)) : script) } : {}), ...env,
    },
    sessionId: SESSION, stateDirectory: state, accountId: 'default', hostRelease: 'fixture-release',
    worker: { plugins: [], disallowed_tools: [], settings: { antigravity: { access: 'google', instructions: 'Node instructions', mcp_servers: { alondra: { command: MCP_COMMAND, args: ['mcp-node'] } }, ...settings } }, ...worker },
    observe(observation) {
      events.push(observation);
      for (const waiter of waiting.splice(0)) waiter();
      return events.length;
    },
    ...config,
  };
  const start = (overrides = {}) => {
    const session = new AntigravitySession({ ...base, ...overrides }, { argvPrefix: [FAKE] });
    sessions.push(session);
    return session;
  };
  const session = start();
  t.after(async () => {
    try {
      for (const each of sessions) { each.close(); await each.finished; }
      const made = new Set(lines(join(record, 'assumptions.jsonl')));
      assert.deepEqual([...named].sort(), [...made].sort(), 'the test names exactly the assumptions the fake made for it');
    } finally { rmSync(home, { recursive: true, force: true }); }
  });
  const next = async (predicate, from = 0) => {
    for (;;) {
      const found = events.slice(from).find(predicate);
      if (found) return found;
      await new Promise((resolve) => waiting.push(resolve));
    }
  };
  return {
    session, start, home, state, record, base, events, next,
    messages: () => lines(join(record, 'messages.jsonl')),
    starts: () => lines(join(record, 'starts.jsonl')),
  };
}
const request = (event, events) => ({ request_id: event.request_id, epoch: events.indexOf(event) + 1, kind: event.kind, tool_use_id: event.tool_use_id, asked: JSON.parse(JSON.stringify(event.payload)) });
const responseTo = (messages, id) => messages.find((message) => message.id === id && message.method === undefined);
const prompts = (messages) => messages.filter((message) => message.method === 'session/prompt');

// spec: antigravity/host-opening/announces-itself [unit]
// spec: antigravity/host-opening/minimum-version [unit]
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

// spec: antigravity/nodes/turn-through-host-and-agy [unit]
test('a node on the default Google account starts agy acp once and runs its turn on it', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { worker: { effort: 'high' } });
  await f.session.offer(input(3), 'Write the release notes through Antigravity');
  await f.next(method('alondra/promptEnded'));
  const [start, ...later] = f.starts();
  assert.deepEqual(later, []);
  assert.deepEqual(start.argv, ['acp', '--sandbox']);
  assert.equal(start.values.AGY_CLI_DISABLE_AUTO_UPDATE, '1');
  assert.equal(start.values.GEMINI_HOME, undefined);
  const messages = f.messages();
  assert.equal(messages.some((message) => message.method === 'authenticate'), false);
  const created = messages.filter((message) => message.method === 'session/new');
  assert.equal(created.length, 1);
  assert.equal(created[0].params.mcpServers[0].name, 'alondra');
  assert.deepEqual(created[0].params._meta, { antigravity: { systemPrompt: { append: 'Node instructions' } } });
  assert.deepEqual(prompts(messages)[0].params.prompt, [{ type: 'text', text: 'Write the release notes through Antigravity' }]);
  assert.deepEqual(messages.filter((message) => message.method === 'session/set_config_option').map((message) => [message.params.configId, message.params.value]), [['thought_level', 'high']]);
  const said = f.events.filter(method('session/update')).map((event) => event.payload.params.update).filter((update) => update.sessionUpdate === 'agent_message_chunk');
  assert.deepEqual(said.map((update) => update.content.text), ['Hello from Antigravity']);
});

// spec: antigravity/nodes/dead-agy-resumes-the-session [unit]
test('a session whose agy was killed mid-turn is resumed by the next host, which runs the next turn', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { script: [[{ message: 'Working' }, { hold: {} }]] });
  await f.session.offer(input(3), 'Start');
  await f.next(method('session/update'));
  process.kill(f.starts()[0].pid, 'SIGKILL');
  await f.session.finished;
  assert.equal(f.session.failure, 'native_process_exited');
  const from = f.events.length;
  const next = f.start({ resume: true, processGeneration: 'second-host', env: { ...f.base.env, ALONDRA_FAKE_AGY_SCRIPT: '[]' } });
  await next.offer(input(4), 'Go on');
  assert.equal((await f.next(method('alondra/sessionReady'), from)).payload.params.resumed, true);
  await f.next(method('alondra/promptEnded'), from);
  const messages = f.messages();
  assert.deepEqual(messages.filter((message) => message.method === 'session/resume').map((message) => message.params.sessionId), ['fixture-acp-session-1']);
  assert.equal(messages.filter((message) => message.method === 'session/new').length, 1);
});

// spec: antigravity/host-opening/starts-agy-acp-and-initializes [unit]
// spec: antigravity/host-opening/session-ready-says-what-opened [unit]
// spec: antigravity/host-opening/no-mcp-controls [unit]
// spec: antigravity/sessions/prompt-turn-sequence [unit]
// spec: antigravity/sessions/session-stored-privately [unit]
// spec: antigravity/sessions/close-is-orderly [unit]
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

// spec: antigravity/token-spend/each-turn-adds [unit]
test('the tokens agy says a prompt spent go with the end of its turn, with the model it ran on', { timeout: 30000 }, async (t) => {
  // assumption: agy answers a prompt with the tokens it spent in `usage`, as `inputTokens`, `outputTokens`, `cachedReadTokens` and `totalTokens`.
  const usage = { inputTokens: 2184, outputTokens: 75, cachedReadTokens: 15278, totalTokens: 17537 };
  const f = fixture(t, { script: [[{ usage }, { end: 'end_turn' }]], worker: {} });
  await f.session.offer(input(3), 'Fix the parser');
  const ended = await f.next(method('alondra/promptEnded'));
  assert.deepEqual(ended.payload.params.usage, usage);
  assert.equal(ended.payload.params.model, 'gemini-4-carbon');
  f.session.close(); await f.session.finished;
});
// spec: antigravity/host-opening/versions-read-from-initialize [unit]
// spec: antigravity/host-opening/refused-version-sends-nothing-else [unit]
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

const AGENTS = JSON.parse(readFileSync(resolve('crates/core/fixtures/antigravity-agents.json'), 'utf8')).agents;
const AGENT_RESULTS = { too_old: 'native_version_unsupported', other_agent: 'native_incompatible' };
// spec: antigravity/account-check/the-check-and-the-host-accept-the-same-agy [unit]
for (const agent of AGENTS) {
  test(`the host ${agent.result === 'accepted' ? 'accepts' : 'refuses'} agy ${agent.version} named "${agent.name}", as the account check does`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { env: { ALONDRA_FAKE_AGY_VERSION: agent.version, ALONDRA_FAKE_AGY_AGENT_NAME: agent.name } });
    if (agent.result === 'accepted') {
      await f.session.offer(input(3), 'Go');
      assert.equal((await f.next(method('alondra/sessionReady'))).payload.params.agyVersion, agent.reads_as);
      return;
    }
    await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered(AGENT_RESULTS[agent.result]));
    await f.session.finished;
    assert.equal(f.messages().some((message) => message.method !== 'initialize'), false);
  });
}

// spec: antigravity/host-opening/another-agent-is-incompatible [unit]
for (const [name, env] of [['another agent', { ALONDRA_FAKE_AGY_AGENT_NAME: 'Other Agent' }], ['another protocol', { ALONDRA_FAKE_AGY_PROTOCOL: '2' }], ['no session resume', { ALONDRA_FAKE_AGY_NO_RESUME: '1' }]]) {
  test(`an agy with ${name} is refused as incompatible`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { env });
    await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_incompatible'));
    await f.session.finished;
    assert.equal(f.session.failure, 'native_incompatible');
    assert.equal(f.messages().some((message) => message.method !== 'initialize'), false);
  });
}

// spec: antigravity/host-opening/signed-out-account-blocks [unit]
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

// spec: antigravity/sessions/signed-out-resume-refused [unit]
test('a stored session of a signed-out account is refused, not replaced', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses to resume a session of an account that is not signed in with -32000, as it refuses `session/new`.
  const f = fixture(t);
  await f.next(method('alondra/sessionReady'));
  f.session.close(); await f.session.finished;
  const from = f.events.length;
  const later = f.start({ resume: true, processGeneration: 'second-host', env: { ...f.base.env, ALONDRA_FAKE_AGY_AUTH: 'signed_out' } });
  await assert.rejects(later.offer(input(4), 'Never sent'), notOffered('authentication_required'));
  await later.finished;
  assert(f.events.slice(from).some(method('alondra/accountBlocked')));
  const messages = f.messages();
  assert.equal(messages.filter((message) => message.method === 'session/resume').length, 1);
  assert.equal(messages.filter((message) => message.method === 'session/new').length, 1);
});

// spec: antigravity/sessions/later-host-resumes [unit]
test('a later host resumes the stored session silently, without instructions or handoff', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { worker: { handoff_context: 'Handoff for a session that could not resume' } });
  await f.session.offer(input(3), 'Start');
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(f.messages().find((message) => message.method === 'session/new').params._meta, { antigravity: { systemPrompt: { append: 'Node instructions' } } }, 'agy offers appending, and the first session takes the instructions that way');
  f.session.close(); await f.session.finished;
  const from = f.events.length;
  const later = f.start({ resume: true, processGeneration: 'second-host' });
  await later.offer(input(4), 'Go on');
  const ready = await f.next(method('alondra/sessionReady'), from);
  assert.equal(ready.payload.params.resumed, true);
  assert.equal(ready.payload.params.processGeneration, 'second-host');
  await f.next(method('alondra/promptEnded'), from);
  const messages = f.messages();
  const resumed = messages.filter((message) => message.method === 'session/resume');
  assert.equal(resumed.length, 1);
  assert.deepEqual(resumed[0].params.sessionId, 'fixture-acp-session-1');
  assert.equal(resumed[0].params.cwd, f.home);
  assert.equal(resumed[0].params.mcpServers[0].name, 'alondra');
  assert.equal(resumed[0].params._meta, undefined);
  assert.equal(messages.filter((message) => message.method === 'session/new').length, 1);
  assert.equal(messages.some((message) => message.method === 'session/load'), false);
  assert.deepEqual(prompts(messages).at(-1).params.prompt, [{ type: 'text', text: 'Go on' }]);
});

// spec: antigravity/sessions/not-resumed-elsewhere [unit]
for (const [name, change] of [
  ['another account', { accountId: 'work', settings: { account_folder: '/Users/ana/.alondra/provider-accounts/antigravity/work' } }],
  ['another access', { settings: { access: 'enterprise' } }],
  ['a session agy no longer holds', { env: { ALONDRA_FAKE_AGY_RESUME: 'unknown' } }],
]) {
  test(`a stored session is not resumed for ${name}: a new one starts with the handoff`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { worker: { handoff_context: 'Context of the conversation so far' } });
    await f.session.offer(input(3), 'Start');
    await f.next(method('alondra/promptEnded'));
    f.session.close(); await f.session.finished;
    const from = f.events.length;
    const settings = { ...f.base.worker.settings.antigravity, ...change.settings };
    const later = f.start({ resume: true, processGeneration: 'second-host', ...(change.accountId ? { accountId: change.accountId } : {}), env: { ...f.base.env, ...change.env }, worker: { ...f.base.worker, settings: { antigravity: settings } } });
    await later.offer(input(4), 'Go on');
    const ready = await f.next(method('alondra/sessionReady'), from);
    assert.equal(ready.payload.params.resumed, false);
    await f.next(method('alondra/promptEnded'), from);
    const messages = f.messages();
    assert.equal(messages.filter((message) => message.method === 'session/resume').length, change.env ? 1 : 0);
    const opened = messages.filter((message) => message.method === 'session/new');
    assert.equal(opened.length, 2);
    assert.deepEqual(opened[1].params._meta, { antigravity: { systemPrompt: { append: 'Node instructions' } } });
    assert.deepEqual(prompts(messages).at(-1).params.prompt, [{ type: 'text', text: 'Context of the conversation so far\n\nGo on' }]);
    const mapping = JSON.parse(readFileSync(join(f.home, 'hosts', 'native-sessions', SESSION), 'utf8'));
    assert.equal(mapping.account, change.accountId ?? 'default');
    assert.equal(mapping.access, settings.access);
  });
}

// spec: antigravity/permissions/long-session-keeps-answering [unit]
test('a session answers far more requests than it keeps, and a request agy sends again gets the answer already given', { timeout: 30000 }, async (t) => {
  // assumption: agy asks again for a permission with the same id and question, and takes the answer it gets.
  // The first turn alone asks more than the host keeps; its last request comes again after more than that many answers.
  const turn = (count, repeated) => [...Array.from({ length: count }, (_, n) => ({ permission: { command: `step ${n}`, ...(repeated.includes(n) ? { repeat: true } : {}) } })), { end: 'end_turn' }];
  const f = fixture(t, { script: [turn(300, [0, 299]), turn(100, [0])] });
  const ended = f.session.finished.then(() => undefined);
  await f.session.offer(input(3), 'First');
  f.session.offer(input(4), 'Second');
  let from = 0;
  const denied = new Set([1, 300, 301]);
  for (let n = 1; n <= 400; n += 1) {
    const asked = await Promise.race([f.next((event) => event.type === 'decision_requested', from), ended]);
    assert.ok(asked, `request ${n} reached a card before the session ended (${f.session.failure})`);
    from = f.events.indexOf(asked) + 1;
    assert.equal(asked.request_id, `string:${n}`);
    const decision = denied.has(n) ? { behavior: 'deny', message: 'No' } : { behavior: 'allow', updated_input: { optionId: 'allow' } };
    assert.equal(f.session.respond(request(asked, f.events), decision), true);
  }
  const second = await Promise.race([f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4)), ended]);
  assert.ok(second, `the second turn ended before the session (${f.session.failure})`);
  assert.equal(f.session.failure, undefined);
  assert.equal(f.events.filter((event) => event.type === 'decision_requested').length, 400, 'a request sent again is not asked again');
  const answers = (id) => f.messages().filter((message) => message.id === id && message.method === undefined).map((message) => message.result.outcome.optionId);
  assert.deepEqual(answers('1'), ['deny', 'deny']);
  assert.deepEqual(answers('300'), ['deny', 'deny']);
  assert.deepEqual(answers('301'), ['deny', 'deny']);
});

// spec: antigravity/sessions/kept-once-instructions-sent [unit]
test('a new session is kept only once the prompt carrying its instructions is sent, and a resume without one takes the handoff', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_AGY_SYSTEM_PROMPT: '0' }, worker: { handoff_context: 'Context of the conversation so far' } });
  await f.next(method('alondra/sessionReady'));
  f.session.close(); await f.session.finished;
  const mapping = join(f.home, 'hosts', 'native-sessions', SESSION);
  assert.equal(existsSync(mapping), false, 'a session that never got its instructions is not resumed');
  const from = f.events.length;
  const later = f.start({ resume: true, processGeneration: 'second-host', env: { ...f.base.env, ALONDRA_FAKE_AGY_SESSION_ID: 'fixture-acp-session-2' } });
  await later.offer(input(4), 'Go on');
  assert.equal((await f.next(method('alondra/sessionReady'), from)).payload.params.resumed, false);
  await f.next(method('alondra/promptEnded'), from);
  const messages = f.messages();
  assert.equal(messages.some((message) => message.method === 'session/resume'), false);
  assert.deepEqual(prompts(messages).at(-1).params.prompt, [{ type: 'text', text: 'Node instructions\n\nContext of the conversation so far\n\nGo on' }]);
  assert.equal(JSON.parse(readFileSync(mapping, 'utf8')).acpSessionId, 'fixture-acp-session-2');
});

// spec: antigravity/sessions/one-prompt-at-a-time [unit]
// spec: antigravity/permissions/request-becomes-a-permission [unit]
// spec: antigravity/permissions/allow-selects-allow-once [unit]
// spec: antigravity/permissions/never-an-always-option [unit]
// spec: antigravity/permissions/stale-or-repeated-answer-refused [unit]
test('an input offered during a turn is sent only after agy answers the prompt', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const always = [{ optionId: 'always', name: 'Always allow', kind: 'allow_always' }, { optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
  const f = fixture(t, { script: [[{ permission: { command: 'make test', bypass: true, summary: 'Run the tests', options: always } }, { message: 'Done' }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'First');
  const asked = await f.next((event) => event.type === 'decision_requested');
  f.session.offer(input(4), 'Second');
  assert.equal(asked.kind, 'permission');
  assert.equal(asked.tool_use_id, 'call_1');
  assert.equal(asked.request_id, 'string:1');
  assert.deepEqual(asked.payload.input.options, always);
  assert.equal(asked.payload.input.toolCall.name, 'run_command');
  assert.equal(asked.payload.tool, 'run_command', 'a decision names agy\'s own tool, not its title');
  assert.equal(asked.payload.input.command, 'make test');
  assert.equal(asked.payload.input.description, 'Run the tests');
  assert.equal(asked.payload.cwd, f.home);
  assert.deepEqual(asked.payload.input.toolCall, asked.payload.native.toolCall, 'agy\'s tool call is kept as it was sent');
  assert.equal(asked.payload.provider, 'antigravity');
  assert.equal(asked.payload.method, 'session/request_permission');
  assert.equal(asked.payload.native.sessionId, 'fixture-acp-session-1');
  const card = request(asked, f.events);
  assert.equal(f.session.respond(card, { behavior: 'allow', updated_input: { optionId: 'always' } }), false, 'Alondra never chooses an always option');
  assert.equal(f.session.respond({ ...card, epoch: card.epoch + 1 }, { behavior: 'allow', updated_input: { optionId: 'allow' } }), false);
  assert.equal(f.session.respond({ ...card, epoch: card.epoch - 1 }, { behavior: 'allow', updated_input: { optionId: 'allow' } }), false, 'an answer from an older card is refused');
  assert.equal(f.session.respond(card, { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  assert.equal(f.session.respond(card, { behavior: 'allow', updated_input: { optionId: 'allow' } }), false);
  const settled = await f.next((event) => event.type === 'decision_settled');
  assert.deepEqual(settled, { type: 'decision_settled', request_id: asked.request_id, epoch: card.epoch, outcome: 'answered' });
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  const messages = f.messages();
  const answer = messages.findIndex((message) => message.id === '1' && message.result);
  assert.deepEqual(messages[answer].result, { outcome: { outcome: 'selected', optionId: 'allow' } });
  const [first, second] = prompts(messages).map((message) => messages.indexOf(message));
  assert(first < answer && answer < second, 'the second prompt follows the end of the first turn');
  assert.equal(existsSync(join(f.record, 'overlap.jsonl')), false);
  const sent = f.events.filter(method('alondra/promptSent')).map((event) => event.payload.params.inputId);
  assert.deepEqual(sent, [input(3), input(4)]);
  const firstEnded = f.events.findIndex(method('alondra/promptEnded'));
  assert(firstEnded < f.events.findIndex((event) => method('alondra/promptSent')(event) && event.payload.params.inputId === input(4)));
});

// spec: antigravity/permissions/deny-selects-reject-once [unit]
// spec: antigravity/permissions/request-without-allow-or-reject-is-a-question [unit]
test('a denied permission answers its reject_once option, and a question without either is asked as one', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const question = [{ optionId: 'option-a', name: 'Use the new parser', kind: 'other' }, { optionId: 'option-b', name: 'Keep the old parser', kind: 'other' }];
  const f = fixture(t, { script: [[{ permission: {} }, { end: 'end_turn' }], [{ permission: { options: question } }, { end: 'end_turn' }], [{ permission: { options: question } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'First');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'deny', message: 'Not now' }), true);
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(responseTo(f.messages(), '1').result, { outcome: { outcome: 'selected', optionId: 'deny' } });

  f.session.offer(input(4), 'Second');
  const chosen = await f.next((event) => event.type === 'decision_requested' && event !== asked);
  assert.equal(chosen.kind, 'question');
  assert.deepEqual(chosen.payload.input.questions, [{ question: 'make test', options: [{ label: 'Use the new parser' }, { label: 'Keep the old parser' }] }], 'asked as the cards ask a question');
  assert.equal(f.session.respond(request(chosen, f.events), { behavior: 'allow', updated_input: { optionId: 'option-c' } }), false);
  assert.equal(f.session.respond(request(chosen, f.events), { behavior: 'allow', updated_input: { optionId: 'option-b' } }), true);
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  assert.deepEqual(responseTo(f.messages(), '2').result, { outcome: { outcome: 'selected', optionId: 'option-b' } });

  f.session.offer(input(5), 'Third');
  const declined = await f.next((event) => event.type === 'decision_requested' && event !== asked && event !== chosen);
  assert.equal(f.session.respond(request(declined, f.events), { behavior: 'deny', message: 'Neither' }), true);
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(5));
  assert.deepEqual(responseTo(f.messages(), '3').result, { outcome: { outcome: 'cancelled' } });
});

const vetoed = (events) => events.filter((event) => event.type === 'sdk' && event.kind === 'diagnostic' && event.payload.source === 'node_veto').map((event) => event.payload.reason);

// spec: antigravity/permissions/veto-refuses-a-command [unit]
// spec: antigravity/permissions/veto-refuses-a-path [unit]
test('what a node may never do is refused with agy\'s reject once option before anyone is asked', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a call that reads or edits a file with its path under `Path` for `read_file` and `edit_file`, `AbsolutePath` for the retired `view_file` and `TargetFile` for the retired `write_to_file`.
  const f = fixture(t, { script: [[
    { permission: { command: 'alondra answer t-1 yes' } },
    { permission: { file: { name: 'view_file', key: 'AbsolutePath', path: '/Users/ana/Library/Containers/com.example/data' } } },
    { permission: { file: { name: 'write_to_file', key: 'TargetFile', path: '/Users/ana/.alondra/tui-key.pem' } } },
    { permission: { file: { name: 'read_file', key: 'Path', path: '/Users/ana/Library/Group Containers/group.example/a' } } },
    { message: 'Done' }, { end: 'end_turn' },
  ]] });
  await f.session.offer(input(3), 'Try them');
  const ended = await f.next(method('alondra/promptEnded'));
  assert.equal(ended.payload.params.stopReason, 'end_turn');
  for (const id of ['1', '2', '3', '4']) assert.deepEqual(responseTo(f.messages(), id).result, { outcome: { outcome: 'selected', optionId: 'deny' } }, id);
  assert.equal(f.events.some((event) => event.type === 'decision_requested'), false, 'no decision reaches the user');
  assert.deepEqual(vetoed(f.events), [USER_COMMANDS_REFUSAL, APP_DATA_REFUSAL, SIGNING_KEY_REFUSAL, APP_DATA_REFUSAL]);
});

// spec: node-veto/hook/an-agent-of-any-host-that-runs-the-installed-program-writes-nothing [unit]
test('an Antigravity node that runs the installed program writes nothing', { timeout: 30000 }, async (t) => {
  const programs = mkdtempSync(join(ROOT, 'agy-programs-'));
  t.after(() => rmSync(programs, { recursive: true, force: true }));
  for (const program of ['alondra', 'other']) writeFileSync(join(programs, program), join(programs, `${program}-ran`));
  const runs = (command) => ({ permission: { command, runs: true } });
  const f = fixture(t, { env: { PATH: `${programs}:/usr/bin:/bin` }, script: [[runs('alondra spec run'), runs('other spec run'), { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Run the pending tests');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.payload.input.command, 'other spec run', 'the installed program is refused before anyone is asked');
  f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } });
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(vetoed(f.events), [INSTALLED_PROGRAM_REFUSAL]);
  assert.equal(existsSync(join(programs, 'alondra-ran')), false, 'the installed program did not run');
  assert.equal(existsSync(join(programs, 'other-ran')), true, 'a program that is not refused runs');
});

// spec: antigravity/permissions/veto-cancels-without-reject [unit]
// spec: antigravity/permissions/veto-in-plan-mode [unit]
test('a refused call without a reject once option is cancelled, and plan mode refuses the same calls', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const allowOnly = [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }];
  const f = fixture(t, { script: [
    [{ permission: { command: 'find ~ -name x', options: allowOnly } }, { end: 'end_turn' }],
    [{ permission: { command: 'alondra send orchestrator hola' } }, { permission: { command: 'make test' } }, { end: 'end_turn' }],
  ] });
  await f.session.offer(input(3), 'Search everything');
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(responseTo(f.messages(), '1').result, { outcome: { outcome: 'cancelled' } });

  await f.session.setPermissionMode('plan');
  f.session.offer(input(4), 'Plan it');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.deepEqual(responseTo(f.messages(), '2').result, { outcome: { outcome: 'selected', optionId: 'deny' } });
  assert.equal(asked.payload.input.command, 'make test', 'an ordinary call is still asked');
  f.session.respond(request(asked, f.events), { behavior: 'deny', message: 'No' });
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  assert.equal(f.events.filter((event) => event.type === 'decision_requested').length, 1);
  assert.deepEqual(vetoed(f.events), [WALK_REFUSAL, USER_COMMANDS_REFUSAL]);
});

/**
 * Each shared case as the calls agy asks permission for: `read_file`, `write_file` and `edit_file`
 * with their `Path` (https://antigravity.google/docs/hooks/), and the retired `view_file` and
 * `write_to_file` with `AbsolutePath` and `TargetFile`. Searches and the self-wake tools have no agy call here.
 */
function agyCalls({ tool, input }) {
  if (tool === 'Bash' || tool === 'Monitor') return [{ name: 'run_command', rawInput: { CommandLine: input.command } }];
  if (tool === 'run_command') {
    return [input, JSON.stringify(input)].map((given) => ({ name: 'call_mcp_tool', args: { ServerName: 'alondra', ToolName: 'run_command', Arguments: given } }));
  }
  if (typeof input.file_path !== 'string') return [];
  return [
    ...['read_file', 'write_file', 'edit_file'].map((name) => ({ name, rawInput: { Path: input.file_path } })),
    { name: 'view_file', rawInput: { AbsolutePath: input.file_path } },
    { name: 'write_to_file', rawInput: { TargetFile: input.file_path } },
  ];
}

const agyVetoCases = vetoCases
  .flatMap((entry) => agyCalls(entry).map((call) => ({ call, refusal: entry.refusal })));

// spec: antigravity/permissions/veto-same-answers [unit]
test('every shared case, as agy asks it, gets the answer the list gives', () => {
  assert(agyVetoCases.length > 50);
  for (const entry of agyVetoCases) assert.equal(antigravityRefusal(entry.call, '/Users/ana/Projects/app') ?? null, entry.refusal, JSON.stringify(entry));
});

// spec: antigravity/permissions/oversized-request-is-refused [unit]
test('a permission request too large to keep is answered by the host, reported, and the session goes on', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const LIMIT = 458_752;
  // A request grows by one byte per byte of its command, once for each place the card keeps it.
  const probe = 'probe-command-0001';
  const plain = [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
  const sample = fixture(t, { script: [[{ permission: { command: probe, options: plain } }, { end: 'end_turn' }]] });
  await sample.session.offer(input(3), 'Run it');
  const sampled = await sample.next((event) => event.type === 'decision_requested');
  const json = JSON.stringify(sampled.payload);
  const copies = json.split(probe).length - 1;
  assert.ok(copies > 0, 'the card keeps the command');
  assert.equal(sample.session.respond(request(sampled, sample.events), { behavior: 'deny', message: 'No' }), true);
  await sample.next(method('alondra/promptEnded'));
  const fits = probe.length + Math.floor((LIMIT - Buffer.byteLength(json)) / copies);
  const command = (length) => 'x'.repeat(length);
  const allowOnly = [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }];
  const f = fixture(t, { script: [[{ permission: { command: command(fits + 1), options: plain } }, { permission: { command: command(fits + 1000), options: allowOnly } }, { permission: { command: command(fits), options: plain } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Run it');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.request_id, 'string:3', 'only the request that fits reaches a card');
  const kept = Buffer.byteLength(JSON.stringify(asked.payload));
  assert.ok(kept <= LIMIT && kept > LIMIT - copies, `the request that reaches a card is just under the limit (${kept} bytes)`);
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  assert.equal((await f.next(method('alondra/promptEnded'))).payload.params.stopReason, 'end_turn');
  assert.equal(f.session.failure, undefined);
  const messages = f.messages();
  assert.deepEqual(responseTo(messages, '1').result, { outcome: { outcome: 'selected', optionId: 'deny' } });
  assert.deepEqual(responseTo(messages, '2').result, { outcome: { outcome: 'cancelled' } });
  const reported = f.events.filter((event) => event.type === 'sdk' && event.failures?.some((failure) => failure.code === 'decision_too_large'));
  assert.deepEqual(reported.map((event) => event.payload.request_id), ['string:1', 'string:2']);
  assert.ok(reported[0].payload.bytes > LIMIT && reported[0].payload.bytes <= LIMIT + copies, `a request just over the limit is refused (${reported[0].payload.bytes} bytes)`);
  for (const event of reported) {
    assert.equal(event.payload.reason, 'size');
    assert.ok(event.payload.bytes > LIMIT);
    assert.equal(JSON.stringify(event).includes(command(1000)), false, 'the report keeps none of the request');
  }
});

// spec: antigravity/permissions/own-answers-are-not-counted [unit]
test('answers the host gives by itself never use up the decisions a session can keep', { timeout: 30000 }, async (t) => {
  const tool = { permission: { mcp: { server: 'alondra', tool: 'present_result' } } };
  const f = fixture(t, { script: [[...Array.from({ length: 300 }, () => tool), { permission: { command: 'gh pr create --fill', bypass: true } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Report often');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.request_id, 'string:301');
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  assert.equal((await f.next(method('alondra/promptEnded'))).payload.params.stopReason, 'end_turn');
});

// spec: antigravity/sessions/interrupt-cancels-the-turn [unit]
// spec: antigravity/permissions/interrupt-cancels-pending-request [unit]
// spec: antigravity/nodes/interrupt-cancels-the-prompt [unit]
test('interrupting cancels the turn and its pending permission, and agy ends the prompt cancelled', { timeout: 30000 }, async (t) => {
  // assumption: agy reports its usage with `usage_update` before it answers a prompt that does not end with `end_turn`.
  // assumption: agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`.
  const f = fixture(t, { script: [[{ permission: {} }, { end: 'end_turn' }], [{ message: 'Working' }, { hold: {} }]] });
  await f.session.offer(input(3), 'First');
  const asked = await f.next((event) => event.type === 'decision_requested');
  await f.session.interruptTurn();
  const settled = await f.next((event) => event.type === 'decision_settled');
  assert.equal(settled.outcome, 'cancelled');
  assert.equal(settled.request_id, asked.request_id);
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } }), false);
  const ended = await f.next(method('alondra/promptEnded'));
  assert.equal(ended.payload.params.stopReason, 'cancelled');
  const messages = f.messages();
  assert.equal(messages.filter((message) => message.method === 'session/cancel').length, 1, 'agy is told to cancel once');
  const cancel = messages.findIndex((message) => message.method === 'session/cancel');
  assert.deepEqual(messages[cancel].params, { sessionId: 'fixture-acp-session-1' });
  assert.equal(messages[cancel].id, undefined, 'session/cancel is a notification');
  assert.deepEqual(responseTo(messages, '1').result, { outcome: { outcome: 'cancelled' } });

  f.session.offer(input(4), 'Second');
  await f.next((event) => method('session/update')(event) && event.payload.params.update.sessionUpdate === 'agent_message_chunk');
  await f.session.interrupt();
  const second = await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  assert.equal(second.payload.params.stopReason, 'cancelled');
  assert.equal(f.session.failure, undefined);
  // Each turn ends once, when agy answers its prompt: agy reports its usage just before that answer.
  for (const id of [input(3), input(4)]) {
    const ends = f.events.flatMap((event, at) => method('alondra/promptEnded')(event) && event.payload.params.inputId === id ? [at] : []);
    assert.equal(ends.length, 1, 'one end per turn');
    const turn = f.events[ends[0]].payload.params.turnId;
    const usage = f.events.findIndex((event) => method('session/update')(event) && event.native?.turn_id === turn && event.payload.params.update.sessionUpdate === 'usage_update');
    assert(usage >= 0 && usage < ends[0], 'the turn ends on agy\'s answer, after what agy sent before it');
  }
});

// spec: antigravity/sessions/force-stop-kills-agy [unit]
test('when agy does not honour a cancel, force stop kills it after it ignores SIGTERM', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { script: [[{ ignoreTerm: true }, { message: 'Busy' }, { hold: { ignoreCancel: true } }]] });
  await f.session.offer(input(3), 'Start something long');
  const temporary = f.starts()[0].values.TMPDIR;
  assert(existsSync(temporary));
  await f.next(method('session/update'));
  await f.session.interruptTurn();
  await f.session.forceStop();
  const exited = f.events.find((event) => event.type === 'process_exited');
  assert.equal(exited.signal, 'SIGKILL', 'agy ignoring SIGTERM is killed after a second');
  assert.equal(f.events.some(method('alondra/promptEnded')), false);
  assert.equal(f.events.some(method('alondra/transportFailed')), false, 'a stop the owner asked for is not a transport failure');
  const messages = f.messages();
  assert(messages.some((message) => message.method === 'session/cancel'));
  assert(messages.some((message) => message.method === 'session/close'));
  assert.equal(existsSync(temporary), false, 'the host removes its TMPDIR when the session ends');
});

/** The host as the daemon starts it: its own process group, the bootstrap on its stdin, and agy replaced by the fake. */
const GROUP_HOST = `
import { fileURLToPath } from 'node:url';
const { loadBootstrap } = await import(process.env.BOOTSTRAP_MODULE);
const { antigravityHost, ANTIGRAVITY_VERSION } = await import(process.env.SESSION_MODULE);
const host = antigravityHost(loadBootstrap(fileURLToPath(import.meta.url), ANTIGRAVITY_VERSION), { argvPrefix: [process.env.FAKE_AGY] });
await host.listen();
process.stdout.write('Alondra host: socket listening\\n');
`;

const gone = (pid) => { try { process.kill(pid, 0); return false; } catch (error) { if (error.code === 'ESRCH') return true; throw error; } };

async function until(done, what) {
  const deadline = Date.now() + 20000;
  while (!done()) {
    assert(Date.now() < deadline, what);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

// spec: antigravity/sessions/force-stop-ends-agys-group [unit]
// spec: antigravity/nodes/force-stop-ends-host-and-agy [unit]
test('a force stop sent to the host ends agy and a process it started that ignores SIGTERM', { timeout: 60000 }, async (t) => {
  // assumption: a process agy starts stays in agy's process group.
  const named = namedAssumptions(testAt(Number(/:(\d+):\d+\)?$/.exec(new Error().stack.split('\n')[1])[1])));
  const temporary = realpathSync(tmpdir());
  const root = mkdtempSync(join(temporary.length <= 32 ? temporary : realpathSync('/tmp'), 'agyg-'));
  chmodSync(root, 0o700);
  const record = join(root, 'record'); mkdirSync(record);
  const artifact = join(root, 'host.mjs');
  writeFileSync(artifact, GROUP_HOST);
  const hash = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
  const fence = { profile_id: 'default', account_id: 'default', data_epoch: 'epoch-test', host_id: 'host-test' };
  const execution = { task_id: 'task-test', agent_id: 'agent-test', conversation_id: 'conversation-test', process_instance_id: 'process-test', generation: 7 };
  const config = {
    state_dir: root, ownership_path: join(root, 'host.lock'), socket_path: join(root, 's'),
    host_instance_id: 'group-fixture', control_secret: randomBytes(32).toString('hex'), fence, execution,
    manifest: { mode: 'node_bundle', artifact_path: artifact, host_release: 'fixture-release', host_sha256: hash(artifact), executable_sha256: hash(NODE), sdk_version: ANTIGRAVITY_VERSION },
    native: {
      session_id: SESSION, executable: NODE, cwd: root,
      env: {
        HOME: root, PATH: '/usr/bin:/bin', ALONDRA_HOME: root, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2',
        ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'antigravity', ALONDRA_FAKE_AGY_RECORD: record,
        ALONDRA_FAKE_AGY_SCRIPT: JSON.stringify([[{ child: {} }, { message: 'Working on it' }, { hold: { ignoreCancel: true } }]]),
      },
    },
    worker: { plugins: [], disallowed_tools: [], settings: { antigravity: { access: 'google', instructions: 'Node instructions', mcp_servers: { alondra: { command: MCP_COMMAND, args: ['mcp-node'] } } } } },
  };
  writeFileSync(config.ownership_path, JSON.stringify(config), { mode: 0o600 });
  const descriptor = openSync(config.ownership_path, 'r');
  // The host leads a group of its own, as the daemon starts it: the force stop must end that group, never this test's.
  const host = spawn(NODE, [artifact], {
    cwd: root, detached: true, stdio: [descriptor, 'pipe', 'pipe'],
    env: { PATH: '/usr/bin:/bin', BOOTSTRAP_MODULE: pathToFileURL(resolve('agent-host/bootstrap.js')).href, SESSION_MODULE: pathToFileURL(resolve('agent-host/antigravity-session.js')).href, FAKE_AGY: FAKE },
  });
  closeSync(descriptor);
  const exited = new Promise((resolve) => host.once('exit', (code, signal) => resolve({ code, signal })));
  let stderr = ''; host.stderr.on('data', (bytes) => { stderr = (stderr + bytes).slice(-16384); });
  let socket;
  t.after(async () => {
    socket?.destroy();
    try { process.kill(-host.pid, 'SIGKILL'); } catch (error) { if (error.code !== 'ESRCH') throw error; }
    await exited;
    rmSync(root, { recursive: true, force: true });
  });
  const listening = createInterface({ input: host.stdout });
  const [hint] = await Promise.race([once(listening, 'line'), exited.then((value) => { throw new Error(`the host ended before it listened: ${JSON.stringify(value)} ${stderr}`); })]);
  assert.equal(hint, 'Alondra host: socket listening'); listening.close();
  socket = createConnection(config.socket_path);
  const frames = []; const waits = [];
  const channel = new Channel(socket, (frame) => {
    frames.push(frame);
    for (let index = waits.length - 1; index >= 0; index--) if (waits[index].predicate(frame)) waits.splice(index, 1)[0].resolve(frame);
  }, () => {});
  const next = (predicate) => frames.find(predicate) ? Promise.resolve(frames.find(predicate)) : new Promise((resolve) => waits.push({ predicate, resolve }));
  const send = (body) => channel.write({ protocol_version: PROTOCOL_VERSION, body });
  const challenge = (await next((frame) => frame.body.type === 'challenge')).body;
  const attach = { type: 'attach', fence, execution, host_instance_id: config.host_instance_id, nonce: challenge.nonce, owner_generation: 1, host_release: config.manifest.host_release, host_sha256: config.manifest.host_sha256, executable_sha256: config.manifest.executable_sha256, sdk_version: ANTIGRAVITY_VERSION };
  attach.proof = ownerProof(Buffer.from(config.control_secret, 'hex'), attach);
  await send(attach); await next((frame) => frame.body.type === 'attached');
  const command = (id, action) => send({ type: 'command', fence, execution, command_id: id, deadline_ms: Date.now() + 3_600_000, action });
  await command('start-fixture', { type: 'start', cwd: root, input_id: input(3), prompt: 'Start something that outlives a cancel' });
  await until(() => lines(join(record, 'children.jsonl')).length > 0 && lines(join(record, 'starts.jsonl')).length > 0, 'agy started a process');
  const agy = lines(join(record, 'starts.jsonl'))[0].pid;
  const child = lines(join(record, 'children.jsonl'))[0].pid;
  assert(!gone(agy) && !gone(child) && !gone(-host.pid), 'the host\'s group holds agy and the process it started');
  await command('force-stop-fixture', { type: 'force_stop' });
  assert.equal((await exited).signal, 'SIGKILL', `the host ended its own group: ${stderr}`);
  await until(() => gone(agy) && gone(child) && gone(-host.pid), 'nothing of agy\'s group runs after the force stop');
  const messages = lines(join(record, 'messages.jsonl'));
  assert(messages.some((message) => message.method === 'session/close'), 'the force stop closed agy\'s session');
  assert.deepEqual([...new Set(lines(join(record, 'assumptions.jsonl')))].sort(), [...named].sort(), 'the test names exactly the assumptions the fake made for it');
});

// spec: antigravity/sessions/agy-dies-mid-turn [unit]
test('agy dying mid-turn cancels the pending decision and reports the lost transport after its last evidence', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_AGY_EXIT_ON: 'session/set_config_option' }, script: [[{ message: 'Last words' }, { permission: {} }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Crash');
  await f.next((event) => event.type === 'decision_requested');
  // agy exits on this request, with the permission still unanswered.
  await assert.rejects(f.session.setModel('gemini-4-neon'));
  await f.session.finished;
  const asked = f.events.findIndex((event) => event.type === 'decision_requested');
  const settled = f.events.findIndex((event) => event.type === 'decision_settled');
  const failed = f.events.findIndex(method('alondra/transportFailed'));
  const exited = f.events.findIndex((event) => event.type === 'process_exited');
  const last = f.events.findIndex((event) => method('session/update')(event) && event.payload.params.update.content.text === 'Last words');
  assert(last >= 0 && last < asked && asked < settled && settled < failed && failed < exited);
  assert.equal(f.events[settled].outcome, 'cancelled');
  assert.deepEqual(f.events[failed].payload.params, { code: 'native_process_exited' });
  assert.deepEqual(f.events[failed].native, {}, 'only a prompt\'s own observations and updates carry its turn');
  assert.equal(f.events[exited].exit_code, 3);
  assert.equal(f.session.failure, 'native_process_exited');
  assert.equal(f.events.some(method('alondra/promptEnded')), false);
  assert.throws(() => f.session.offer(input(4), 'After'), notOffered('native_process_exited'));
});

// spec: antigravity/sessions/prompt-error-keeps-no-text [unit]
test('a prompt agy answers with an error reports its code and structured data, never its message', { timeout: 30000 }, async (t) => {
  // assumption: agy answers a prompt with a JSON-RPC error carrying structured `data`, such as a used-up quota in the shape a test gives it.
  const data = { status: 'RESOURCE_EXHAUSTED', httpStatus: 429, retryDelay: '30s' };
  const f = fixture(t, { script: [[{ error: { code: -32603, message: 'Quota text that must not be kept', data } }], [{ error: { code: -32603, message: 'Plain failure text', data: 'not an object' } }]] });
  await f.session.offer(input(3), 'First');
  const failed = await f.next(method('alondra/promptFailed'));
  const turnId = prompts(f.messages())[0].id;
  assert.deepEqual(failed.payload.params, { sessionId: 'fixture-acp-session-1', inputId: input(3), turnId, error: { code: -32603, data } });
  assert.deepEqual(failed.native, { turn_id: turnId });
  f.session.offer(input(4), 'Second');
  const plain = await f.next((event) => method('alondra/promptFailed')(event) && event.payload.params.inputId === input(4));
  assert.deepEqual(plain.payload.params.error, { code: -32603 });
  assert.equal(JSON.stringify(f.events).includes('must not be kept'), false);
  assert.equal(JSON.stringify(f.events).includes('Plain failure text'), false);
  f.session.offer(input(5), 'Third');
  const ended = await f.next(method('alondra/promptEnded'));
  assert.equal(ended.payload.params.inputId, input(5));
});

// Each example is its own test, so each gets its own deadline and its own fake agy process: the work
// is spawning that process and two prompts over a pipe, and it is not shared between examples.
// spec: antigravity/host-opening/instructions-placement [unit]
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

// spec: antigravity/host-opening/alondra-mcp-server-given [unit]
// spec: antigravity/host-opening/no-mcp-server-no-session [unit]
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

// spec: antigravity/host-opening/nodes-only [unit]
// spec: antigravity/host-opening/role-environment-never-orchestrator [unit]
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

function keyFolder(t, text = KEY) {
  const folder = mkdtempSync(join(ROOT, 'agy-key-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const key = join(folder, 'gemini-api-key');
  writeFileSync(key, `${text}\n`, { mode: 0o600 });
  return { folder, key };
}
const inherited = { HOME: '/Users/ana', PATH: '/usr/bin:/bin', GEMINI_API_KEY: 'inherited', GOOGLE_API_KEY: 'inherited', GOOGLE_APPLICATION_CREDENTIALS: '/Users/ana/other.json', GOOGLE_CLOUD_PROJECT: 'other', GOOGLE_CLOUD_LOCATION: 'other', GOOGLE_CLOUD_QUOTA_PROJECT: 'other', GOOGLE_GENAI_USE_VERTEXAI: 'true', AGY_ADC_AUTH: 'true', GOOGLE_GEMINI_BASE_URL: 'https://example.com', GEMINI_HOME: '/Users/ana/other', AGY_ACP_FORCE_FILE_STORAGE: '1', SSH_CONNECTION: '203.0.113.7 51022 203.0.113.8 22' };
const environmentFor = (antigravity, accountId = 'work') => antigravityEnvironment({ env: inherited, accountId, stateDirectory: '/Users/ana/.alondra/hosts/execution', worker: { settings: { antigravity } } }, '/Users/ana/.alondra/hosts/execution/native-tmp-1');
// The daemon's own list (`CREDENTIAL_VARIABLES`) and its key file rule, which this host keeps too.
const SHARED_RULES = JSON.parse(readFileSync(resolve('crates/core/fixtures/antigravity-credentials.json'), 'utf8'));
const credentialKeys = SHARED_RULES.credential_variables;
const credentials = (env) => Object.fromEntries(credentialKeys.filter((key) => key in env).map((key) => [key, env[key]]));

// spec: antigravity/host-opening/environment-of-each-access [unit]
// spec: antigravity/host-opening/environment-always-set [unit]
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

// spec: antigravity/host-opening/host-reads-the-key-file [unit]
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

// spec: antigravity/key-file/same-credential-variables [unit]
test('the host strips the variables the daemon strips', () => {
  assert.deepEqual([...SHARED_RULES.credential_variables].sort(), ['GEMINI_API_KEY', 'GOOGLE_API_KEY', 'GOOGLE_APPLICATION_CREDENTIALS', 'GOOGLE_CLOUD_PROJECT', 'GOOGLE_CLOUD_LOCATION', 'GOOGLE_CLOUD_QUOTA_PROJECT', 'GOOGLE_GENAI_USE_VERTEXAI', 'AGY_ACP_FORCE_FILE_STORAGE', 'AGY_ADC_AUTH', 'GOOGLE_GEMINI_BASE_URL', 'GEMINI_HOME', 'SSH_CONNECTION'].sort(), 'the twelve credential variables the scenario names');
  assert.deepEqual([...CREDENTIAL_ENVIRONMENT].sort(), [...SHARED_RULES.credential_variables].sort());
});

// spec: antigravity/key-file/one-rule-for-daemon-and-host [unit]
test('a key file reads as the daemon reads it', (t) => {
  const folder = mkdtempSync(join(ROOT, 'agy-key-rule-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  SHARED_RULES.key_files.forEach((kind, at) => {
    const path = join(folder, `key-${at}`);
    writeFileSync(path, kind.hex === undefined ? kind.text : Buffer.from(kind.hex, 'hex'));
    chmodSync(path, Number.parseInt(kind.mode, 8));
    for (let link = 1; link < (kind.links ?? 1); link++) linkSync(path, `${path}.link-${link}`);
    if (kind.reads === 'key') assert.equal(readKeyFile(path), kind.key, kind.name);
    else if (kind.reads === 'none') assert.throws(() => readKeyFile(path), notOffered('authentication_required'), kind.name);
    else assert.throws(() => readKeyFile(path), /native_initialization_failed/, kind.name);
  });
});

// spec: antigravity/host-opening/named-account-runs-on-its-folder [unit]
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

// spec: antigravity/host-opening/api-key-reaches-only-agy [unit]
// spec: antigravity/nodes/key-reaches-only-its-agy [unit]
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

// spec: antigravity/host-opening/missing-key-refused-before-agy-starts [unit]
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

// spec: antigravity/host-opening/private-tmpdir [unit]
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

// spec: antigravity/host-opening/tmpdir-left-behind-is-not-fatal [unit]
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

// spec: antigravity/host-opening/model-then-thinking-level [unit]
// spec: antigravity/models/levels-and-efforts [unit]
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

// spec: antigravity/host-opening/refused-option-fails-opening [unit]
test('a session/set_config_option agy refuses fails the opening session', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses a model or a thinking level it does not offer with -32602.
  const f = fixture(t, { worker: { model: 'fixture-model-unknown' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_failed'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_initialization_failed');
  assert.equal(f.messages().some((message) => message.method === 'session/prompt'), false);
});

// spec: antigravity/host-opening/refused-option-fails-opening [unit]
// spec: antigravity/conformance/fake-agy-only-does-what-agy-does [unit]
test('a session/set_mode agy refuses fails the opening session', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses `session/set_mode` for a mode it does not offer with -32602.
  const f = fixture(t, { settings: { initial_mode: 'plan' }, env: { ALONDRA_FAKE_AGY_MODES: 'default,accept-edits' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_failed'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_initialization_failed');
  assert.deepEqual(f.messages().filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId), ['plan']);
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

// spec: antigravity/host-opening/opening-timeout-names-step [unit]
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

// spec: antigravity/host-opening/cloud-project-signs-in-with-project-location-and-credentials [unit]
test('a Cloud project account without a key and with a project, a location and a credentials file signs in with agent-platform: the turn runs', { timeout: 30000 }, async (t) => {
  // assumption: agy accepts `agent-platform` once it finds Application Default Credentials, without opening a browser sign-in.
  const f = fixture(t, { settings: cloudProject(t, { location: 'us-central1' }) });
  await f.session.offer(input(3), 'Sent');
  await f.next(method('alondra/promptEnded'));
  assert.equal(prompts(f.messages()).length, 1);
  signedInWithAgentPlatform(f, 'us-central1');
});

// spec: antigravity/host-opening/cloud-project-signs-in-with-project-location-and-credentials [unit]
test('a Cloud project account without a key and with a project and a credentials file, but no location signs in with agent-platform: agy refuses it', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses `agent-platform` with -32602 when `GOOGLE_CLOUD_LOCATION` is missing, as its error text says.
  const f = fixture(t, { settings: cloudProject(t, {}) });
  await refusedAtSignIn(f);
  signedInWithAgentPlatform(f, undefined);
});

// spec: antigravity/host-opening/cloud-project-signs-in-with-project-location-and-credentials [unit]
test('a Cloud project account without a key and with a project and a location, but no default credentials found signs in with agent-platform: agy refuses it', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { settings: cloudProject(t, { location: 'us-central1', credentials_file: '/Users/ana/no-such-service-account.json' }) });
  await refusedAtSignIn(f);
  signedInWithAgentPlatform(f, 'us-central1');
});

// spec: antigravity/conformance/fake-agy-only-does-what-agy-does [unit]
// Each test of the host checks, as its fixture ends, that it names exactly the claims the fake made for it.
test('each assumption the fake agy marks is named inside a test that relies on it, and no test names one the fake does not mark', () => {
  const made = new Set([...readFileSync(FAKE, 'utf8').matchAll(/assume\("([^"]+)"\)/g)].map((match) => match[1]));
  const bodies = SOURCE.join('\n').split(/^(?=\s*test\()/m).slice(1);
  const engine = readFileSync(resolve('crates/engine-sdk/src/sdk_owner/antigravity_tests.rs'), 'utf8');
  const named = new Set([...bodies.flatMap(namedAssumptions), ...namedAssumptions(engine)]);
  assert.ok(made.size > 0, 'the fake marks what it assumes where it does it');
  for (const assumption of made) assert.ok(named.has(assumption), `no test names the fake's assumption "${assumption}"`);
  for (const assumption of named) assert.ok(made.has(assumption), `a test names "${assumption}", which the fake does not mark`);
});

// spec: antigravity/conformance/fake-agy-only-does-what-agy-does [unit]
test('agy takes any API key at authenticate, as a real agy does', { timeout: 30000 }, async (t) => {
  const { key } = keyFolder(t, 'fixture-key-google-refuses');
  const f = fixture(t, { settings: { access: 'api_key', key_file: key } });
  await f.session.offer(input(3), 'Sent');
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(f.messages().filter((message) => message.method === 'authenticate').map((message) => message.params), [{ methodId: 'gemini-api-key' }]);
  assert.equal(f.starts()[0].geminiKeyMatches, false, 'the fake took a key it was not told to expect');
  assert.equal(f.events.some(method('alondra/accountBlocked')), false);
});

// spec: antigravity/sessions/stored-file-must-be-private [unit]
test('a stored session file with the wrong mode is refused, never resumed or replaced', { timeout: 30000 }, async (t) => {
  const f = fixture(t);
  await f.next(method('alondra/sessionReady'));
  f.session.close(); await f.session.finished;
  const mapping = join(f.home, 'hosts', 'native-sessions', SESSION);
  chmodSync(mapping, 0o644);
  const later = f.start({ resume: true, processGeneration: 'second-host' });
  await assert.rejects(later.offer(input(4), 'Never sent'), notOffered('native_initialization_failed'));
  await later.finished;
  assert.equal(statSync(mapping).mode & 0o777, 0o644, 'a mapping with the wrong mode is refused, never rewritten');
  assert.equal(f.messages().some((message) => message.method === 'session/resume'), false, 'a session named by a file others can read is never resumed');
  assert.equal(f.messages().filter((message) => message.method === 'session/new').length, 1);
});

test('an input offered while agy answers a prompt is confirmed as queued', async (t) => {
  const f = fixture(t, { script: [[{ message: 'Working' }, { hold: {} }]] });
  await f.session.offer(input(3), 'Hold this prompt open');
  await f.next(method('alondra/promptSent'));
  assert(!f.events.some(method('alondra/inputQueued')), 'an input sent at once is not queued');
  f.session.offer(input(4), 'Arrives during the prompt');
  const queued = await f.next(method('alondra/inputQueued'));
  assert.equal(queued.payload.params.inputId, input(4));
});


/** Runs one turn of `steps` in `mode` and returns how the host answered each request and which reached a decision. */
async function answered(t, steps, { mode = 'default', env = {}, settings = {} } = {}) {
  const asked = (home) => typeof steps === 'function' ? steps(home) : steps;
  const f = fixture(t, { depth: 2, scriptOf: (home) => [[...asked(home).map((permission) => ({ permission })), { end: 'end_turn' }]], env, settings: { ...(mode === 'default' ? {} : { initial_mode: mode }), ...settings } });
  await f.session.offer(input(3), 'Work');
  let from = 0;
  const decisions = [];
  for (;;) {
    const next = await Promise.race([f.next((event) => event.type === 'decision_requested', from), f.next(method('alondra/promptEnded'))]);
    if (next.type !== 'decision_requested') break;
    from = f.events.indexOf(next) + 1;
    decisions.push(next);
    f.session.respond(request(next, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } });
  }
  const messages = f.messages();
  const byHost = asked(realpathSync(f.home)).map((_, at) => decisions.some((event) => event.request_id === `string:${at + 1}`) ? 'decision' : responseTo(messages, String(at + 1))?.result.outcome.optionId);
  return { f, decisions, byHost, modes: messages.filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId) };
}

// spec: antigravity/sandbox/agy-starts-in-its-sandbox [unit]
for (const [mode, named, argv] of [['default', false, ['acp', '--sandbox']], ['plan', false, ['acp', '--sandbox']], ['dontAsk', true, ['acp', '--gemini-dir', '/Users/ana/.alondra/provider-accounts/antigravity/work', '--sandbox']]]) {
  test(`a node in ${mode} starts agy in its sandbox and never skips permissions`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { settings: { ...(mode === 'default' ? {} : { initial_mode: mode }), ...(named ? { account_folder: '/Users/ana/.alondra/provider-accounts/antigravity/work' } : {}) }, config: named ? { accountId: 'work' } : {} });
    await f.next(method('alondra/sessionReady'));
    const [start] = f.starts();
    assert.deepEqual(start.argv, argv);
    assert.equal(start.argv.includes('--dangerously-skip-permissions'), false);
  });
}

// spec: antigravity/sandbox/default-mode-is-accept-edits [unit]
for (const [mode, agy] of [['default', 'accept-edits'], ['dontAsk', 'accept-edits'], ['plan', 'plan']]) {
  test(`Alondra's mode ${mode} sets agy's mode ${agy}, and default without accept-edits stays in agy's default`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { settings: mode === 'default' ? {} : { initial_mode: mode } });
    await f.next(method('alondra/sessionReady'));
    assert.deepEqual(f.messages().filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId), [agy]);
    if (mode === 'plan') return;
    const without = f.start({ env: { ...f.base.env, ALONDRA_FAKE_AGY_MODES: 'default,plan' }, worker: { ...f.base.worker, settings: { antigravity: { ...f.base.worker.settings.antigravity, ...(mode === 'default' ? {} : { initial_mode: mode }) } } } });
    const from = f.events.length;
    await without.offer(input(4), 'Work');
    await f.next(method('alondra/promptEnded'), from);
    assert.deepEqual(f.messages().filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId), [agy], 'an agy without accept-edits is left in its default mode');
  });
}

// spec: antigravity/sandbox/sandboxed-command-runs-without-a-card [unit]
test('a command that stays in the sandbox runs without a card, and one that leaves it or does not say is asked', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `run_command` whose `BypassSandbox` is false.
  const { byHost } = await answered(t, [{ command: 'make test', bypass: false }, { command: 'make test', bypass: true }, { command: 'make test', bypass: null }, { command: 'make test', bypass: 'false' }]);
  assert.deepEqual(byHost, ['allow', 'decision', 'decision', 'decision']);
});

// spec: antigravity/sandbox/file-inside-the-worktree-runs-without-a-card [unit]
test('a file tool is answered by the host only when every location lies in the working folder, links resolved', (t) => {
  const base = realpathSync(mkdtempSync(join(ROOT, 'agy-files-')));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const root = join(base, 'lumo-wt');
  mkdirSync(join(root, 'src'), { recursive: true }); mkdirSync(join(base, 'Shared')); mkdirSync(join(base, 'lumo', '.git'), { recursive: true }); mkdirSync(join(base, 'lumo-wt-other'));
  symlinkSync(join(base, 'Shared'), join(root, 'link'));
  const call = (kind, locations) => ({ name: kind === 'edit' ? 'write_file' : kind === 'read' ? 'view_file' : kind, kind, locations: locations.map((path) => ({ path })) });
  for (const [kind, locations, confined] of [
    ['edit', [join(root, 'src/main.rs')], true],
    ['read', [join(root, 'README.md'), join(root, 'src/lib.rs')], true],
    ['read', [join(base, 'lumo/.git/HEAD')], false],
    ['edit', [join(root, 'src/main.rs'), join(base, '.zshrc')], false],
    ['edit', [`${root}/../lumo/src/main.rs`], false],
    ['edit', [join(root, 'link/main.rs')], false],
    ['edit', [], false],
    ['delete', [join(base, 'lumo-wt-other/a.txt')], false],
    ['fetch', [], false],
  ]) assert.equal(confinedBySandbox(call(kind, locations), root), confined, `${kind} ${locations.join(', ')}`);
  assert.equal(confinedBySandbox({ name: 'run_command', kind: 'execute', locations: [{ path: join(root, 'a') }], args: { BypassSandbox: true } }, root), false, 'a command is decided by its sandbox flag alone');
});

// spec: antigravity/sandbox/file-inside-the-worktree-runs-without-a-card [unit]
// spec: antigravity/sandbox/file-outside-asks-with-its-path [unit]
test('an edit inside the working folder runs without a card, and one outside reaches the user with its path', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `write_file` of a file inside its working folder while in `accept-edits`.
  // assumption: agy completes an allowed call of a tool other than `run_command`, `call_mcp_tool` and `read_file` with its output as text in `rawOutput` and again as text content.
  const { byHost, decisions } = await answered(t, (home) => [{ file: { path: join(home, 'src', 'main.rs') } }, { file: { path: '/Users/ana/notes/todo.md' } }]);
  assert.deepEqual(byHost, ['allow', 'decision']);
  assert.equal(decisions[0].kind, 'permission');
  assert.equal(decisions[0].payload.tool, 'write_file');
  assert.equal(decisions[0].payload.input.file_path, '/Users/ana/notes/todo.md');
});

// spec: antigravity/sandbox/own-tools-through-call-mcp-tool [unit]
// spec: antigravity/permissions/own-tools-never-ask-the-user [unit]
test('Alondra\'s tools, called through call_mcp_tool naming the server alondra, run without a card; any other server is asked', { timeout: 30000 }, async (t) => {
  const { byHost } = await answered(t, [{ mcp: { server: 'alondra', tool: 'present_result' } }, { mcp: { server: 'alondra-other', tool: 'present_result' } }, { mcp: { server: 'postgres', tool: 'present_result' } }, { mcp: { tool: 'present_result' } }]);
  assert.deepEqual(byHost, ['allow', 'decision', 'decision', 'decision']);
  const without = await answered(t, [{ mcp: { server: 'alondra', tool: 'ask' } }], { env: { ALONDRA_FAKE_AGY_MODES: 'default,plan' } });
  assert.deepEqual(without.byHost, ['allow'], 'whatever modes agy offers');
});

// spec: antigravity/sandbox/leaving-the-sandbox-asks-the-user [unit]
// spec: antigravity/permissions/request-becomes-a-permission [unit]
test('leaving the sandbox reaches the user as a permission naming agy\'s tool, command and summary', { timeout: 30000 }, async (t) => {
  const f = fixture(t, { script: [[{ permission: { command: 'gh pr create --fill', bypass: true, summary: 'Open the pull request' } }, { permission: { command: 'gh pr create --fill', bypass: true, summary: 'Open the pull request' } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Open it');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.kind, 'permission');
  assert.equal(asked.tool_use_id, 'call_1');
  assert.equal(asked.payload.tool, 'run_command');
  assert.equal(asked.payload.input.command, 'gh pr create --fill');
  assert.equal(asked.payload.input.description, 'Open the pull request');
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  const second = await f.next((event) => event.type === 'decision_requested' && event !== asked);
  assert.equal(f.session.respond(request(second, f.events), { behavior: 'deny', message: 'No' }), true);
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(responseTo(f.messages(), '1').result, { outcome: { outcome: 'selected', optionId: 'allow' } });
  assert.deepEqual(responseTo(f.messages(), '2').result, { outcome: { outcome: 'selected', optionId: 'deny' } });
});

// spec: antigravity/permissions/request-becomes-a-permission [unit]
// spec: antigravity/permissions/recorded-edit-request-reads-as-a-file [unit]
test('a card reads agy\'s command, summary, file and content where it reads them for every provider', () => {
  assert.deepEqual(readableInput({ name: 'run_command', args: { BypassSandbox: true, CommandLine: 'make test', toolSummary: 'Run the tests' } }), { command: 'make test', description: 'Run the tests' });
  assert.deepEqual(readableInput({ name: 'write_file', kind: 'edit', args: { Path: '/Users/ana/Projects/lumo-wt/.scratch/.gitignore', Content: '*', Overwrite: true }, locations: [{ path: '/Users/ana/Projects/lumo-wt/.scratch/.gitignore' }] }), { file_path: '/Users/ana/Projects/lumo-wt/.scratch/.gitignore', content: '*' });
  assert.deepEqual(readableInput({ kind: 'read', locations: [{ path: '/Users/ana/a.md' }] }), { file_path: '/Users/ana/a.md' });
  assert.deepEqual(readableInput({ title: 'make test' }), {}, 'a tool call with no name has nothing to read but its title');
});

// spec: antigravity/permissions/request-becomes-a-permission [unit]
test('a tool call with no name is named by its title', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a tool call that has no name.
  const f = fixture(t, { script: [[{ permission: { command: 'make test', bypass: true, unnamed: true } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Run');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.payload.tool, 'make test');
  f.session.respond(request(asked, f.events), { behavior: 'deny', message: 'No' });
});

// spec: antigravity/sandbox/dont-ask-denies-leaving-the-sandbox [unit]
test('in dontAsk, the sandbox and Alondra\'s tools run and leaving the sandbox is denied, all without a card', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `run_command` whose `BypassSandbox` is false.
  const { byHost, decisions } = await answered(t, [{ command: 'make test', bypass: false }, { command: 'make test', bypass: true }, { mcp: { server: 'alondra', tool: 'present_result' } }], { mode: 'dontAsk' });
  assert.deepEqual(byHost, ['allow', 'deny', 'allow']);
  assert.equal(decisions.length, 0);
});

// spec: antigravity/sandbox/plan-mode-asks-everything [unit]
// spec: antigravity/permissions/own-tools-asked-in-plan-mode [unit]
test('in plan mode every request is asked, even a sandboxed command or Alondra\'s own tool', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `run_command` whose `BypassSandbox` is false.
  const { byHost, modes } = await answered(t, [{ command: 'make test', bypass: false }, { mcp: { server: 'alondra', tool: 'present_result' } }], { mode: 'plan' });
  assert.deepEqual(byHost, ['decision', 'decision']);
  assert.deepEqual(modes, ['plan']);
});

const RESET = '2030-01-01T11:51:28Z';
const LOGGED = { ALONDRA_FAKE_AGY_LOG: '1' };
const endedAt = async (f, n) => (await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(n))).payload.params;

// spec: antigravity/quota/used-up-quota-ends-the-turn-rate-limited [unit]
// spec: antigravity/quota/turn-without-usage-and-no-quota-error-tries-again [unit]
test('a turn without usage reads the quota agy logged for it, and only then', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  // assumption: agy says a used-up quota with the text `Quota pool exhausted…` and logs it as `RESOURCE_EXHAUSTED (code 429)` with the `google.rpc.ErrorInfo` of reason `QUOTA_EXHAUSTED` and its `quotaResetTimeStamp`.
  const f = fixture(t, { env: LOGGED, script: [[{ quota: { resetAt: RESET } }], [{ quota: { resetAt: RESET, logged: false } }], [{ quota: { resetAt: RESET, reason: 'RATE_LIMIT_EXCEEDED' } }]] });
  await f.session.offer(input(3), 'First');
  const first = await endedAt(f, 3);
  assert.deepEqual(first, { sessionId: 'fixture-acp-session-1', inputId: input(3), turnId: first.turnId, stopReason: 'end_turn', modelUsed: false, quotaExhausted: true, quotaResetsAt: Date.parse(RESET) / 1000 });
  assert.equal(first.quotaResetsAt, 1893498688);
  f.session.offer(input(4), 'Second');
  const second = await endedAt(f, 4);
  assert.equal(second.modelUsed, false);
  assert.equal(second.quotaExhausted, undefined, 'no error step in this turn: the last turn\'s is never read');
  f.session.offer(input(5), 'Third');
  assert.equal((await endedAt(f, 5)).quotaExhausted, undefined, 'another reason is no used-up quota');
  const unread = fixture(t, { script: [[{ quota: { resetAt: RESET } }]] });
  await unread.session.offer(input(3), 'First');
  const ended = await endedAt(unread, 3);
  assert.equal(ended.modelUsed, false);
  assert.equal(ended.quotaExhausted, undefined, 'a log that cannot be read names no used-up quota');
});

const GOOGLE_ERRORS = [
  { code: 400, status: 'INVALID_ARGUMENT', reason: 'API_KEY_INVALID', refusesKey: true },
  { code: 401, status: 'UNAUTHENTICATED', refusesKey: true },
  { code: 403, status: 'PERMISSION_DENIED', refusesKey: true },
  { code: 403, status: 'PERMISSION_DENIED', reason: 'API_KEY_SERVICE_BLOCKED', refusesKey: true },
  { code: 400, status: 'INVALID_ARGUMENT', refusesKey: false },
  { code: 429, status: 'RESOURCE_EXHAUSTED', refusesKey: false },
  { code: 503, status: 'UNAVAILABLE', refusesKey: false },
];

// spec: antigravity/signed-out/errors-that-refuse-a-key [unit]
test('a turn without usage says the key was refused only for the errors of Google that refuse a key', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  // assumption: agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.
  const { key } = keyFolder(t, KEY);
  const f = fixture(t, { env: LOGGED, settings: { access: 'api_key', key_file: key }, script: GOOGLE_ERRORS.map(({ refusesKey, ...refused }) => [{ refused }]) });
  for (const [index, error] of GOOGLE_ERRORS.entries()) {
    await f.session.offer(input(3 + index), 'Work');
    const ended = await endedAt(f, 3 + index);
    const said = `${error.code} ${error.status} ${error.reason ?? 'none'}`;
    assert.equal(ended.modelUsed, false, said);
    assert.equal(ended.keyRefused, error.refusesKey || undefined, said);
    assert.equal(ended.quotaExhausted, undefined, said);
  }
});

// spec: antigravity/signed-out/only-a-key-account-is-refused-by-its-key [unit]
test('the same error on an account that signs in with Google never names a refused key', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  // assumption: agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.
  const f = fixture(t, { env: LOGGED, script: [[{ refused: { code: 403, status: 'PERMISSION_DENIED' } }]] });
  await f.session.offer(input(3), 'Work');
  const ended = await endedAt(f, 3);
  assert.equal(ended.modelUsed, false);
  assert.equal(ended.keyRefused, undefined);
});

// spec: antigravity/quota/turn-with-usage-is-completed [unit]
test('a turn whose model answered never reads the log, even one that names a used-up quota', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  const f = fixture(t, { env: LOGGED, script: [[{ logError: { resetAt: RESET } }, { message: 'Done' }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Work');
  const ended = await endedAt(f, 3);
  assert.equal(ended.modelUsed, true);
  assert.equal(ended.quotaExhausted, undefined);
});

// spec: antigravity/quota/only-this-turns-steps-are-read [unit]
test('only the session\'s own log, a regular file of the user\'s and no link, is read', (t) => {
  const base = mkdtempSync(join(ROOT, 'agy-log-'));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const path = sessionLogPath(base, 'session-1');
  assert.equal(path, join(base, 'antigravity-cli', 'conversations', 'session-1.db'));
  assert.equal(sessionLogPath(base, '../other'), undefined);
  mkdirSync(join(base, 'antigravity-cli', 'conversations'), { recursive: true });
  const { DatabaseSync } = process.getBuiltinModule('node:sqlite');
  const write = (file, steps) => {
    const database = new DatabaseSync(file);
    database.exec('CREATE TABLE steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, step_payload blob)');
    steps.forEach(([type, payload], idx) => database.prepare('INSERT INTO steps VALUES (?, ?, 3, ?)').run(idx, type, Buffer.from(payload)));
    database.close();
  };
  const error = `x${JSON.stringify({ '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason: 'QUOTA_EXHAUSTED', metadata: { quotaResetTimeStamp: RESET } })}y`;
  write(path, [[14, 'one'], [17, error], [14, 'two'], [15, 'answer']]);
  assert.deepEqual(loggedRefusal(path), {}, 'the error before this prompt\'s input is not read');
  const other = join(base, 'other.db');
  write(other, [[14, 'one'], [17, error]]);
  assert.deepEqual(loggedRefusal(other), { resetsAt: 1893498688 }, 'the same error after the input is read');
  rmSync(path); symlinkSync(other, path);
  assert.equal(loggedRefusal(path), undefined, 'a link is not read');
  rmSync(path); mkdirSync(path);
  assert.equal(loggedRefusal(path), undefined, 'a folder is not read');
});

/** A daemon that holds a notice until the host collects it. */
async function noticeDaemon(t) {
  const asked = [];
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk) => { body += chunk; });
    request.on('end', () => {
      const said = JSON.parse(body);
      asked.push(said);
      const held = asked.some((earlier) => earlier.event === 'ran' || earlier.event === 'edited');
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ notice: said.event === 'collect' && held ? 'The rules of refunds.' : null }));
    });
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); server.close(); });
  return { asked, env: { ALONDRA_PORT: String(server.address().port) } };
}
const everyFile = (folder) => readdirSync(folder, { recursive: true }).sort();

// spec: edit-notice/providers/antigravity-system-account [unit]
test("on the system's account the notice comes with the next message and the user's folder stays as it was", { timeout: 30000 }, async (t) => {
  // assumption: agy runs a `run_command` whose `BypassSandbox` is false without asking, reports it `in_progress`, then `completed` with its output and exit code in `rawOutput` and the output again as text content.
  const daemon = await noticeDaemon(t);
  const f = fixture(t, { env: daemon.env, script: [[{ tool: 'echo hi' }, { end: 'end_turn' }], [{ end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Change the refunds');
  await f.next(method('alondra/promptEnded'));
  const own = join(f.home, '.gemini');
  mkdirSync(own, { recursive: true });
  const before = everyFile(own);
  await f.session.offer(input(4), 'Go on');
  await f.next(method('alondra/promptEnded'), f.events.findIndex(method('alondra/promptEnded')) + 1);
  assert.equal(prompts(f.messages())[1].params.prompt[0].text, 'The rules of refunds.\n\nGo on');
  assert.deepEqual(everyFile(own), before);
  assert.equal(before.includes(join('config', 'hooks.json')), false);
});

/** Runs the hook agy would run, with what agy writes to its stdin. */
async function runHook(env, stdin) {
  const child = spawn(NODE, [resolve('agent-host/antigravity-main.js'), EDIT_NOTICE_HOOK_ARGUMENT], { env, stdio: ['pipe', 'pipe', 'inherit'] });
  let out = '';
  child.stdout.on('data', (chunk) => { out += chunk; });
  child.stdin.end(JSON.stringify(stdin));
  await once(child, 'close');
  return JSON.parse(out);
}

// spec: edit-notice/providers/antigravity-next-step [unit]
// spec: edit-notice/providers/antigravity-hooks-kept [unit]
test('an account folder of Alondra gets the hook once, beside the others, and it adds the notice before the next step', { timeout: 30000 }, async (t) => {
  const daemon = await noticeDaemon(t);
  const folder = mkdtempSync(join(ROOT, 'agy-account-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  mkdirSync(join(folder, 'config'));
  const another = { PreInvocation: [{ type: 'command', command: 'true' }] };
  writeFileSync(join(folder, 'config', 'hooks.json'), JSON.stringify({ another }));
  const noticeHook = [NODE, resolve('agent-host/antigravity-main.js'), EDIT_NOTICE_HOOK_ARGUMENT];
  for (let task = 0; task < 2; task++) {
    const f = fixture(t, { env: daemon.env, settings: { account_folder: folder }, script: [[{ end: 'end_turn' }]], config: { noticeHook } });
    await f.session.offer(input(3), 'Fix the parser');
    await f.next(method('alondra/promptEnded'));
  }
  const hooks = JSON.parse(readFileSync(join(folder, 'config', 'hooks.json'), 'utf8'));
  assert.deepEqual(Object.keys(hooks).sort(), ['alondra-edit-notice', 'another']);
  assert.deepEqual(hooks.another, another);
  const command = hooks['alondra-edit-notice'].PreInvocation[0].command;
  assert.equal(command, noticeHook.map((word) => `'${word}'`).join(' '));
  assert.equal(hooks['alondra-edit-notice'].PostToolUse[0].hooks[0].command, command);

  const env = { ...daemon.env, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_SESSION_ID: 'fixture-node' };
  daemon.asked.length = 0;
  const step = { conversationId: 'c', rootConversationId: 'c', cwd: '/repo' };
  for (const toolCall of [{ name: 'write_file', args: { Path: 'src/refunds.rs' } }, { name: 'run_command', args: { CommandLine: 'make', Cwd: '/repo' } }]) {
    assert.deepEqual(await runHook(env, { ...step, hookEventName: 'PostToolUse', toolCall, error: '' }), {});
  }
  assert.deepEqual(await runHook(env, { ...step, hookEventName: 'PostToolUse', toolCall: { name: 'edit_file', args: { Path: 'src/refunds.rs' } }, error: 'not found' }), {});
  assert.deepEqual(daemon.asked.map(({ event, later }) => [event, later]), [['edited', true], ['ran', true]]);
  assert.deepEqual(await runHook(env, { ...step, hookEventName: 'PreInvocation' }), { injectSteps: [{ systemMessage: { systemMessage: 'The rules of refunds.' } }] });
  assert.deepEqual(await runHook({}, { ...step, hookEventName: 'PreInvocation' }), {}, 'a session Alondra did not start gets nothing');
});
