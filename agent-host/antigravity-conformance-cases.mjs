import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import test from 'node:test';
import { FAKE, input, method, notOffered, CASES, namedAssumptions, fixture, keyFolder } from './antigravity-session-fixture.mjs';

// spec: antigravity-host/host-opening/refused-option-fails-opening [unit]
// spec: antigravity/conformance/fake-agy-only-does-what-agy-does [unit]
test('a session/set_mode agy refuses fails the opening session', { timeout: 30000 }, async (t) => {
  // assumption: agy refuses `session/set_mode` for a mode it does not offer with -32602.
  const f = fixture(t, { settings: { initial_mode: 'plan' }, env: { ALONDRA_FAKE_AGY_MODES: 'default,accept-edits' } });
  await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered('native_initialization_failed'));
  await f.session.finished;
  assert.equal(f.session.failure, 'native_initialization_failed');
  assert.deepEqual(f.messages().filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId), ['plan']);
  assert.equal(f.messages().some((message) => message.method === 'session/prompt'), false);
});

// spec: antigravity/conformance/fake-agy-only-does-what-agy-does [unit]
// Each test of the host checks, as its fixture ends, that it names exactly the claims the fake made for it.
test('each assumption the fake agy marks is named inside a test that relies on it, and no test names one the fake does not mark', () => {
  const made = new Set([...readFileSync(FAKE, 'utf8').matchAll(/assume\("([^"]+)"\)/g)].map((match) => match[1]));
  const bodies = CASES.flatMap((file) => readFileSync(file, 'utf8').split(/^(?=\s*test\()/m).slice(1));
  // The daemon's own tests of a real host run the fake too, and check what it made for them the same way.
  const engine = readdirSync(resolve('crates/engine-sdk/src/sdk_owner/antigravity_tests')).map((file) => readFileSync(resolve('crates/engine-sdk/src/sdk_owner/antigravity_tests', file), 'utf8')).join('\n');
  const named = new Set([...bodies.flatMap(namedAssumptions), ...namedAssumptions(engine)]);
  assert.ok(made.size > 0, 'the fake marks what it assumes where it does it');
  for (const assumption of made) assert.ok(named.has(assumption), `no test names the fake's assumption "${assumption}"`);
  for (const assumption of named) assert.ok(made.has(assumption), `a test names "${assumption}", which the fake does not mark`);
});

// spec: antigravity/conformance/fake-agy-only-does-what-agy-does [unit]
test('agy takes any API key at authenticate, as a real agy does', { timeout: 30000 }, async (t) => {
  const { key } = keyFolder(t, 'fixture-key-google-refuses');
  const f = fixture(t, { settings: { access: 'api_key', key_file: key } });
  await f.session.offer(input(3), 'Sent');
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(f.messages().filter((message) => message.method === 'authenticate').map((message) => message.params), [{ methodId: 'gemini-api-key' }]);
  assert.equal(f.starts()[0].geminiKeyMatches, false, 'the fake took a key it was not told to expect');
  assert.equal(f.events.some(method('alondra/accountBlocked')), false);
});
