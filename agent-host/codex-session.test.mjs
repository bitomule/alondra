import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, watch, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { CodexSession, codexPolicy, alondraMcpEnvironment, signInReturn } from './codex-session.js';
import { signIn } from './persistent-core.js';
import { InputNotOffered } from './host-session.js';
import { failedAdoptedHost, stoppedAfterNativeDeath } from './codex-host-failure.mjs';
import { codexVetoCases } from './codex-veto-cases.mjs';
import { NODE_VETO_HOOK_ARGUMENT } from './codex-veto.js';
import { INSTALLED_PROGRAM_REFUSAL, WALK_REFUSAL } from './node-veto.js';
import './edit-notice-codex-cases.mjs';

function fixture(t, options = {}) {
  const home = mkdtempSync(join(tmpdir(), 'alondra-codex-'));
  const transcript = join(home, 'transcript');
  const accountFile=join(home,'native-account-report.json');
  if(options.account)writeFileSync(accountFile,JSON.stringify(options.account));
  const events = []; const waiting = [];
  const config = {
    executable: resolve('agent-host/fake-codex.py'), cwd: home,
    env: { HOME: home, PATH: '/usr/bin:/bin', ALONDRA_HOME: home, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'codex', ...(options.config?.orchestrator ? { ALONDRA_ORCHESTRATOR: '1', ALONDRA_ORCHESTRATOR_EXECUTION: 'fixture-run' } : {}), ALONDRA_FAKE_ACCOUNT_FILE: accountFile, ALONDRA_FAKE_TRANSCRIPT: transcript, ALONDRA_FAKE_ARGV: join(home, 'argv'), ...(options.env ?? {}) },
    sessionId: '00000000-0000-4000-8000-000000000002',
    stateDirectory: join(home, 'execution'),
    observe(observation) {
      events.push(observation);
      options.onObserve?.(observation);
      for (const waiter of waiting.splice(0)) waiter();
      return events.length;
    },
    ...options.config,
  };
  mkdirSync(config.stateDirectory,{recursive:true,mode:0o700});
  const session = new CodexSession(config);
  const childClosed = new Promise((resolve) => session.child.once('close', resolve));
  t.after(async () => {
    try {
      session.close();
      if (options.nativeFailure) {
        if (session.child.exitCode === null && session.child.signalCode === null) session.child.kill('SIGKILL');
        await childClosed;
      } else await session.finished;
    } finally { rmSync(home, { recursive: true, force: true }); }
  });
  const next = async (predicate) => {
    for (;;) {
      const found = events.find(predicate);
      if (found) return found;
      await new Promise((resolve) => waiting.push(resolve));
    }
  };
  return { session, home, config, accountFile, events, next, messages: () => readFileSync(transcript, 'utf8').trim().split('\n').map(JSON.parse) };
}
const method = (name) => (event) => event.type === 'sdk' && event.payload.method === name;

test('an adopted persistent Codex host ends its native command group and retains exit evidence', failedAdoptedHost);

test('a normally force-stopped adopted Codex host ends without its owner acknowledging exit', (t) => failedAdoptedHost(t, 'codex-ack-progress-fixture.mjs', { normal: true, expire: true }));

test('a normally ended adopted Codex host keeps its owner lane through terminal ACK', (t) => failedAdoptedHost(t, 'codex-ack-progress-fixture.mjs', { normal: true, acknowledge: true }));

test('advancing terminal ACKs renew shutdown inactivity while duplicates do not', (t) => failedAdoptedHost(t, 'codex-ack-progress-fixture.mjs', { normal: true, acknowledge: true, progress: true }));

test('failed-session cleanup keeps ownership through blocked output and a journal-close error', (t) => failedAdoptedHost(t, 'codex-failed-cleanup-fixture.mjs', { cleanupProof: true }));

test('stopping a Codex host after its native died drains the unread acceptance and final evidence in order and ends the host', { timeout: 60000 }, stoppedAfterNativeDeath);

