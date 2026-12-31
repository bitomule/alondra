// implements: session-recovery
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { closeSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { open } from 'node:fs/promises';
import { createConnection } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { Channel } from './channel.js';
import { CODEX_VERSION } from './codex-session.js';
import { parsePayload, PROTOCOL_VERSION } from './frame.js';
import { ownerProof } from './ownership.js';

// Prints `ready` once it has subscribed to the exit of every PID it was given, and ends when all have exited.
const EXIT_WATCHER = `import os,select,sys
pids=[int(p) for p in sys.argv[1:]]
pending=set(pids)
if hasattr(select,'kqueue'):
    q=select.kqueue()
    q.control([select.kevent(p,filter=select.KQ_FILTER_PROC,flags=select.KQ_EV_ADD|select.KQ_EV_ONESHOT,fflags=select.KQ_NOTE_EXIT) for p in pids],0,None)
    print("ready",flush=True)
    while pending:
        for event in q.control(None,len(pending),None): pending.discard(event.ident)
else:
    watched={os.pidfd_open(p):p for p in pids}
    q=select.poll()
    for fd in watched: q.register(fd,select.POLLIN)
    print("ready",flush=True)
    while pending:
        for fd,_ in q.poll():
            q.unregister(fd)
            pending.discard(watched[fd])
`;

// A command's deadline is generous: only the host's own inactivity timers are the subject here, and a
// slow machine must never make the owner's commands late.
const COMMAND_DEADLINE_MS = 3_600_000;

/**
 * Drives an adopted Codex host whose native ends. `artifactName` is the production bundle, whose
 * inactivity timers run on the real clock, or a fixture that mocks `setTimeout` and serves an
 * explicit clock on its `clock` socket (`mockClock`): its deadlines pass only when the test ticks.
 */
export async function failedAdoptedHost(t, artifactName = 'codex.cjs', { cleanupProof = false, normal = false, acknowledge = false, progress = false, expire = false } = {}) {
  const mockClock = progress || expire || artifactName === 'codex-ack-progress-fixture.mjs';
  const root = mkdtempSync(join(realpathSync(tmpdir()), 'acf-'));
  const artifact = realpathSync(resolve('agent-host', artifactName));
  const executable = realpathSync(process.env.JS_BINARY__NODE_BINARY);
  const hash = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
  const fence = { profile_id: 'default', account_id: 'account-test', data_epoch: 'epoch-test', host_id: 'host-test' };
  const execution = { task_id: 'task-test', agent_id: 'agent-test', conversation_id: 'conversation-test', process_instance_id: 'process-test', generation: 7 };
  const descendantFile = join(root, 'descendant');
  const config = {
    state_dir: root, ownership_path: join(root, 'host.lock'), socket_path: join(root, 's'),
    host_instance_id: 'native-exit-fixture', control_secret: randomBytes(32).toString('hex'), fence, execution,
    manifest: { mode: 'node_bundle', artifact_path: artifact, host_release: 'native-exit-fixture', host_sha256: hash(artifact), executable_sha256: hash(executable), sdk_version: CODEX_VERSION },
    native: { session_id: '00000000-0000-4000-8000-000000000010', executable: realpathSync(resolve('agent-host/fake-codex.py')), cwd: root,
      env: { HOME: root, PATH: '/usr/bin:/bin', ALONDRA_HOME: root, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'codex', ALONDRA_FAKE_MODE: 'idle_with_descendant', ...(mockClock ? { ALONDRA_FAKE_DESCENDANT_QUIET: '1' } : {}), ALONDRA_FAKE_DESCENDANT: descendantFile, ALONDRA_FAKE_ACCOUNT_FILE: join(root, 'account.json') } },
  };
  writeFileSync(config.ownership_path, JSON.stringify(config), { mode: 0o600 });
  writeFileSync(join(root, 'account.json'), JSON.stringify(normal ? {} : { exitMcp: true }));
  const descriptor = openSync(config.ownership_path, 'r');
  // The actual bundle runs in its own group, as OwnedHost launches it in production.
  const child = spawn(executable, [artifact], { cwd: root, env: { HOME: root, PATH: '/usr/bin:/bin' }, detached: true, stdio: [descriptor, 'pipe', 'pipe'] });
  closeSync(descriptor);
  const exited = once(child, 'exit');
  let stderr = ''; child.stderr.on('data', (bytes) => { stderr = (stderr + bytes).slice(-16384); });
  let socket; let descendant; let watcher; let watched; let clock;
  t.after(async () => {
    try {
      socket?.destroy(); clock?.destroy();
      if (child.exitCode === null && child.signalCode === null) process.kill(-child.pid, 'SIGKILL');
      await exited;
      if (!descendant) { try { descendant = JSON.parse(readFileSync(descendantFile, 'utf8')); } catch (error) { if (error.code !== 'ENOENT') throw error; } }
      if (descendant) { try { process.kill(descendant, 'SIGKILL'); } catch (error) { if (error.code !== 'ESRCH') throw error; } }
      if (watcher && watcher.exitCode === null && watcher.signalCode === null) watcher.kill('SIGKILL');
      if (watched) await watched;
    } finally { rmSync(root, { recursive: true, force: true }); }
  });
  const ready = createInterface({ input: child.stdout });
  const [hint] = await Promise.race([once(ready, 'line'), exited.then(() => { throw new Error(stderr); })]);
  assert.equal(hint, 'Alondra host: socket listening'); ready.close();
  async function own(generation) {
    socket = createConnection(config.socket_path);
    const frames = []; const waits = [];
    const channel = new Channel(socket, (frame) => {
      frames.push(frame);
      for (let i = waits.length - 1; i >= 0; i--) if (waits[i].predicate(frame)) waits.splice(i, 1)[0].resolve(frame);
    }, () => {});
    socket.once('close', () => { for (const waiter of waits.splice(0)) waiter.reject(new Error('Owner lane closed')); });
    const next = (predicate) => frames.find(predicate) ? Promise.resolve(frames.find(predicate)) : new Promise((resolve, reject) => waits.push({ predicate, resolve, reject }));
    const send = (body) => channel.write({ protocol_version: PROTOCOL_VERSION, body });
    const challenge = (await next((frame) => frame.body.type === 'challenge')).body;
    const attach = { type: 'attach', fence, execution, host_instance_id: config.host_instance_id, nonce: challenge.nonce, owner_generation: generation, host_release: config.manifest.host_release, host_sha256: config.manifest.host_sha256, executable_sha256: config.manifest.executable_sha256, sdk_version: CODEX_VERSION };
    attach.proof = ownerProof(Buffer.from(config.control_secret, 'hex'), attach);
    await send(attach); await next((frame) => frame.body.type === 'attached');
    return { send, next };
  }
  const first = await own(1);
  await first.send({ type: 'command', fence, execution, command_id: 'start-fixture', deadline_ms: Date.now() + COMMAND_DEADLINE_MS, action: { type: 'start', cwd: root, input_id: '00000000-0000-4000-8000-000000000002', prompt: 'Rest with a command still alive' } });
  await first.next((frame) => frame.body.type === 'event' && frame.body.observation.type === 'sdk' && frame.body.observation.payload.method === 'turn/completed');
  descendant = JSON.parse(readFileSync(descendantFile, 'utf8'));
  socket.destroy();
  const adopted = await own(2);
  // Subscribe before triggering exit; NOTE_EXIT detects zombies too and does not reap them.
  const script = EXIT_WATCHER;
  watcher = spawn('/usr/bin/python3', ['-c', script, String(child.pid), String(descendant)], { stdio: ['ignore', 'pipe', 'inherit'] });
  watched = once(watcher, 'exit');
  const watching = createInterface({ input: watcher.stdout });
  assert.deepEqual(await Promise.race([once(watching, 'line'), watched.then(() => { throw new Error('Exit watcher ended before subscribing'); })]), ['ready']);
  watching.close();
  await adopted.send({ type: 'command', fence, execution, command_id: 'exit-fixture', deadline_ms: Date.now() + COMMAND_DEADLINE_MS, action: { type: normal ? 'force_stop' : 'mcp_status' } });
  let terminal;
  // The host's explicit clock: its reply says how many inactivity renewals it has seen, and it comes only
  // after the host has acted on the tick.
  const connectClock = async () => {
    clock = createConnection(join(root, 'clock'));
    const replies = createInterface({ input: clock })[Symbol.asyncIterator]();
    return async (tick, afterAck = 0) => {
      await new Promise((resolve, reject) => clock.write(JSON.stringify({ tick, afterAck }) + '\n', (error) => error ? reject(error) : resolve()));
      const reply = await replies.next();
      assert.equal(reply.done, false, 'the renewed host remains available for the explicit clock barrier');
      return JSON.parse(reply.value);
    };
  };
  if (expire) {
    // The owner never acknowledges: the host ends only once its whole inactivity window has passed.
    await adopted.next((frame) => frame.body.type === 'event' && frame.body.observation.type === 'process_exited');
    assert.equal(child.exitCode, null, 'the host waits for its owner until the inactivity window passes');
    await (await connectClock())(5000);
  }
  if (acknowledge) {
    terminal = await adopted.next((frame) => frame.body.type === 'event' && frame.body.observation.type === 'process_exited');
    await adopted.send({ type: 'command', fence, execution, command_id: 'before-terminal-ack', deadline_ms: Date.now() + COMMAND_DEADLINE_MS, action: { type: 'mcp_status' } });
    const refused = await adopted.next((frame) => frame.body.type === 'receipt' && frame.body.command_id === 'before-terminal-ack' && frame.body.outcome.status === 'rejected');
    assert.equal(refused.body.outcome.code, 'host_reconciliation_required', 'the ended host accepts no more native effects');
    assert.equal(child.exitCode, null, 'the owner can acknowledge terminal evidence before host shutdown');
    assert.equal(child.signalCode, null);
    assert.equal(socket.destroyed, false);
    const ack = (cursor) => adopted.send({ type: 'acknowledge', fence, execution, host_instance_id: config.host_instance_id, owner_generation: 2, cursor });
    if (progress) {
      const advance = await connectClock();
      assert(terminal.body.cursor > 3);
      assert.equal((await advance(3750)).renewals, 0);
      const first = terminal.body.cursor - 3;
      await ack(first);
      assert.equal((await advance(3750, first)).renewals, 1, 'advancing ACK renews the inactivity deadlines past their original expiry');
      await ack(first);
      await adopted.send({ type: 'command', fence, execution, command_id: 'duplicate-ack-barrier', deadline_ms: Date.now() + COMMAND_DEADLINE_MS, action: { type: 'mcp_status' } });
      await adopted.next((frame) => frame.body.type === 'receipt' && frame.body.command_id === 'duplicate-ack-barrier' && frame.body.outcome.status === 'rejected');
      assert.equal((await advance(0, first)).renewals, 1, 'a duplicate ACK does not renew either deadline');
      await ack(first + 1);
      assert.equal((await advance(3750, first + 1)).renewals, 2);
      await ack(first + 2);
      assert.equal((await advance(3750, first + 2)).renewals, 3, 'progress also renews the independent watchdog past its original expiry');
    }
    await ack(terminal.body.cursor);
  }
  assert.deepEqual(await exited, [null, 'SIGKILL'], stderr);
  assert.deepEqual(await watched, [0, null], 'the host and its surviving native command both ended');
  if (cleanupProof) assert.match(stderr, /Ownership retained through failed cleanup/);
  const journal = readFileSync(join(root, 'outbox'));
  const records = [];
  for (let offset = 0; offset < journal.length;) { const size = journal.readUInt32BE(offset); offset += 4; records.push(parsePayload(journal.subarray(offset, offset + size))); offset += size; }
  assert(records.some((frame) => frame.body.type === 'event' && frame.body.observation.type === 'process_exited' && (normal ? frame.body.observation.signal === 'SIGTERM' : frame.body.observation.exit_code === 23)), 'native exit remains durable for the replacement owner');
  if (acknowledge) assert(records.some((frame) => frame.body.type === 'acknowledge' && frame.body.cursor >= terminal.body.cursor), 'terminal ACK persists before the old group ends');
}

/**
 * The host of a node whose native answers its turn and dies while the host, stopped by SIGSTOP, cannot read
 * it: when the host is asked to stop, it first drains what the native wrote before dying, in order, and
 * ends its whole group; the launcher reaps it.
 */
export async function stoppedAfterNativeDeath(t) {
  const root = mkdtempSync(join(realpathSync(tmpdir()), 'cnd-'));
  const artifact = realpathSync(resolve('agent-host', 'codex.cjs'));
  const executable = realpathSync(process.env.JS_BINARY__NODE_BINARY);
  const hash = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
  const fence = { profile_id: 'default', account_id: 'account-test', data_epoch: 'epoch-test', host_id: 'host-test' };
  const execution = { task_id: 'task-test', agent_id: 'agent-test', conversation_id: 'conversation-test', process_instance_id: 'process-test', generation: 7 };
  const [ready, barrier, nativePid] = ['turn-response-ready', 'turn-response-release', 'native-pid'].map((name) => join(root, name));
  for (const fifo of [ready, barrier]) {
    const made = spawnSync('/usr/bin/python3', ['-c', 'import os,sys; os.mkfifo(sys.argv[1], 0o600)', fifo]);
    assert.equal(made.status, 0, String(made.stderr));
  }
  writeFileSync(join(root, 'account.json'), JSON.stringify({ turnResponseReady: ready, turnResponseBarrier: barrier }));
  const config = {
    state_dir: root, ownership_path: join(root, 'host.lock'), socket_path: join(root, 's'),
    host_instance_id: 'native-death-fixture', control_secret: randomBytes(32).toString('hex'), fence, execution,
    manifest: { mode: 'node_bundle', artifact_path: artifact, host_release: 'native-death-fixture', host_sha256: hash(artifact), executable_sha256: hash(executable), sdk_version: CODEX_VERSION },
    native: { session_id: '00000000-0000-4000-8000-000000000010', executable: realpathSync(resolve('agent-host/fake-codex.py')), cwd: root,
      env: { HOME: root, PATH: '/usr/bin:/bin', ALONDRA_HOME: root, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'codex', ALONDRA_FAKE_MODE: 'complete_then_exit', ALONDRA_FAKE_FINAL_TEXT: 'Codex fixture final answer', ALONDRA_FAKE_ACCOUNT_FILE: join(root, 'account.json'), ALONDRA_FAKE_PID: nativePid } },
  };
  writeFileSync(config.ownership_path, JSON.stringify(config), { mode: 0o600 });
  const descriptor = openSync(config.ownership_path, 'r');
  const child = spawn(executable, [artifact], { cwd: root, env: { HOME: root, PATH: '/usr/bin:/bin' }, detached: true, stdio: [descriptor, 'pipe', 'pipe'] });
  closeSync(descriptor);
  const exited = once(child, 'exit');
  let stderr = ''; child.stderr.on('data', (bytes) => { stderr = (stderr + bytes).slice(-16384); });
  let socket; let native; let held;
  t.after(async () => {
    try {
      socket?.destroy(); held?.close();
      if (child.exitCode === null && child.signalCode === null) { try { process.kill(-child.pid, 'SIGCONT'); process.kill(-child.pid, 'SIGKILL'); } catch (error) { if (error.code !== 'ESRCH') throw error; } }
      await exited;
      if (native) { try { process.kill(native, 'SIGKILL'); } catch (error) { if (error.code !== 'ESRCH') throw error; } }
    } finally { rmSync(root, { recursive: true, force: true }); }
  });
  const listening = createInterface({ input: child.stdout });
  const [hint] = await Promise.race([once(listening, 'line'), exited.then(() => { throw new Error(stderr); })]);
  assert.equal(hint, 'Alondra host: socket listening'); listening.close();
  socket = createConnection(config.socket_path);
  const frames = []; const waits = [];
  const channel = new Channel(socket, (frame) => {
    frames.push(frame);
    for (let i = waits.length - 1; i >= 0; i--) if (waits[i].predicate(frame)) waits.splice(i, 1)[0].resolve(frame);
  }, () => {});
  const next = (predicate) => frames.find(predicate) ? Promise.resolve(frames.find(predicate)) : new Promise((resolve) => waits.push({ predicate, resolve }));
  const send = (body) => channel.write({ protocol_version: PROTOCOL_VERSION, body });
  const challenge = (await next((frame) => frame.body.type === 'challenge')).body;
  const attach = { type: 'attach', fence, execution, host_instance_id: config.host_instance_id, nonce: challenge.nonce, owner_generation: 1, host_release: config.manifest.host_release, host_sha256: config.manifest.host_sha256, executable_sha256: config.manifest.executable_sha256, sdk_version: CODEX_VERSION };
  attach.proof = ownerProof(Buffer.from(config.control_secret, 'hex'), attach);
  await send(attach); await next((frame) => frame.body.type === 'attached');
  await send({ type: 'command', fence, execution, command_id: 'start-fixture', deadline_ms: Date.now() + COMMAND_DEADLINE_MS, action: { type: 'start', cwd: root, input_id: '00000000-0000-4000-8000-000000000002', prompt: 'Answer and die' } });
  // The native has read turn/start and has not written its response yet.
  const readiness = await open(ready, 'r+');
  await Promise.race([readiness.read(Buffer.alloc(1), 0, 1, null), exited.then(() => { throw new Error(`the host ended before its native read turn/start: ${stderr}`); })]);
  await readiness.close();
  native = JSON.parse(readFileSync(nativePid, 'utf8'));
  process.kill(child.pid, 'SIGSTOP');
  const script = EXIT_WATCHER;
  const watcher = spawn('/usr/bin/python3', ['-c', script, String(native)], { stdio: ['ignore', 'pipe', 'inherit'] });
  const watched = once(watcher, 'exit');
  const watching = createInterface({ input: watcher.stdout });
  assert.deepEqual(await Promise.race([once(watching, 'line'), watched.then(() => { throw new Error('The native watcher ended before subscribing'); })]), ['ready']);
  watching.close();
  held = await open(barrier, 'r+');
  await held.write(Buffer.from('R'));
  assert.deepEqual(await watched, [0, null], 'the native answered and ended while its host was stopped');
  // The stopped host cannot have read the response or the final item left in its pipe.
  process.kill(child.pid, 'SIGTERM'); process.kill(child.pid, 'SIGCONT');
  assert.deepEqual(await exited, [null, 'SIGKILL'], stderr);
  const journal = readFileSync(join(root, 'outbox'));
  const records = [];
  for (let offset = 0; offset < journal.length;) { const size = journal.readUInt32BE(offset); offset += 4; records.push(parsePayload(journal.subarray(offset, offset + size))); offset += size; }
  const observations = records.filter((frame) => frame.body.type === 'event').map((frame) => frame.body.observation);
  const accepted = observations.findIndex((seen) => seen.payload?.method === 'alondra/inputAccepted');
  const finalItem = observations.findIndex((seen) => seen.payload?.method === 'item/completed' && seen.payload.params.item.text === 'Codex fixture final answer');
  const terminal = observations.findIndex((seen) => seen.type === 'process_exited');
  assert(accepted >= 0, 'the native acceptance already written before death remains durable');
  assert(finalItem >= 0, 'the native final answer already written before death remains durable');
  assert(terminal >= 0, 'the native exit is durable');
  assert(accepted < finalItem && finalItem < terminal, 'native evidence drains before the terminal observation');
}
