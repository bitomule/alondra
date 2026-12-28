import assert from 'node:assert/strict';
import { chmodSync, linkSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { CREDENTIAL_ENVIRONMENT, readKeyFile } from './antigravity-session.js';
import { ROOT, input, KEY, notOffered, fixture, keyFolder, SHARED_RULES, LOGGED, endedAt } from './antigravity-session-fixture.mjs';

// spec: antigravity-keys/key-file/same-credential-variables [unit]
test('the host strips the variables the daemon strips', () => {
  assert.deepEqual([...SHARED_RULES.credential_variables].sort(), ['GEMINI_API_KEY', 'GOOGLE_API_KEY', 'GOOGLE_APPLICATION_CREDENTIALS', 'GOOGLE_CLOUD_PROJECT', 'GOOGLE_CLOUD_LOCATION', 'GOOGLE_CLOUD_QUOTA_PROJECT', 'GOOGLE_GENAI_USE_VERTEXAI', 'AGY_ACP_FORCE_FILE_STORAGE', 'AGY_ADC_AUTH', 'GOOGLE_GEMINI_BASE_URL', 'GEMINI_HOME', 'SSH_CONNECTION'].sort(), 'the twelve credential variables the scenario names');
  assert.deepEqual([...CREDENTIAL_ENVIRONMENT].sort(), [...SHARED_RULES.credential_variables].sort());
});

// spec: antigravity-keys/key-file/one-rule-for-daemon-and-host [unit]
test('a key file reads as the daemon reads it', (t) => {
  const folder = mkdtempSync(join(ROOT, 'agy-key-rule-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  SHARED_RULES.key_files.forEach((kind, at) => {
    const path = join(folder, `key-${at}`);
    writeFileSync(path, kind.hex === undefined ? kind.text : Buffer.from(kind.hex, 'hex'));
    chmodSync(path, Number.parseInt(kind.mode, 8));
    for (let link = 1; link < (kind.links ?? 1); link++) linkSync(path, `${path}.link-${link}`);
    if (kind.reads === 'key') assert.equal(readKeyFile(path), kind.key, kind.name);
    else if (kind.reads === 'none') assert.throws(() => readKeyFile(path), notOffered('authentication_required'), kind.name);
    else assert.throws(() => readKeyFile(path), /native_initialization_failed/, kind.name);
  });
});

const GOOGLE_ERRORS = [
  { code: 400, status: 'INVALID_ARGUMENT', reason: 'API_KEY_INVALID', refusesKey: true },
  { code: 401, status: 'UNAUTHENTICATED', refusesKey: true },
  { code: 403, status: 'PERMISSION_DENIED', refusesKey: true },
  { code: 403, status: 'PERMISSION_DENIED', reason: 'API_KEY_SERVICE_BLOCKED', refusesKey: true },
  { code: 400, status: 'INVALID_ARGUMENT', refusesKey: false },
  { code: 429, status: 'RESOURCE_EXHAUSTED', refusesKey: false },
  { code: 503, status: 'UNAVAILABLE', refusesKey: false },
];

// spec: antigravity-keys/signed-out/errors-that-refuse-a-key [unit]
test('a turn without usage says the key was refused only for the errors of Google that refuse a key', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  // assumption: agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.
  const { key } = keyFolder(t, KEY);
  const f = fixture(t, { env: LOGGED, settings: { access: 'api_key', key_file: key }, script: GOOGLE_ERRORS.map(({ refusesKey, ...refused }) => [{ refused }]) });
  for (const [index, error] of GOOGLE_ERRORS.entries()) {
    await f.session.offer(input(3 + index), 'Work');
    const ended = await endedAt(f, 3 + index);
    const said = `${error.code} ${error.status} ${error.reason ?? 'none'}`;
    assert.equal(ended.modelUsed, false, said);
    assert.equal(ended.keyRefused, error.refusesKey || undefined, said);
    assert.equal(ended.quotaExhausted, undefined, said);
  }
});

// spec: antigravity-keys/signed-out/only-a-key-account-is-refused-by-its-key [unit]
test('the same error on an account that signs in with Google never names a refused key', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  // assumption: agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.
  const f = fixture(t, { env: LOGGED, script: [[{ refused: { code: 403, status: 'PERMISSION_DENIED' } }]] });
  await f.session.offer(input(3), 'Work');
  const ended = await endedAt(f, 3);
  assert.equal(ended.modelUsed, false);
  assert.equal(ended.keyRefused, undefined);
});
