// implements: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost
import assert from 'node:assert/strict';
import { chmodSync, closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { createConnection } from 'node:net';
import { createInterface } from 'node:readline';
import { tmpdir } from 'node:os';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { once } from 'node:events';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { ANTIGRAVITY_VERSION } from './antigravity-session.js';
import { Channel } from './channel.js';
import { PROTOCOL_VERSION } from './frame.js';
import { ownerProof } from './ownership.js';
import { FAKE, NODE, MCP_COMMAND, SESSION, input, method, notOffered, fixture, request, responseTo, prompts, lines, namedAssumptions, testAt } from './antigravity-session-fixture.mjs';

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
// spec: antigravity-nodes/nodes/interrupt-cancels-the-prompt [unit]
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

// spec: antigravity-sessions/sessions/force-stop-ends-agys-group [unit]
// spec: antigravity-nodes/nodes/force-stop-ends-host-and-agy [unit]
test('a force stop sent to the host ends agy and a process it started that ignores SIGTERM', { timeout: 60000 }, async (t) => {
  // assumption: a process agy starts stays in agy's process group.
  const named = namedAssumptions(testAt(fileURLToPath(import.meta.url), Number(/:(\d+):\d+\)?$/.exec(new Error().stack.split('\n')[1])[1])));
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
