import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test, { after } from 'node:test';
import { CodexSession } from './codex-session.js';
import { askNotice, EDIT_NOTICE_HOOK_ARGUMENT } from './edit-notice.js';
import { ownedHosts } from './owned-host.mjs';

const { wire, startHost, own, cleanup } = ownedHosts('en-');
after(cleanup);
const NOTICE = 'This file (src/refunds.rs) is part of "refunds": 3 rules.';
const offered = { status: 'accepted', phase: 'offered' };
const input = '00000000-0000-4000-8000-000000000201';

/** A daemon that answers every change with the notice and keeps what each host said. */
async function daemon(t) {
  const asked = [];
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk) => { body += chunk; });
    request.on('end', () => {
      assert.equal(request.url, '/agents/edit-notice');
      assert.equal(request.headers.authorization, 'Bearer fixture-capability');
      const said = JSON.parse(body);
      asked.push(said);
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ notice: said.event === 'ran' || said.event === 'edited' ? NOTICE : null }));
    });
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); server.close(); });
  const env = { ALONDRA_PORT: String(server.address().port), ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_SESSION_ID: 'fixture-node' };
  return { asked, env, changes: () => asked.filter((said) => said.event !== 'started') };
}

const call = (event, tool, toolInput, extra = {}) => ({ hook_event_name: event, tool_name: tool, tool_input: toolInput, tool_use_id: 'toolu_1', ...extra });

/** One turn of a Claude session in which it makes `calls`; what each hook answered. */
async function claude(t, name, calls, options = {}) {
  const fake = await daemon(t);
  const host = startHost(name, { ...options, nativeEnv: fake.env });
  const owner = await own(host);
  assert.deepEqual((await owner.command({ type: 'start', cwd: host.config.native.cwd, input_id: input, prompt: `tools:${JSON.stringify(calls)}` })).outcome, offered, host.stderr());
  await owner.sdk('result', (payload) => payload.user_message_uuid === input);
  return { fake, host, answered: JSON.parse(readFileSync(`${host.capture}.hooks`, 'utf8')) };
}

const added = (event) => ({ hookSpecificOutput: { hookEventName: event, additionalContext: NOTICE } });

// spec: edit-notice/providers/with-the-outcome [unit]
test('Claude reads the notice with the outcome of its edit and of its commands', async (t) => {
  const { fake, host, answered } = await claude(t, 'edit', [
    call('PostToolUse', 'Edit', { file_path: '/repo/src/refunds.rs' }),
    call('PostToolUse', 'Bash', { command: 'make' }),
    call('PostToolUseFailure', 'Bash', { command: 'false' }),
    call('PostToolUseFailure', 'Edit', { file_path: '/repo/src/refunds.rs' }),
    call('PostToolUse', 'Read', { file_path: '/repo/src/refunds.rs' }),
  ]);
  assert.deepEqual(answered, [{ event: 'PostToolUse', output: added('PostToolUse') }, { event: 'PostToolUse', output: added('PostToolUse') }, { event: 'PostToolUseFailure', output: added('PostToolUseFailure') }]);
  const cwd = host.config.native.cwd;
  assert.deepEqual(fake.changes().map(({ event, files }) => ({ event, files })), [{ event: 'edited', files: ['/repo/src/refunds.rs'] }, { event: 'ran', files: undefined }, { event: 'ran', files: undefined }]);
  assert.equal(fake.asked.filter((said) => said.event === 'started' && said.cwd === cwd).length, 1);
});

// spec: edit-notice/once/each-subagent [unit]
// spec: edit-notice/once/after-compaction [unit]
test("Claude says which subagent changed a file and when a conversation was compacted", async (t) => {
  const { fake } = await claude(t, 'subagent', [
    call('PostToolUse', 'Write', { file_path: '/repo/src/refunds.rs' }, { agent_id: 'a', agent_type: 'worker' }),
    { hook_event_name: 'PreCompact', trigger: 'auto', agent_id: 'a', agent_type: 'worker' },
    { hook_event_name: 'PreCompact', trigger: 'auto' },
  ]);
  assert.deepEqual(fake.changes().map(({ event, agent }) => [event, agent]), [['edited', 'a'], ['compacted', 'a'], ['compacted', undefined]]);
});

// spec: edit-notice/providers/orchestrator [unit]
test("Claude's orchestrator has no hook of the notice", async (t) => {
  const batch = wire('attach-orchestrator');
  const profile = { model: 'opus', tools: ['Read', 'Bash'], disallowed_tools: [], mcp_servers: {}, plugins: [], settings: {} };
  const { fake, answered } = await claude(t, 'orchestrator', [call('PostToolUse', 'Bash', { command: 'make' }), { hook_event_name: 'PreCompact', trigger: 'auto' }], { fence: batch.fence, execution: batch.execution, profile });
  assert.deepEqual(answered, []);
  assert.deepEqual(fake.asked, []);
});

