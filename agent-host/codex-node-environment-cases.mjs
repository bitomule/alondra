import assert from 'node:assert/strict';
import { tmpdir } from 'node:os';
import test from 'node:test';
import { CodexSession } from './codex-session.js';
import { fixture, method, workerProfile } from './codex-session-fixture.mjs';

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