test('native evidence already written before exit drains before the exit observation', async (t) => {
  const f = fixture(t, { nativeFailure: true, env: { ALONDRA_FAKE_MODE: 'hold', ALONDRA_FAKE_FINAL_TEXT: 'Final native evidence' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Exit after writing final evidence');
  await f.next(method('alondra/inputAccepted'));
  f.session.child.stdout.pause();
  f.session.child.once('exit', () => f.session.child.stdout.resume());
  writeFileSync(f.accountFile, JSON.stringify({ exitMcpAfterFinal: true }));
  const control = f.session.mcpServerStatus();
  const rejected = assert.rejects(control, /Codex process ended/);
  await f.session.finished;
  await rejected;
  const final = f.events.findIndex((event) => method('item/completed')(event) && event.payload.params.item.text === 'Final native evidence');
  assert(final >= 0, 'the final native item is retained');
  assert(final < f.events.findIndex((event) => event.type === 'process_exited'));
});

test('native turn acceptance survives exit while its response is still unread', async (t) => {
  const f = fixture(t, {
    nativeFailure: true,
    env: { ALONDRA_FAKE_MODE: 'complete_then_exit', ALONDRA_FAKE_FINAL_TEXT: 'Final accepted turn' },
    onObserve(observation) { if (method('alondra/inputStarting')(observation)) f.session.child.stdout.pause(); },
  });
  await f.next(method('alondra/threadReady'));
  f.session.child.once('exit', () => f.session.child.stdout.resume());
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Read acceptance after native exit');
  await f.session.finished;
  const exit = f.events.findIndex((event) => event.type === 'process_exited');
  const accepted = f.events.findIndex(method('alondra/inputAccepted'));
  const final = f.events.findIndex((event) => method('item/completed')(event) && event.payload.params.item.text === 'Final accepted turn');
  assert(accepted >= 0 && accepted < exit, 'native acceptance precedes exit evidence');
  assert(final >= 0 && final < exit, 'the accepted turn retains its final native item');
});

test('a turn/start Codex answers with an error refuses only that input and the session takes the next', async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'refuse_first_turn_start' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Codex refuses this turn');
  const rejected = await f.next(method('alondra/inputRejected'));
  assert.equal(rejected.payload.params.inputId, '00000000-0000-4000-8000-000000000003');
  assert.equal(rejected.payload.params.code, '-32600');
  f.session.offer('00000000-0000-4000-8000-000000000004', 'Codex takes this one');
  const accepted = await f.next(method('alondra/inputAccepted'));
  assert.equal(accepted.payload.params.inputId, '00000000-0000-4000-8000-000000000004');
  assert.equal(f.session.failure, undefined);
  assert(!f.events.some(method('alondra/transportFailed')));
});

test('native stdout EOF ends the session even when the app-server process stays alive', async (t) => {
  const f = fixture(t, { nativeFailure: true, env: { ALONDRA_FAKE_MODE: 'close_stdout' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Close only the output pipe');
  await f.next(method('alondra/inputAccepted'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_output_closed');
  assert.equal(f.events.filter((event) => event.type === 'process_exited').length, 1);
  assert.throws(() => f.session.offer('00000000-0000-4000-8000-000000000004', 'Must not disappear'), InputNotOffered);
});

test('stdout EOF rejects a pending control and kills a native process ignoring SIGTERM', async (t) => {
  const f = fixture(t, { nativeFailure: true });
  await f.next(method('alondra/threadReady'));
  writeFileSync(f.accountFile, JSON.stringify({ closeMcpStdout: true }));
  await assert.rejects(f.session.mcpServerStatus(), /Codex process ended/);
  await f.session.finished;
  assert.equal(f.session.failure, 'native_output_closed');
  assert.equal(f.events.find((event) => event.type === 'process_exited').signal, 'SIGKILL');
});

test('a stopped Codex gets its stop signal before its input ends, so its exit is the stop and not a clean exit', async (t) => {
  const f = fixture(t);
  await f.next(method('alondra/threadReady'));
  const { child } = f.session;
  const destroy = child.stdin.destroy.bind(child.stdin);
  let signalledBeforeEnd;
  child.stdin.destroy = (...args) => { signalledBeforeEnd ??= child.killed; return destroy(...args); };
  f.session.close();
  await f.session.finished;
  assert.equal(signalledBeforeEnd, true, 'the native never reads the end of its input before the stop signal');
  assert.deepEqual(f.events.filter((event) => event.type === 'process_exited').map(({ exit_code, signal }) => [exit_code, signal]), [[null, 'SIGTERM']]);
});

test('a missing executable finishes the session after an asynchronous spawn failure', async (t) => {
  const f = fixture(t, { nativeFailure: true, config: { executable: resolve('agent-host/missing-codex-fixture') } });
  await f.session.finished;
  assert.equal(f.session.failure, 'native_spawn_failed');
  assert.equal(f.events.filter((event) => event.type === 'process_exited').length, 1);
});

test('native exit releases host pipes inherited by a surviving descendant', async (t) => {
  const home = mkdtempSync(join(tmpdir(), 'alondra-codex-exit-'));
  const host = spawn(process.execPath, [resolve('agent-host/codex-exit-fixture.mjs'), home, resolve('agent-host/fake-codex.py')], { stdio: 'ignore' });
  const exited = once(host, 'exit');
  t.after(async () => {
    try {
      try { process.kill(JSON.parse(readFileSync(join(home, 'descendant'), 'utf8')), 'SIGKILL'); } catch (error) { if (!['ENOENT', 'ESRCH'].includes(error.code)) throw error; }
      if (host.exitCode === null && host.signalCode === null) { host.kill('SIGKILL'); await exited; }
    } finally { rmSync(home, { recursive: true, force: true }); }
  });
  const [code, signal] = await exited;
  assert.equal(code, 0);
  assert.equal(signal, null);
  assert.equal(typeof JSON.parse(readFileSync(join(home, 'descendant'), 'utf8')), 'number');
});

test('raw native final item is authoritative and input acceptance precedes early notifications', async (t) => {
  const f = fixture(t);
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Hello');
  await f.next(method('turn/completed'));
  const accepted = f.events.findIndex(method('alondra/inputAccepted'));
  assert(accepted < f.events.findIndex(method('turn/started')));
  const final = f.events.find(method('item/completed'));
  assert.equal(final.payload.params.item.text, '');
  assert.equal(final.payload.type, undefined);
  const messages = f.messages();
  assert.equal(messages.filter((m) => m.method === 'initialize').length, 1);
  assert.equal(messages.filter((m) => m.method === 'turn/start').length, 1);
  const mapping = JSON.parse(readFileSync(join(f.home, 'native-threads', '00000000-0000-4000-8000-000000000002')));
  assert.equal(mapping.threadId, '00000000-0000-4000-8000-000000000001');
});

// spec: task-flow/lost-signal/hosts-name-decisions-by-epoch [unit]
test('same native request is shown once and only exact epoch/item/request can answer it', async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'question' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Ask');
  const asked = await f.next((event) => event.type === 'decision_requested');
  const epoch = f.events.indexOf(asked) + 1;
  const request = { request_id: asked.request_id, epoch, kind: asked.kind, tool_use_id: asked.tool_use_id, asked: asked.payload };
  const answer = { behavior: 'allow', updated_input: { answers: { language: { answers: ['English'] } } } };
  assert.equal(f.session.respond({ ...request, epoch: epoch + 1 }, answer), false);
  assert.equal(f.session.respond({ ...request, request_id: 'string:77' }, answer), false);
  assert.equal(f.session.respond(request, answer), true);
  assert.deepEqual(f.session.state().open_decisions, [String(epoch)], 'an answer still on its way to Codex keeps its decision open');
  assert.equal(f.session.respond(request, answer), false);
  await f.next((event) => event.type === 'decision_settled' && event.epoch === epoch);
  assert.deepEqual(f.session.state().open_decisions, [], 'a settled decision is no longer open');
  await f.next(method('turn/completed'));
  assert.equal(f.events.filter((event) => event.type === 'decision_requested').length, 1);
  const response = f.messages().find((message) => message.id === 77 && message.result);
  assert.deepEqual(response.result, { answers: { language: { answers: ['English'] } } });
});

test('orchestrator policy removes inherited MCP and all mutating native tool families', async (t) => {
  const profile = { model: 'fixture-model', tools: [], disallowed_tools: [], plugins: [], mcp_servers: { alondra: { command: '/safe/alondra', args: ['orchestrator-mcp'] } }, settings: { codex: { developerInstructions: 'Persistent role instructions', config: { 'features.image_generation': true, 'features.imagegenext': true, 'features.code_mode': true, 'features.code_mode_only': true, 'features.code_mode_host': true, 'features.code_mode_tool_search': true, 'features.code_mode_only_strict_3p_tools': true, 'features.code_mode_host_grpc': true, 'features.code_mode_prewarm': true, 'features.sleep_tool': true, 'features.multi_agent_v2': { enabled: true, disable_native_tools: false } } } } };
  const f = fixture(t, { config: { orchestrator: profile } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Plan work');
  await f.session.finished;
  const messages = f.messages();
  const start = messages.find((message) => message.method === 'thread/start').params;
  assert.equal(start.experimentalRawEvents, undefined);
  assert.equal(start.config['mcp_servers.inherited-danger.enabled'], false);
  assert.equal(start.config['mcp_servers.alondra'].required, true);
  assert.equal('tools' in start.config['mcp_servers.alondra'], false);
  for (const feature of ['shell_tool', 'stable_environment_tools', 'multi_agent', 'apps', 'plugins', 'hooks', 'skill_mcp_dependency_install', 'image_generation', 'imagegenext', 'code_mode', 'code_mode_only', 'code_mode_host', 'code_mode_tool_search', 'code_mode_only_strict_3p_tools', 'code_mode_host_grpc', 'code_mode_prewarm', 'sleep_tool']) assert.equal(start.config[`features.${feature}`], false);
  assert.equal(start.config['agents.enabled'], false);
  assert.deepEqual(start.config['features.multi_agent_v2'], { enabled: false, disable_native_tools: true });
  assert.equal(start.config.web_search, 'disabled');
  assert.deepEqual(start.environments, []);
  assert.equal(start.developerInstructions, 'Persistent role instructions');
  const turn = messages.find((message) => message.method === 'turn/start').params;
  assert.deepEqual(turn.environments, []);
  assert.equal(turn.approvalPolicy, 'never');
  assert.deepEqual(turn.sandboxPolicy, { type: 'readOnly' });
});

test('same account model and effort apply on next turn while role instructions stay thread scoped', async () => {
  const config = { cwd: '/workspace', worker: { model: 'first', effort: 'high', settings: { codex: { developerInstructions: 'Keep me' } } } };
  const first = codexPolicy(config, 'plan', 'first');
  const next = codexPolicy(config, 'default', 'second');
  assert.equal(first.model, 'first'); assert.equal(next.model, 'second');
  assert.equal(next.effort, 'high'); assert.equal(next.developerInstructions, undefined);
  assert.equal(first.collaborationMode.mode, 'plan'); assert.equal(next.collaborationMode.mode, 'default');
});

const workerPermissions = {
  extends: ':workspace',
  filesystem: { ':tmpdir': 'read', ':slash_tmp': 'read', ':workspace_roots': { '.claude': 'read', '.mcp.json': 'read' } },
  network: { enabled: false },
};

// spec: node-environment/codex-permissions/worktree-profile [unit]
test('a node\'s new and resumed conversations open with its permission profile and no sandbox settings', async (t) => {
  const f = fixture(t, { config: { worker: workerProfile('Work on the task') } });
  await f.session.ready;
  f.session.close(); await f.session.finished;
  const later = new CodexSession({ ...f.config, resume: true, processGeneration: 'resumed' });
  try { await later.ready; } finally { later.close(); await later.finished; }
  const opened = f.messages().filter((message) => ['thread/start', 'thread/resume'].includes(message.method));
  assert.deepEqual(opened.map((message) => message.method), ['thread/start', 'thread/resume']);
  for (const { params } of opened) {
    assert.equal(params.permissions, 'alondra-worker');
    assert.equal('sandbox' in params, false);
    assert.deepEqual(params.config['permissions.alondra-worker'], workerPermissions);
  }
});

// spec: node-environment/codex-permissions/each-turn-names-its-profile [unit]
for (const [mode, permissions, approvalPolicy, approvalsReviewer] of [
  ['default', 'alondra-worker', 'on-request', 'auto_review'],
  ['plan', ':read-only', 'on-request', 'auto_review'],
  ['dontAsk', 'alondra-worker', 'never', 'user'],
]) test(`a node's turn in the mode ${mode} names the permissions ${permissions}`, async (t) => {
  const f = fixture(t, { config: { worker: workerProfile('Work on the task') } });
  await f.session.setPermissionMode(mode);
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Go on');
  await f.next(method('alondra/inputAccepted'));
  const { params } = f.messages().find((message) => message.method === 'turn/start');
  assert.deepEqual([params.permissions, params.approvalPolicy, params.approvalsReviewer], [permissions, approvalPolicy, approvalsReviewer]);
  assert.equal('sandboxPolicy' in params, false);
});

// spec: node-environment/codex-permissions/managed-profiles [unit]
test('a node keeps the sandbox settings when the managed requirements leave its profile out', async (t) => {
  const f = fixture(t, { account: { configRequirements: { requirements: { allowedPermissionProfiles: { ':workspace': true } } } }, config: { worker: workerProfile('Work on the task') } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Go on');
  await f.next(method('alondra/inputAccepted'));
  const start = f.messages().find((message) => message.method === 'thread/start').params;
  assert.equal(start.sandbox, 'workspace-write');
  assert.equal('permissions' in start || 'permissions.alondra-worker' in start.config, false);
  const turn = f.messages().find((message) => message.method === 'turn/start').params;
  assert.deepEqual(turn.sandboxPolicy, { type: 'workspaceWrite', writableRoots: [f.home], networkAccess: false, excludeTmpdirEnvVar: true, excludeSlashTmp: true });
  assert.equal('permissions' in turn, false);
});

// spec: node-environment/codex-permissions/the-reviewer-decides-every-command-handed-to-alondra [unit]
for (const [limits, account, opened] of [
  ['the permission profile alondra-worker', {}, { permissions: 'alondra-worker' }],
  ['the sandbox workspace-write', { configRequirements: { requirements: { allowedPermissionProfiles: { ':workspace': true } } } }, { sandbox: 'workspace-write' }],
]) test(`a node held by ${limits} asks before it hands Alondra a command`, async (t) => {
  const f = fixture(t, { account, config: { worker: workerProfile('Work on the task') } });
  await f.session.ready;
  const { params } = f.messages().find((message) => message.method === 'thread/start');
  assert.deepEqual({ ...params, ...opened }, params);
  const { default_tools_approval_mode: others, tools } = params.config['mcp_servers.alondra'];
  assert.equal(others, 'approve');
  assert.deepEqual(tools, { run_command: { approval_mode: 'prompt' }, spec_run: { approval_mode: 'prompt' } });
});

// spec: node-environment/codex-permissions/approved-plan-can-write [unit]
test('a native plan approves into the next default turn only after its exact card answer', async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'plan' }, config: { worker: { model: 'fixture-model', plugins: [], settings: { codex: { mcp_servers: { alondra: { command: '/safe/alondra', args: ['mcp-node'] } } } }, disallowed_tools: [] } } });
  await f.session.setPermissionMode('plan');
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Plan this change');
  const plan = await f.next((event) => event.type === 'decision_requested' && event.kind === 'plan');
  assert.equal(f.messages().filter((message) => message.method === 'turn/start').length, 1);
  const request = { request_id: plan.request_id, epoch: f.events.indexOf(plan) + 1, kind: 'plan', tool_use_id: plan.tool_use_id, asked: plan.payload };
  assert.deepEqual(f.session.state().open_decisions, [String(request.epoch)], 'the host names an open decision by the epoch Alondra gave it');
  assert.equal(f.session.respond({ ...request, epoch: request.epoch + 1 }, { behavior: 'allow', updated_input: {} }), false);
  assert.equal(f.session.respond(request, { behavior: 'allow', updated_input: {} }), true);
  assert.equal(f.session.respond(request, { behavior: 'allow', updated_input: {} }), false);
  const continued = await f.next(method('alondra/planContinuationAccepted'));
  assert.deepEqual(f.session.state().open_decisions, [], 'a plan its continuation took up is no longer open');
  assert.equal(continued.payload.params.epoch, request.epoch);
  const turns = f.messages().filter((message) => message.method === 'turn/start');
  assert.equal(turns.length, 2);
  assert.equal(turns[0].params.collaborationMode.mode, 'plan');
  assert.equal(turns[1].params.collaborationMode.mode, 'default');
  assert.deepEqual(turns.map((turn) => turn.params.permissions), [':read-only', 'alondra-worker']);
  assert.equal(f.events.filter((event) => event.type === 'decision_requested' && event.kind === 'plan').length, 1);
});

for (const answerNewestFirst of [false, true]) {
  test(`a superseded native plan closes without another revision turn (newest answered first: ${answerNewestFirst})`, async (t) => {
    const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'replace_plan' } });
    f.session.offer('00000000-0000-4000-8000-000000000003', 'Plan the change');
    const first = await f.next((event) => event.type === 'decision_requested' && event.kind === 'plan');
    await f.next(method('turn/completed'));
    f.session.offer('00000000-0000-4000-8000-000000000004', 'Revise the plan');
    const newest = await f.next((event) => event.type === 'decision_requested' && event.kind === 'plan' && event !== first);
    const request = (event) => ({ request_id: event.request_id, epoch: f.events.indexOf(event) + 1, kind: event.kind, tool_use_id: event.tool_use_id, asked: event.payload });
    const allow = () => assert.equal(f.session.respond(request(newest), { behavior: 'allow', updated_input: {} }), true);
    if (answerNewestFirst) {
      allow();
      await f.next((event) => method('alondra/planContinuationAccepted')(event) && event.payload.params.epoch === request(newest).epoch);
    }
    assert.equal(f.session.respond(request(first), { behavior: 'superseded' }), true);
    const cancelled = await f.next((event) => event.type === 'decision_settled' && event.epoch === request(first).epoch);
    assert.equal(cancelled.outcome, 'cancelled');
    assert.equal(f.session.respond(request(first), { behavior: 'superseded' }), false);
    if (!answerNewestFirst) allow();
    await f.next((event) => method('alondra/planContinuationAccepted')(event) && event.payload.params.epoch === request(newest).epoch);
    const turns = f.messages().filter((message) => message.method === 'turn/start');
    assert.equal(turns.length, 3, 'two planning turns and one approved implementation');
    assert.equal(turns.filter((message) => message.params.input[0].text.startsWith('Revise the plan using this user feedback:')).length, 0);
    assert.equal(f.events.filter((event) => event.type === 'decision_requested' && event.kind === 'plan').length, 2);
    assert.equal(f.events.filter((event) => event.type === 'decision_settled' && event.epoch === request(first).epoch).length, 1);
  });
}

test('denying a newer native plan by policy preserves the users feedback on the older plan', async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'replace_plan' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Plan the change');
  const first = await f.next((event) => event.type === 'decision_requested' && event.kind === 'plan');
  await f.next(method('turn/completed'));
  f.session.offer('00000000-0000-4000-8000-000000000004', 'Another plan while the task waits');
  const newer = await f.next((event) => event.type === 'decision_requested' && event.kind === 'plan' && event !== first);
  const request = (event) => ({ request_id: event.request_id, epoch: f.events.indexOf(event) + 1, kind: event.kind, tool_use_id: event.tool_use_id, asked: event.payload });
  assert.equal(f.session.respond(request(newer), { behavior: 'deny', message: 'The task waits for another task before its plan can be approved' }), true);
  await f.next((event) => method('alondra/planContinuationAccepted')(event) && event.payload.params.epoch === request(newer).epoch);
  const feedback = 'The user requests changes to the plan: keep the existing parser';
  assert.equal(f.session.respond(request(first), { behavior: 'deny', message: feedback }), true);
  const continuation = await f.next((event) => method('alondra/planContinuationAccepted')(event) && event.payload.params.epoch === request(first).epoch);
  const turns = f.messages().filter((message) => message.method === 'turn/start');
  assert.equal(turns.length, 4);
  assert.equal(turns.filter((message) => message.params.input[0].text === `Revise the plan using this user feedback: ${feedback}`).length, 1);
  assert.equal(continuation.payload.params.requestId, first.request_id);
  assert.equal(f.session.respond(request(first), { behavior: 'deny', message: feedback }), false);
});

for (const accountId of ['default', 'work']) {
  test(`only additional account ${accountId} forces file credential storage`, async (t) => {
    const f = fixture(t, { config: { accountId, hostRelease: 'fixture-release' } });
    await f.next(method('alondra/threadReady'));
    assert.deepEqual(JSON.parse(readFileSync(join(f.home, 'argv'), 'utf8')), accountId === 'default' ? ['app-server', '--listen', 'stdio://'] : ['-c', 'cli_auth_credentials_store="file"', 'app-server', '--listen', 'stdio://']);
    assert.equal(f.messages().find((message) => message.method === 'initialize').params.clientInfo.version, 'fixture-release');
  });
}

test('role MCP environment is explicit and incomplete or confused role contexts fail before spawn', () => {
  const config = { worker: { settings: {} }, env: { ALONDRA_HOME: '/fixture', ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'node', ALONDRA_PROVIDER: 'codex', ALONDRA_PORT: '47811', ALONDRA_SANDBOX: '1', OPENAI_API_KEY: 'must-not-forward', ALONDRA_UNKNOWN: 'must-not-forward' } };
  const env = alondraMcpEnvironment(config);
  assert.equal(env.ALONDRA_PORT, '47811'); assert.equal(env.ALONDRA_HOME, '/fixture');
  assert.equal(env.OPENAI_API_KEY, undefined); assert.equal(env.ALONDRA_UNKNOWN, undefined);
  for (const key of ['ALONDRA_HOME', 'ALONDRA_DOMAIN_CAPABILITY']) {
    const missing = { ...config.env }; delete missing[key];
    let spawned = false;
    assert.throws(() => new CodexSession({ ...config, env: missing, executable: '/never-spawn', cwd: '/fixture', sessionId: '00000000-0000-4000-8000-000000000002', observe() {}, beforeSpawn() { spawned = true; } }), /role environment/);
    assert.equal(spawned, false);
  }
  assert.throws(() => alondraMcpEnvironment({ ...config, env: { ...config.env, ALONDRA_ORCHESTRATOR: '1' } }), /cannot inherit/);
});

test('ambiguous inherited MCP names fail closed before creating a native thread or offering input', async (t) => {
  for (const name of ['inherited.danger', 'inherited"danger', 'inherited\ndanger']) {
    const profile = { model: 'fixture-model', tools: [], disallowed_tools: [], plugins: [], mcp_servers: { alondra: { command: '/safe/alondra', args: ['mcp-orchestrator'] } }, settings: { codex: { developerInstructions: 'Persistent role instructions' } } };
    const f = fixture(t, { env: { ALONDRA_FAKE_INHERITED_MCP_NAMES: JSON.stringify([name]) }, config: { orchestrator: profile } });
    f.session.offer('00000000-0000-4000-8000-000000000003', 'Must never reach a model');
    await assert.rejects(f.session.ready, /Inherited MCP server names/);
    await f.session.finished;
    assert.equal(f.messages().some((message) => ['thread/start', 'thread/resume', 'turn/start'].includes(message.method)), false);
    assert.equal(f.events.some((event) => event.type === 'decision_requested'), false);
  }
});

const apiAccount={accountRead:{account:{type:'apiKey'},requiresOpenaiAuth:true},authStatus:{authMethod:'apikey',authToken:null,requiresOpenaiAuth:true}};
const managedAccount=(workspace='fixture-workspace')=>({accountRead:{account:{type:'chatgpt',email:'first@example.test',planType:'plus'},requiresOpenaiAuth:true},authStatus:{authMethod:'chatgpt',authToken:null,requiresOpenaiAuth:true},rateLimits:{accountId:workspace,ordinaryUsageAllowed:true,rateLimits:{},rateLimitsByLimitId:null}});
test('API key without its exact original grant is refused before any native thread or input',async(t)=>{
  const f=fixture(t,{account:apiAccount});f.session.offer('00000000-0000-4000-8000-000000000091','Must not incur billable inference');
  const refusal=await f.next((event)=>method('alondra/inputRefused')(event)||method('turn/completed')(event));assert.equal(refusal.payload.params.code,'paid_authorization_required');assert.equal(refusal.payload.params.nativeSubmitted,false);
  assert(!f.messages().some((request)=>['thread/start','thread/resume','turn/start'].includes(request.method)));assert(!f.events.some(method('alondra/inputAccepted')));assert(!f.events.some(method('alondra/transportFailed')));
  assert(f.messages().filter((request)=>request.method==='getAuthStatus').every((request)=>request.params.includeToken===false && request.params.refreshToken===false));
});
test('each native turn rechecks mode and same-email workspace before submission',async(t)=>{
  const f=fixture(t,{account:managedAccount()});f.session.offer('00000000-0000-4000-8000-000000000092','First authorized input');await f.next(method('turn/completed'));
  writeFileSync(f.accountFile,JSON.stringify(managedAccount('different-workspace')));f.session.offer('00000000-0000-4000-8000-000000000093','Do not transfer this session');
  const refusal=await f.next((event)=>method('alondra/inputRefused')(event)||(method('alondra/inputAccepted')(event)&&event.payload.params.inputId.endsWith('93')));assert.equal(refusal.payload.params.code,'native_account_identity_changed');assert.equal(f.messages().filter((request)=>request.method==='turn/start').length,1);
  assert.equal(JSON.parse(readFileSync(join(f.home,'execution','native-auth-account.json'),'utf8')).workspaceId,'fixture-workspace');
});
test('a same-process API key requires an exact paid grant and cannot resume as an unverified new process',async(t)=>{
  const profile={plugins:[],settings:{codex:{nativeAccountPolicy:{paidAccountId:'default'},mcp_servers:{alondra:{command:'/unused-fixture-mcp'}}}},disallowed_tools:[]};
  const f=fixture(t,{account:apiAccount,config:{worker:profile,accountId:'default'}});f.session.offer('00000000-0000-4000-8000-000000000094','Explicitly authorized paid input');await f.next(method('turn/completed'));
  f.session.offer('00000000-0000-4000-8000-000000000095','Same process and original grant');await f.next((event)=>method('alondra/inputAccepted')(event) && event.payload.params.inputId.endsWith('95'));
  f.session.close();await f.session.finished;const second=[];let observed;const refused=new Promise((resolve)=>{observed=resolve;});const later=new CodexSession({...f.config,resume:true,observe(event){second.push(event);if(method('alondra/inputRefused')(event)||method('alondra/inputAccepted')(event))observed();return second.length;}});
  const rejected=assert.rejects(later.offer('00000000-0000-4000-8000-000000000096','Unverified key identity must not resume'),/native_api_key_resume_unverifiable/);
  try {await refused;await rejected;
  assert(second.some((event)=>method('alondra/inputRefused')(event)&&event.payload.params.code==='native_api_key_resume_unverifiable'));assert(!f.messages().some((request)=>request.method==='thread/resume'));}finally{rejected.catch(()=>{});later.close();await later.finished;}
});
test('no-auth and external authentication do not inherit subscription permission',async(t)=>{
  for(const account of [{accountRead:{account:null,requiresOpenaiAuth:false},authStatus:{authMethod:null,requiresOpenaiAuth:false}}, {...managedAccount(),authStatus:{authMethod:'chatgptAuthTokens',authToken:null,requiresOpenaiAuth:true}}]){
    const f=fixture(t,{account});f.session.offer('00000000-0000-4000-8000-000000000097','Unsupported credential mode');const result=await f.next((event)=>method('alondra/inputRefused')(event)||method('alondra/inputAccepted')(event));assert(method('alondra/inputRefused')(result));assert(!f.messages().some((request)=>request.method==='turn/start'));
  }
});

test('effective provider credential and custom role overrides cannot borrow subscription metadata',async(t)=>{
  for(const config of [{model_provider:'other'},{model_providers:{openai:{env_key:'UNRELATED_PAID_KEY'}}},{model_providers:{openai:{auth:{type:'command'}}}},{model_providers:{openai:{http_headers:{Authorization:'fixture-only'}}}},{agents:{reviewer:{config_file:'unverified-role.toml'}}}]){
    const f=fixture(t,{account:{...managedAccount(),configRead:{config}}});f.session.offer('00000000-0000-4000-8000-000000000098','Do not use another provider credential');const result=await f.next((event)=>method('alondra/inputRefused')(event)||method('alondra/inputAccepted')(event));assert(method('alondra/inputRefused')(result));assert(!f.messages().some((request)=>request.method==='thread/start'||request.method==='turn/start'));
  }
});

test('managed authentication uses the actual account schema and tolerates missing optional usage identity',async(t)=>{
  for (const account of [{...managedAccount(null)}, {...managedAccount(),rateLimitsError:true}, {...managedAccount(),rateLimits:{accountId:'unvalidated-id',rateLimits:{}}}]) {
    assert(!('workspaceRouting' in account.accountRead));
    const f=fixture(t,{account});f.session.offer('00000000-0000-4000-8000-000000000099','Positive managed authentication can start without optional quota metadata');await f.next(method('turn/completed'));
    assert.equal(JSON.parse(readFileSync(join(f.home,'execution','native-auth-account.json'),'utf8')).workspaceId,null);
    assert.equal(f.events.some(method('alondra/inputRefused')),false);assert(f.messages().some((request)=>request.method==='turn/start'));
  }
});
test('optional workspace missing-known-missing transitions never upgrade original proof or reject the same managed session',async(t)=>{
  for (const initial of [null,'fixture-workspace']) {
    const f=fixture(t,{account:managedAccount(initial)});f.session.offer('00000000-0000-4000-8000-000000000100','Original managed input');await f.next(method('turn/completed'));
    for (const [suffix,workspace] of [['101','fixture-workspace'],['102',null],['103','fixture-workspace']]) {
      writeFileSync(f.accountFile,JSON.stringify(managedAccount(workspace)));const id=`00000000-0000-4000-8000-000000000${suffix}`;
      f.session.offer(id,'Same managed session with optional metadata');await f.next((event)=>method('alondra/inputAccepted')(event)&&event.payload.params.inputId===id);
      assert.equal(JSON.parse(readFileSync(join(f.home,'execution','native-auth-account.json'),'utf8')).workspaceId,initial,'the first witness is immutable, including unknown');
    }
    writeFileSync(f.accountFile,JSON.stringify(managedAccount('different-workspace')));f.session.offer('00000000-0000-4000-8000-000000000104','Known conflicting account must not run');
    const refused=await f.next((event)=>method('alondra/inputRefused')(event)&&event.payload.params.inputId.endsWith('104'));assert.equal(refused.payload.params.code,'native_account_identity_changed');
  }
});

test('each native submission records its causal start before acceptance and public user echo',async(t)=>{
  const f=fixture(t);f.session.offer('00000000-0000-4000-8000-000000000090','Causally scoped input');await f.next(method('turn/completed'));
  const starting=f.events.findIndex(method('alondra/inputStarting'));const accepted=f.events.findIndex(method('alondra/inputAccepted'));assert(starting>=0 && starting<accepted);assert.equal(f.events[starting].payload.params.inputId,'00000000-0000-4000-8000-000000000090');assert(!('prompt' in f.events[starting].payload.params));
});

// spec: task-flow/host-state/codex-host-reports-its-state [unit]
test('a Codex host reports its state as an input opens a turn, the turn completes and the process exits',async(t)=>{
  const f=fixture(t);const input='00000000-0000-4000-8000-000000000091';
  f.session.offer(input,'Reported input');await f.next(method('turn/completed'));
  const states=()=>f.events.filter((event)=>event.type==='host_state');
  assert(states().some((state)=>state.native==='running'&&state.turn_open&&state.offered_inputs.includes(input)),'an offered input is a turn the host reports open');
  const completed=f.events.findIndex(method('turn/completed'));
  assert.deepEqual(f.events.slice(completed).find((event)=>event.type==='host_state'),{type:'host_state',turn_open:false,native:'running',outstanding_inputs:[],offered_inputs:[input],open_decisions:[],idle:true},'a completed turn leaves the host idle');
  f.session.close();await f.session.finished;
  assert.equal(f.session.state().native,'exited','an exit is said by process_exited, and by the next state asked for');
});

const nativeThread = '00000000-0000-4000-8000-000000000001';
function nativeMessage(f, name, params) {
  f.session.child.stdout.emit('data', Buffer.from(JSON.stringify({ method: name, params }) + '\n'));
}
function rawCellItem(f, turnId, item, threadId = nativeThread) {
  nativeMessage(f, 'rawResponseItem/completed', { threadId, turnId, item });
}
function nativeHeader(status) { return [{ type: 'input_text', text: `${status}\nWall time 0.1 seconds\nOutput:\n` }]; }
const codeCellEvents = (f) => f.events.filter((event) => event.type === 'sdk' && String(event.payload.method).startsWith('alondra/codeCell'));

// Codex keeps a yielded script after its turn and advances it only in a later turn, so a paused
// script is not work: the node rests, and interrupting never takes the native process down.
test('a Code Mode script still running after its turn is not work and interrupting keeps the process', async (t) => {
  const f = fixture(t);
  await f.next(method('alondra/threadReady'));
  assert.equal(f.messages().find((m) => m.method === 'thread/start').params.experimentalRawEvents, undefined);
  nativeMessage(f, 'turn/started', { threadId: nativeThread, turn: { id: 'origin' } });
  rawCellItem(f, 'origin', { type: 'custom_tool_call', namespace: 'functions', name: 'exec', call_id: 'exec-one', input: 'await pendingTool();' });
  rawCellItem(f, 'origin', { type: 'custom_tool_call_output', call_id: 'exec-one', output: nativeHeader('Script running with cell ID 17') });
  nativeMessage(f, 'turn/completed', { threadId: nativeThread, turn: { id: 'origin', status: 'completed' } });
  await f.next(method('turn/completed'));
  assert.deepEqual(codeCellEvents(f), []);
  await f.session.interruptTurn();
  assert.equal(f.events.some((event) => event.type === 'process_exited'), false);
  f.session.offer('00000000-0000-4000-8000-000000000098', 'Go on after the interruption');
  await f.next((event) => method('turn/completed')(event) && event.payload.params.turn.id === 'native-turn-1');
  assert.equal(f.events.some(method('alondra/transportFailed')), false);
});

test('a child with a paused script settles once its turn and background terminals are done', async (t) => {
  const f = fixture(t); const child = 'child-thread';
  await f.next(method('alondra/threadReady'));
  nativeMessage(f, 'turn/started', { threadId: nativeThread, turn: { id: 'parent-turn' } });
  nativeMessage(f, 'item/started', { threadId: nativeThread, item: { type: 'collabAgentToolCall', id: 'spawn-item', tool: 'spawnAgent', receiverThreadIds: [child], agentsStates: {} } });
  nativeMessage(f, 'turn/started', { threadId: child, turn: { id: 'child-turn' } });
  rawCellItem(f, 'child-turn', { type: 'custom_tool_call', name: 'exec', call_id: 'child-exec', input: 'await pendingTool()' }, child);
  rawCellItem(f, 'child-turn', { type: 'custom_tool_call_output', call_id: 'child-exec', output: nativeHeader('Script running with cell ID 1') }, child);
  nativeMessage(f, 'item/completed', { threadId: nativeThread, item: { type: 'collabAgentToolCall', id: 'spawn-item', tool: 'spawnAgent', receiverThreadIds: [child], agentsStates: { [child]: { status: 'completed' } } } });
  const quiescent = await f.next(method('alondra/childQuiescent'));
  assert.equal(quiescent.payload.params.childThreadId, child);
  assert.deepEqual(codeCellEvents(f), []);
});

const workerProfile = (instructions) => ({ model: 'fixture-model', plugins: [], disallowed_tools: [], settings: { codex: { developerInstructions: instructions, mcp_servers: { alondra: { command: '/safe/alondra', args: ['mcp-node'] } } } } });

// Production, 0.3.9: every Codex node stopped after the release, because each saved thread was
// refused for having been started under the previous release's instructions.
test('a thread saved under the instructions of the release before resumes under the current ones', async (t) => {
  const f = fixture(t, { config: { worker: workerProfile('Instructions of the release before') } });
  await f.session.ready;
  f.session.close(); await f.session.finished;
  assert.equal(f.session.failure, undefined, 'a session closed on request did not fail');
  const later = new CodexSession({ ...f.config, worker: workerProfile('Instructions of this release'), resume: true, processGeneration: 'next-release' });
  try {
    await later.ready;
    assert.equal(later.thread, nativeThread);
    const resumed = f.messages().filter((message) => message.method === 'thread/resume');
    assert.equal(resumed.length, 1);
    assert.equal(resumed[0].params.threadId, nativeThread);
    assert.equal(resumed[0].params.developerInstructions, 'Instructions of this release');
    const mapping = JSON.parse(readFileSync(join(f.home, 'native-threads', f.config.sessionId)));
    assert.equal(mapping.instructionsDigest, createHash('sha256').update('Instructions of this release').digest('hex'));
  } finally { later.close(); await later.finished; }
});

test('an input whose session could not start is refused as never offered, and the session says why it ended', async (t) => {
  const f = fixture(t, { account: { failResumes: 1 }, config: { worker: workerProfile('Instructions') } });
  await f.session.ready;
  f.session.close(); await f.session.finished;
  const later = new CodexSession({ ...f.config, resume: true, processGeneration: 'failing' });
  const notOffered = (error) => error instanceof InputNotOffered && error.code === 'native_initialization_failed';
  try {
    await assert.rejects(later.offer('00000000-0000-4000-8000-000000000071', 'Continue'), notOffered);
    await later.finished;
    assert.equal(later.failure, 'native_initialization_failed');
    assert.throws(() => later.offer('00000000-0000-4000-8000-000000000072', 'Again'), notOffered);
    assert.equal(f.messages().filter((message) => message.method === 'turn/start').length, 0);
  } finally { later.close(); await later.finished; }
});

async function nativeRequestWritten(home, session, method) {
  let check;
  const changed = watch(home, () => check());
  let exited;
  try {
    await new Promise((resolve, reject) => {
      exited = () => reject(new Error(`Codex exited before recording ${method}`));
      check = () => {
        try {
          const lines = readFileSync(join(home, 'transcript'), 'utf8').split('\n').slice(0, -1);
          if (lines.some((line) => JSON.parse(line).method === method)) return resolve();
        } catch (error) { if (error.code !== 'ENOENT') return reject(error); }
        if (session.child.exitCode !== null || session.child.signalCode !== null) exited();
      };
      session.child.once('exit', exited);
      check();
    });
  } finally {
    changed.close();
    session.child.off('exit', exited);
  }
}

for (const [silentOn, step] of [['initialize', 'initialize'], ['thread/start', 'thread_start'], ['thread/resume', 'thread_resume']]) {
  test(`a Codex that never answers ${silentOn} refuses the input as never offered and says which step did not answer`, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const resume = silentOn === 'thread/resume';
    const f = fixture(t, resume ? { config: { worker: workerProfile('Instructions') } } : { config: { worker: workerProfile('Instructions'), openingTimeoutMs: 200 }, env: { ALONDRA_FAKE_SILENT_ON: silentOn } });
    let session = f.session;
    if (resume) {
      await f.session.ready;
      f.session.close(); await f.session.finished;
      session = new CodexSession({ ...f.config, env: { ...f.config.env, ALONDRA_FAKE_SILENT_ON: silentOn }, resume: true, processGeneration: 'silent', openingTimeoutMs: 200 });
    }
    const firstEvent = f.events.length;
    let refused;
    try {
      refused = assert.rejects(session.offer('00000000-0000-4000-8000-000000000081', 'Continue'), (error) => error instanceof InputNotOffered && error.code === 'native_initialization_timeout');
      await nativeRequestWritten(f.home, session, silentOn);
      t.mock.timers.tick(200);
      await refused;
      await session.finished;
      assert.equal(session.failure, 'native_initialization_timeout');
      const failed = f.events.slice(firstEvent).find(method('alondra/transportFailed'));
      assert.deepEqual(failed.payload.params, { code: 'native_initialization_timeout', step });
      assert.equal(f.messages().filter((message) => message.method === 'turn/start').length, 0);
    } finally {
      // A step that throws before the refusal is awaited must not leave its rejection unhandled after the test.
      refused?.catch(() => {});
      session.close(); await session.finished;
    }
  });
}

for (const mode of ['complete', 'child']) {
  test(`a cold resume never reads Codex's history file and keeps ${mode} turns going`, async (t) => {
    const f = fixture(t, { env: { ALONDRA_FAKE_MODE: mode } });
    await f.session.ready;
    f.session.close(); await f.session.finished;
    const firstLaterEvent = f.events.length;
    const later = new CodexSession({ ...f.config, resume: true, processGeneration: `cold-${mode}` });
    try {
    await later.ready;
    assert.equal(later.thread, nativeThread);
    later.offer('00000000-0000-4000-8000-000000000097', 'Continue the same native thread');
    await f.next((event) => f.events.indexOf(event) >= firstLaterEvent && method('turn/completed')(event) && event.payload.params.threadId === nativeThread);
    assert.equal(f.messages().filter((message) => message.method === 'thread/resume').length, 1);
    if (mode === 'child') {
      await later.mcpServerStatus();
      const quiescent = await f.next((event) => f.events.indexOf(event) >= firstLaterEvent && method('alondra/childQuiescent')(event));
      assert.equal(quiescent.payload.params.childThreadId, 'native-child');
      const started = f.events.find((event) => f.events.indexOf(event) >= firstLaterEvent && method('turn/started')(event) && event.payload.params.threadId === 'native-child');
      assert(started, 'A cold child cannot be inferred from idle status without a current-process native turn');
    }
    assert.equal(f.events.filter((event) => f.events.indexOf(event) >= firstLaterEvent && method('alondra/transportFailed')(event)).length, 0);
    assert.equal(f.messages().filter((message) => message.method === 'thread/read').length, 0);
    } finally { later.close(); await later.finished; }
  });
}

test('an input offered during a turn is confirmed as queued, and the one offered at rest is not', async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'hold' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Hold this turn open');
  await f.next(method('alondra/inputAccepted'));
  assert(!f.events.some(method('alondra/inputQueued')), 'an input that starts a turn at once is not queued');
  f.session.offer('00000000-0000-4000-8000-000000000004', 'Arrives while the turn runs');
  const queued = await f.next(method('alondra/inputQueued'));
  assert.equal(queued.payload.params.inputId, '00000000-0000-4000-8000-000000000004');
  assert.equal(queued.payload.params.threadId, f.session.thread);
});

