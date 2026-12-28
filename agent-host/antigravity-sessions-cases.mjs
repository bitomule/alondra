import assert from 'node:assert/strict';
import { chmodSync, existsSync, readFileSync, statSync } from 'node:fs';
import { once } from 'node:events';
import { join } from 'node:path';
import test from 'node:test';
import { SESSION, input, method, notOffered, fixture, request, responseTo, prompts } from './antigravity-session-fixture.mjs';

// spec: antigravity-sessions/sessions/signed-out-resume-refused [unit]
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

// spec: antigravity-sessions/sessions/later-host-resumes [unit]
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

// spec: antigravity-sessions/sessions/not-resumed-elsewhere [unit]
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

// spec: antigravity-sessions/sessions/kept-once-instructions-sent [unit]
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

// spec: antigravity-sessions/sessions/interrupt-cancels-the-turn [unit]
// spec: antigravity-permissions/permissions/interrupt-cancels-pending-request [unit]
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

// spec: antigravity-sessions/sessions/force-stop-kills-agy [unit]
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

// spec: antigravity-sessions/sessions/agy-dies-mid-turn [unit]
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

// spec: antigravity-sessions/sessions/prompt-error-keeps-no-text [unit]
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

// spec: antigravity-sessions/sessions/stored-file-must-be-private [unit]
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
