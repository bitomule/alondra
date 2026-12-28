import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { confinedBySandbox } from './antigravity-session.js';
import { ROOT, input, method, fixture, request, responseTo, answered } from './antigravity-session-fixture.mjs';

// spec: antigravity-sandbox/sandbox/agy-starts-in-its-sandbox [unit]
for (const [mode, named, argv] of [['default', false, ['acp', '--sandbox']], ['plan', false, ['acp', '--sandbox']], ['dontAsk', true, ['acp', '--gemini-dir', '/Users/ana/.alondra/provider-accounts/antigravity/work', '--sandbox']]]) {
  test(`a node in ${mode} starts agy in its sandbox and never skips permissions`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { settings: { ...(mode === 'default' ? {} : { initial_mode: mode }), ...(named ? { account_folder: '/Users/ana/.alondra/provider-accounts/antigravity/work' } : {}) }, config: named ? { accountId: 'work' } : {} });
    await f.next(method('alondra/sessionReady'));
    const [start] = f.starts();
    assert.deepEqual(start.argv, argv);
    assert.equal(start.argv.includes('--dangerously-skip-permissions'), false);
  });
}

// spec: antigravity-sandbox/sandbox/default-mode-is-accept-edits [unit]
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

// spec: antigravity-sandbox/sandbox/sandboxed-command-runs-without-a-card [unit]
test('a command that stays in the sandbox runs without a card, and one that leaves it or does not say is asked', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `run_command` whose `BypassSandbox` is false.
  const { byHost } = await answered(t, [{ command: 'make test', bypass: false }, { command: 'make test', bypass: true }, { command: 'make test', bypass: null }, { command: 'make test', bypass: 'false' }]);
  assert.deepEqual(byHost, ['allow', 'decision', 'decision', 'decision']);
});

// spec: antigravity-sandbox/sandbox/file-inside-the-worktree-runs-without-a-card [unit]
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

// spec: antigravity-sandbox/sandbox/file-inside-the-worktree-runs-without-a-card [unit]
// spec: antigravity-sandbox/sandbox/file-outside-asks-with-its-path [unit]
test('an edit inside the working folder runs without a card, and one outside reaches the user with its path', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `write_file` of a file inside its working folder while in `accept-edits`.
  // assumption: agy completes an allowed call of a tool other than `run_command`, `call_mcp_tool` and `read_file` with its output as text in `rawOutput` and again as text content.
  const { byHost, decisions } = await answered(t, (home) => [{ file: { path: join(home, 'src', 'main.rs') } }, { file: { path: '/Users/ana/notes/todo.md' } }]);
  assert.deepEqual(byHost, ['allow', 'decision']);
  assert.equal(decisions[0].kind, 'permission');
  assert.equal(decisions[0].payload.tool, 'write_file');
  assert.equal(decisions[0].payload.input.file_path, '/Users/ana/notes/todo.md');
});

// spec: antigravity-sandbox/sandbox/own-tools-through-call-mcp-tool [unit]
// spec: antigravity-permissions/permissions/own-tools-never-ask-the-user [unit]
test('Alondra\'s tools, called through call_mcp_tool naming the server alondra, run without a card; any other server is asked', { timeout: 30000 }, async (t) => {
  const { byHost } = await answered(t, [{ mcp: { server: 'alondra', tool: 'present_result' } }, { mcp: { server: 'alondra-other', tool: 'present_result' } }, { mcp: { server: 'postgres', tool: 'present_result' } }, { mcp: { tool: 'present_result' } }]);
  assert.deepEqual(byHost, ['allow', 'decision', 'decision', 'decision']);
  const without = await answered(t, [{ mcp: { server: 'alondra', tool: 'ask' } }], { env: { ALONDRA_FAKE_AGY_MODES: 'default,plan' } });
  assert.deepEqual(without.byHost, ['allow'], 'whatever modes agy offers');
});

// spec: antigravity-sandbox/sandbox/leaving-the-sandbox-asks-the-user [unit]
// spec: antigravity-permissions/permissions/request-becomes-a-permission [unit]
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

// spec: antigravity-sandbox/sandbox/dont-ask-denies-leaving-the-sandbox [unit]
test('in dontAsk, the sandbox and Alondra\'s tools run and leaving the sandbox is denied, all without a card', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `run_command` whose `BypassSandbox` is false.
  const { byHost, decisions } = await answered(t, [{ command: 'make test', bypass: false }, { command: 'make test', bypass: true }, { mcp: { server: 'alondra', tool: 'present_result' } }], { mode: 'dontAsk' });
  assert.deepEqual(byHost, ['allow', 'deny', 'allow']);
  assert.equal(decisions.length, 0);
});

// spec: antigravity-sandbox/sandbox/plan-mode-asks-everything [unit]
// spec: antigravity-permissions/permissions/own-tools-asked-in-plan-mode [unit]
test('in plan mode every request is asked, even a sandboxed command or Alondra\'s own tool', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a `run_command` whose `BypassSandbox` is false.
  const { byHost, modes } = await answered(t, [{ command: 'make test', bypass: false }, { mcp: { server: 'alondra', tool: 'present_result' } }], { mode: 'plan' });
  assert.deepEqual(byHost, ['decision', 'decision']);
  assert.deepEqual(modes, ['plan']);
});
