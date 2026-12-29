// implements: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost
// implements: session-recovery
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { chmodSync, closeSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { SDK_VERSION, parsePayload } from './frame.js';
import { socketRoot } from './owned-host.mjs';

const root = mkdtempSync(join(socketRoot(), 'pm-'));
chmodSync(root, 0o700);
const home = join(root, 'home'); mkdirSync(home, { mode: 0o700 });
const hostBundle = realpathSync(join(process.env.TEST_SRCDIR, process.env.TEST_WORKSPACE, 'agent-host/persistent.cjs'));
const nativeFixture = realpathSync(new URL('./persistent-fake-claude.py', import.meta.url).pathname);
const executable = realpathSync(process.env.JS_BINARY__NODE_BINARY);
const hash = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
const command = parsePayload(readFileSync(join(process.env.TEST_SRCDIR, process.env.TEST_WORKSPACE, 'crates/agent-protocol/fixtures/start.json'))).body;
const config = {
  state_dir: root, ownership_path: join(root, 'host.lock'), socket_path: join(root, 's'),
  host_instance_id: 'persistent-main', control_secret: randomBytes(32).toString('hex'),
  fence: command.fence, execution: command.execution,
  manifest: { mode: 'node_bundle', artifact_path: hostBundle, host_release: 'persistent-main', host_sha256: hash(hostBundle), executable_sha256: hash(executable), sdk_version: SDK_VERSION },
  native: { session_id: '00000000-0000-4000-8000-000000000010', executable: nativeFixture, cwd: root, env: { HOME: home, PATH: '/usr/bin:/bin', FIXTURE_CAPTURE: join(root, 'capture.json') } },
};
let child;
let exited;
let bootstrap;
try {
  writeFileSync(config.ownership_path, JSON.stringify(config), { mode: 0o600 });
  bootstrap = openSync(config.ownership_path, 'r');
  const environment = { ...process.env, HOME: home };
  delete environment.CLAUDE_CONFIG_DIR; delete environment.CLAUDE_HOME;
  // The host leads a group of its own: it ends the whole group, which must not be this test's.
  child = spawn(executable, [hostBundle], { cwd: root, env: environment, stdio: [bootstrap, 'pipe', 'pipe'], detached: true });
  closeSync(bootstrap); bootstrap = undefined;
  exited = new Promise((resolve) => child.once('exit', (code, signal) => resolve({ code, signal })));
  let stderr = '';
  child.stderr.on('data', (chunk) => { stderr = (stderr + chunk).slice(-16384); });
  const reader = createInterface({ input: child.stdout });
  const ready = await Promise.race([once(reader, 'line').then(([line]) => line), exited.then((value) => { throw new Error(`The host exited before it listened: ${JSON.stringify(value)} ${stderr}`); })]);
  assert.equal(ready, 'Alondra host: socket listening');
  rmSync(root, { recursive: true, force: true });
  const ended = await Promise.race([exited, new Promise((resolve) => setTimeout(() => resolve('still running'), 20000))]);
  assert.deepEqual(ended, { code: null, signal: 'SIGKILL' }, 'a host whose state folder is removed can never be adopted and ends its group');
  console.log('Persistent host whose ownership lock was unlinked ends its group');
} finally {
  if (bootstrap !== undefined) closeSync(bootstrap);
  if (child && child.exitCode === null && child.signalCode === null) { try { process.kill(-child.pid, 'SIGKILL'); } catch {} }
  if (exited) await exited;
  rmSync(root, { recursive: true, force: true });
}
