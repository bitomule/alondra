import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, readdirSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { EDIT_NOTICE_HOOK_ARGUMENT } from './edit-notice.js';
import { ROOT, NODE, input, method, fixture, request, prompts } from './antigravity-session-fixture.mjs';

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

// spec: edit-notice/providers/antigravity-system-account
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

// spec: edit-notice/providers/antigravity-next-step
// spec: edit-notice/providers/antigravity-hooks-kept
// spec: clash-notice/notice/the-notice-reaches-the-agent-of-each-provider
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
