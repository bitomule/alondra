import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { CodexSession } from './codex-session.js';
import { EDIT_NOTICE_HOOK_ARGUMENT } from './edit-notice.js';
import { daemon, NOTICE } from './edit-notice-daemon.mjs';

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

// spec: edit-notice/providers/with-the-outcome
// spec: edit-notice/once/each-subagent
// spec: edit-notice/once/after-compaction
// spec: clash-notice/notice/the-notice-reaches-the-agent-of-each-provider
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

// spec: edit-notice/providers/orchestrator
test("Codex's orchestrator has no hook of the notice", async (t) => {
  const orchestrator = { model: 'fixture-model', tools: [], disallowed_tools: [], mcp_servers: { 'alondra-orchestrator': { command: '/usr/bin/true', args: [] } }, plugins: [], settings: {} };
  const { fake, answered } = await codex(t, [{ tool_name: 'Bash', tool_input: { command: 'make' } }, { compact: true }], { orchestrator });
  assert.equal(answered[0].context, undefined);
  assert.deepEqual(fake.asked, []);
});
