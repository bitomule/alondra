// implements: antigravity-nodes
import assert from 'node:assert/strict';
import test from 'node:test';
import { input, method, fixture, prompts } from './antigravity-session-fixture.mjs';

// spec: antigravity-nodes/nodes/turn-through-host-and-agy [unit]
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

// spec: antigravity-nodes/nodes/dead-agy-resumes-the-session [unit]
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