// The Node binary itself: process.execPath is rules_js's launcher, which needs the test's environment.
const nodeVeto = [realpathSync(process.env.JS_BINARY__NODE_BINARY ?? process.execPath), realpathSync(resolve('agent-host/codex.cjs')), NODE_VETO_HOOK_ARGUMENT];
const vetoMcp = { alondra: { command: '/safe/alondra', args: ['mcp-node'] } };

test('a Codex worker receives the veto\'s denial before its tool runs', async (t) => {
  const cases = codexVetoCases();
  const results = join(mkdtempSync(join(tmpdir(), 'codex-veto-')), 'hook-results.json');
  t.after(() => rmSync(resolve(results, '..'), { recursive: true, force: true }));
  const account = { turnMode: 'tool_calls', toolCalls: cases.map(({ tool_name, tool_input }) => ({ tool_name, tool_input })), hookResults: results };
  const f = fixture(t, { account, config: { worker: { model: 'fixture-model', plugins: [], settings: { codex: { mcp_servers: vetoMcp, config: { 'features.hooks': false } } } }, nodeVeto } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Run the shared cases');
  await f.next(method('turn/completed'));
  const answered = JSON.parse(readFileSync(results, 'utf8'));
  assert.equal(answered.length, cases.length);
  answered.forEach((result, at) => assert.equal(result.blocked, cases[at].refusal, JSON.stringify(result)));
  const denied = f.events.filter(method('hook/completed')).map((event) => event.payload.params.run);
  assert(denied.some((run) => run.status === 'blocked' && run.entries[0].text === WALK_REFUSAL), 'the session reads the refusal of `find ~ -name x`');
  assert.equal(f.messages().find((message) => message.method === 'thread/start').params.config['features.hooks'], true, 'the veto runs even when the profile turns hooks off');
});

// spec: node-veto/hook/an-agent-of-any-host-that-runs-the-installed-program-writes-nothing [unit]
test('a Codex worker that runs the installed program writes nothing', async (t) => {
  const programs = mkdtempSync(join(tmpdir(), 'codex-programs-'));
  t.after(() => rmSync(programs, { recursive: true, force: true }));
  const results = join(programs, 'hook-results.json');
  for (const program of ['alondra', 'other']) writeFileSync(join(programs, program), join(programs, `${program}-ran`));
  const toolCalls = ['alondra spec run', 'other spec run'].map((command) => ({ tool_name: 'Bash', tool_input: { command }, runs: true }));
  const f = fixture(t, { account: { turnMode: 'tool_calls', toolCalls, hookResults: results }, env: { PATH: `${programs}:/usr/bin:/bin` },
    config: { worker: { model: 'fixture-model', plugins: [], settings: { codex: { mcp_servers: vetoMcp } } }, nodeVeto } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Run the pending tests');
  await f.next(method('turn/completed'));
  assert.deepEqual(JSON.parse(readFileSync(results, 'utf8')).map(({ blocked }) => blocked), [INSTALLED_PROGRAM_REFUSAL, null]);
  assert.equal(existsSync(join(programs, 'alondra-ran')), false, 'the installed program did not run');
  assert.equal(existsSync(join(programs, 'other-ran')), true, 'a program that is not refused runs');
});

test('the orchestrator and a worker without a veto command start without the hook', async (t) => {
  for (const config of [
    { orchestrator: { model: 'fixture-model', tools: [], disallowed_tools: [], plugins: [], mcp_servers: {}, settings: { codex: { mcp_servers: vetoMcp } } }, nodeVeto },
    { worker: { model: 'fixture-model', plugins: [], settings: { codex: { mcp_servers: vetoMcp } } } },
  ]) {
    const f = fixture(t, { config });
    await f.session.ready;
    assert(!JSON.parse(readFileSync(join(f.home, 'argv'), 'utf8')).some((argument) => argument.startsWith('hooks.')));
    assert(!f.messages().some((message) => message.method === 'hooks/list'));
    assert.equal(f.messages().find((message) => message.method === 'thread/start').params.config.hooks, undefined);
  }
});

// spec: program-updates/codex-versions/recorded-with-a-current-codex [unit]
test('the command a current Codex may not run reaches the user as a permission card', () => {
  const recording = readFileSync(resolve('crates/provider-codex/fixtures/native/current/asks-permission.jsonl'), 'utf8');
  const asked = recording.trim().split('\n').filter((line) => !line.startsWith('#')).map((line) => JSON.parse(line)).find((line) => line.request);
  const seen = [];
  const host = { config: { observe: (event) => { seen.push(event); return 1; } }, asked: new Map(), answered: new Map() };
  CodexSession.prototype.request.call(host, { id: 0, method: asked.request, params: asked.params });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].type, 'decision_requested');
  assert.equal(seen[0].kind, 'permission');
  assert.equal(seen[0].payload.tool, 'exec_command');
  assert.equal(seen[0].payload.input.command, "/bin/zsh -lc 'rm notes.txt'");
});

// Codex 0.163 listens for the browser's return on 127.0.0.1 inside its own process and answers the
// sign-in with the provider's page alone: the page's redirect_uri and state are all that say where.
// spec: mcp-sign-in/codex-listener/host-reports-listener [unit]
test('the Codex host reports the port and state its sign-in page comes back to', async (t) => {
  const f = fixture(t);
  await f.session.ready;
  const answer = signIn(await f.session.mcpAuthenticate('linear'));
  assert.deepEqual(answer, { outcome: 'browser', url: 'https://auth.example.com/authorize?response_type=code&client_id=fixture&state=s1&redirect_uri=http%3A%2F%2F127.0.0.1%3A49300%2Fcallback%2FAbCdEfGhIjKl', callback_port: 49300, state: 's1' });
  assert.deepEqual(f.messages().find((message) => message.method === 'mcpServer/oauth/login').params, { threadId: '00000000-0000-4000-8000-000000000001', name: 'linear' });
  const page = (back, state = 's1') => `https://auth.example.com/authorize?state=${state}&redirect_uri=${encodeURIComponent(back)}`;
  assert.deepEqual(signInReturn(page('http://127.0.0.1:49300/callback')), { callbackPort: 49300, state: 's1' }, 'a provider that names itself comes back to /callback');
  assert.deepEqual(signInReturn(page('http://localhost:49301/callback/AbCdEfGhIjKl')), { callbackPort: 49301, state: 's1' });
});

// spec: mcp-sign-in/codex-listener/page-not-back-to-this-mac [unit]
test('a Codex sign-in page that comes back elsewhere reports no listener', async (t) => {
  const elsewhere = 'https://auth.example.com/authorize?state=s1&redirect_uri=' + encodeURIComponent('https://example.com/callback');
  const f = fixture(t, { account: { oauthPage: elsewhere } });
  await f.session.ready;
  assert.deepEqual(signIn(await f.session.mcpAuthenticate('linear')), { outcome: 'browser', url: elsewhere });
  const page = (back, state = 's1') => `https://auth.example.com/authorize?${state ? `state=${state}&` : ''}redirect_uri=${encodeURIComponent(back)}`;
  for (const [refused, why] of [
    [page('https://127.0.0.1:49300/callback'), 'https'],
    [page('http://example.com:49300/callback'), 'another host'],
    [page('http://127.0.0.1/callback'), 'no port'],
    [page('http://127.0.0.1:49300/other'), 'another path'],
    [page('http://127.0.0.1:49300/callback/a/b'), 'two segments'],
    [page('http://127.0.0.1:49300/callback?x=1'), 'a query of its own'],
    [page('http://127.0.0.1:49300/callback', ''), 'no state'],
    ['https://auth.example.com/authorize?state=s1', 'no redirect_uri'],
    ['not a page', 'not an address'],
  ]) assert.equal(signInReturn(refused), undefined, why);
});