// spec: edit-notice/never-holds/fails [unit]
test('a daemon that does not answer leaves the call as it was and a line in the log', async (t) => {
  const lines = [];
  t.mock.method(process.stderr, 'write', (line) => { lines.push(line); return true; });
  const env = { ALONDRA_PORT: '1', ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_SESSION_ID: 'fixture-node' };
  assert.equal(await askNotice(env, { event: 'edited', cwd: '/repo', files: ['src/refunds.rs'] }), undefined);
  assert.equal(lines.length, 1);
  assert.match(lines[0], /^edit notice: session fixture-node file src\/refunds\.rs: the daemon did not answer: .+\n$/);
});

// The Node binary itself: process.execPath is rules_js's launcher, which needs the test's environment.
const hookHost = [realpathSync(process.env.JS_BINARY__NODE_BINARY ?? process.execPath), realpathSync(resolve('agent-host/codex.cjs'))];

/** One turn of a Codex session whose model makes `toolCalls`; what its hooks added to each. */
async function codex(t, toolCalls, config) {
  const fake = await daemon(t);
  const home = mkdtempSync(join(tmpdir(), 'alondra-notice-codex-'));
  const accountFile = join(home, 'account.json');
  const results = join(home, 'results.json');
  writeFileSync(accountFile, JSON.stringify({ turnMode: 'tool_calls', toolCalls, hookResults: results }));
  const events = []; const waiting = [];
  const orchestrator = config.orchestrator ? { ALONDRA_ORCHESTRATOR: '1', ALONDRA_ORCHESTRATOR_EXECUTION: 'fixture-run' } : {};
  const settings = {
    executable: resolve('agent-host/fake-codex.py'), cwd: home,
    env: { HOME: home, PATH: '/usr/bin:/bin', ALONDRA_HOME: home, ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_PROVIDER: 'codex', ALONDRA_FAKE_ACCOUNT_FILE: accountFile, ALONDRA_FAKE_TRANSCRIPT: join(home, 'transcript'), ALONDRA_FAKE_ARGV: join(home, 'argv'), ...fake.env, ...orchestrator },
    sessionId: '00000000-0000-4000-8000-000000000002', stateDirectory: join(home, 'execution'),
    nodeVeto: [...hookHost, '--node-veto-hook'],
    noticeHook: [...hookHost, EDIT_NOTICE_HOOK_ARGUMENT],
    observe(observation) { events.push(observation); for (const waiter of waiting.splice(0)) waiter(); return events.length; },
    ...config,
  };
  mkdirSync(settings.stateDirectory, { recursive: true, mode: 0o700 });
  const session = new CodexSession(settings);
  t.after(async () => {
    try { session.close(); await session.finished; }
    finally { rmSync(home, { recursive: true, force: true }); }
  });
  session.offer('00000000-0000-4000-8000-000000000003', 'Change the files');
  while (!events.some((event) => event.type === 'sdk' && event.payload.method === 'turn/completed')) await new Promise((done) => waiting.push(done));
  return { fake, home, answered: JSON.parse(readFileSync(results, 'utf8')) };
}
const worker = { worker: { model: 'fixture-model', plugins: [], settings: { codex: { mcp_servers: { alondra: { command: '/safe/alondra', args: ['mcp-node'] } } } } } };
const patch = { command: '*** Begin Patch\n*** Update File: src/refunds.rs\n@@\n-a\n+b\n*** End Patch\n' };

// spec: edit-notice/providers/with-the-outcome [unit]
// spec: edit-notice/once/each-subagent [unit]
// spec: edit-notice/once/after-compaction [unit]
test('Codex reads the notice with the outcome of its patch and of its commands', async (t) => {
  const { fake, home, answered } = await codex(t, [
    { tool_name: 'apply_patch', tool_input: patch },
    { tool_name: 'Bash', tool_input: { command: 'make' }, agent_id: 'a' },
    { compact: true, agent_id: 'a' },
  ], worker);
  assert.deepEqual(answered.map((result) => result.context), [NOTICE, NOTICE]);
  assert.deepEqual(fake.changes().map(({ event, agent, files }) => ({ event, agent, files })), [
    { event: 'edited', agent: undefined, files: ['src/refunds.rs'] }, { event: 'ran', agent: 'a', files: undefined }, { event: 'compacted', agent: 'a', files: undefined },
  ]);
  assert.equal(fake.asked.filter((said) => said.event === 'started' && said.cwd === home).length, 1);
});

// spec: edit-notice/providers/orchestrator [unit]
test("Codex's orchestrator has no hook of the notice", async (t) => {
  const orchestrator = { model: 'fixture-model', tools: [], disallowed_tools: [], mcp_servers: { 'alondra-orchestrator': { command: '/usr/bin/true', args: [] } }, plugins: [], settings: {} };
  const { fake, answered } = await codex(t, [{ tool_name: 'Bash', tool_input: { command: 'make' } }, { compact: true }], { orchestrator });
  assert.equal(answered[0].context, undefined);
  assert.deepEqual(fake.asked, []);
});
