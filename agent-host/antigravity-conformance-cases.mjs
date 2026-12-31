import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { FAKE, NODE, ROOT, input, lines, method, notOffered, CASES, namedAssumptions, fixture, keyFolder } from './antigravity-session-fixture.mjs';

// spec: antigravity-host/host-opening/refused-option-fails-opening
// spec: antigravity/conformance/fake-agy-only-does-what-agy-does
test('a session/set_mode agy refuses fails the opening session', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses `session/set_mode` for a mode it does not offer with -32602.
  const f = fixture(t, { settings: { initial_mode: 'plan' }, env: { ALONDRA_FAKE_AGY_MODES: 'default,accept-edits' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_failed'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_initialization_failed');
  assert.deepEqual(f.messages().filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId), ['plan']);
  assert.equal(f.messages().some((message) => message.method === 'session/prompt'), false);
});

// spec: antigravity/conformance/fake-agy-only-does-what-agy-does
// Each test of the host checks, as its fixture ends, that it names exactly the claims the fake made for it.
test('each assumption the fake agy marks is named inside a test that relies on it, and no test names one the fake does not mark', () => {
  const made = new Set([...readFileSync(FAKE, 'utf8').matchAll(/assumed: "([^"]+)"/g)].map((match) => match[1]));
  const bodies = CASES.flatMap((file) => readFileSync(file, 'utf8').split(/^(?=\s*test\()/m).slice(1));
  const engine = readdirSync(resolve('crates/engine-sdk/src/sdk_owner/antigravity_tests')).map((file) => readFileSync(resolve('crates/engine-sdk/src/sdk_owner/antigravity_tests', file), 'utf8')).join('\n');
  const named = new Set([...bodies.flatMap(namedAssumptions), ...namedAssumptions(engine)]);
  assert.ok(made.size > 0, 'the fake marks what it assumes where it does it');
  for (const assumption of made) assert.ok(named.has(assumption), `no test names the fake's assumption "${assumption}"`);
  for (const assumption of named) assert.ok(made.has(assumption), `a test names "${assumption}", which the fake does not mark`);
});

// spec: antigravity/conformance/fake-agy-only-does-what-agy-does
test('agy takes any API key at authenticate, as a real agy does', { timeout: 30000 }, async (t) => {
  const { key } = keyFolder(t, 'fixture-key-google-refuses');
  const f = fixture(t, { settings: { access: 'api_key', key_file: key } });
  await f.session.offer(input(3), 'Sent');
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(f.messages().filter((message) => message.method === 'authenticate').map((message) => message.params), [{ methodId: 'gemini-api-key' }]);
  assert.equal(f.starts()[0].geminiKeyMatches, false, 'the fake took a key it was not told to expect');
  assert.equal(f.events.some(method('alondra/accountBlocked')), false);
});

/** Runs the fake, or a copy of it with its code changed, on the frames given: what it recorded and how it ended. */
function runFake(t, { change = (code) => code, env = {}, frames = [] } = {}) {
  const record = mkdtempSync(join(ROOT, 'agy-list-'));
  t.after(() => rmSync(record, { recursive: true, force: true }));
  const code = readFileSync(FAKE, 'utf8');
  const program = join(record, 'fake.mjs');
  writeFileSync(program, change(code));
  const { status, stderr } = spawnSync(NODE, [program, 'acp'], { env: { ALONDRA_FAKE_AGY_RECORD: record, ...env }, input: frames.map((frame, id) => JSON.stringify({ jsonrpc: '2.0', id, ...frame }) + '\n').join(''), encoding: 'utf8' });
  return { status, stderr, behaviours: lines(join(record, 'behaviours.jsonl'))[0], faults: lines(join(record, 'faults.jsonl')) };
}
const replaced = (from, to) => (code) => { assert.equal(code.split(from).length, 2, `the fake holds ${from} once`); return code.replace(from, () => to); };
const classOf = (behaviour) => ['measured', 'assumed', 'fault'].filter((name) => name in behaviour);

// spec: antigravity/conformance/unmeasured-behaviour-is-an-assumption
test('each behaviour of the fake agy has one class, and a measured one names a fact that is really there', (t) => {
  const { behaviours } = runFake(t);
  const flat = (path) => readFileSync(resolve(path), 'utf8').replace(/\s+/g, ' ');
  const documented = flat('docs/reference/antigravity.md').split('These are still assumptions that the fake encodes')[0];
  const seen = new Set();
  for (const [name, behaviour] of Object.entries(behaviours)) {
    assert.equal(classOf(behaviour).length, 1, name);
    seen.add(classOf(behaviour)[0]);
    if (!behaviour.measured) continue;
    const source = behaviour.measured === 'docs' ? documented : flat(`crates/provider-antigravity/recordings/${behaviour.measured}`);
    assert.ok(behaviour.says && source.includes(behaviour.says), `${name}: ${behaviour.measured} does not say "${behaviour.says}"`);
  }
  assert.deepEqual([...seen].sort(), ['assumed', 'fault', 'measured']);
});

// spec: antigravity/conformance/unmeasured-behaviour-is-an-assumption
test('the fake agy does not start with a behaviour that has no class, two classes or no place in its list', (t) => {
  assert.equal(runFake(t).status, 0);
  const says = "'says-text': { measured: 'docs', says:";
  for (const [change, problem] of [
    [replaced(says, "'says-text': { says:"), /says-text has not exactly one class/],
    [replaced(says, "'says-text': { assumed: 'agy says so', measured: 'docs', says:"), /says-text has not exactly one class/],
    [replaced("reply('closes-session', id, {})", "reply('closes-twice', id, {})"), /'closes-twice' is not in the list/],
    [replaced("reply('closes-session', id, {})", 'reply(id, {})'), /id is not in the list/],
    [replaced("reply('closes-session', id, {})", 'writeSync(1, "{}")'), /a message is written without its behaviour/],
  ]) {
    const { status, stderr, behaviours } = runFake(t, { change });
    assert.equal(status, 2, stderr);
    assert.match(stderr, problem);
    assert.equal(behaviours, undefined, 'it did not start');
  }
});

// spec: antigravity/conformance/unmeasured-behaviour-is-an-assumption
test('the fake agy makes a fault only when a test turns it on', (t) => {
  const frames = [{ method: 'initialize' }, { method: 'session/new', params: { cwd: '/' } }, { method: 'session/prompt' }, { method: 'session/close' }];
  assert.deepEqual(runFake(t, { frames }).faults, []);
  assert.deepEqual(runFake(t, { frames, env: { ALONDRA_FAKE_AGY_CLOSE: '0' } }).faults, ['agy does not advertise closing a session']);

  const { behaviours } = runFake(t);
  for (const [name, { fault, when }] of Object.entries(behaviours).filter(([, behaviour]) => behaviour.fault)) {
    const unasked = runFake(t, { change: (code) => `${code}\ndoes('${name}');\n` });
    assert.equal(unasked.status, 2, `${name} happened with nothing turned on`);
    assert.ok(unasked.stderr.includes(`no test turned on "${fault}"`), unasked.stderr);
    assert.ok(when, name);
  }
});
