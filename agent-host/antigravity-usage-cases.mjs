import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { loggedRefusal, sessionLogPath } from './antigravity-session.js';
import { ROOT, input, KEY, fixture, answered, LOGGED, endedAt } from './antigravity-session-fixture.mjs';

const RESET = '2030-01-01T11:51:28Z';

// spec: antigravity-usage/quota/used-up-quota-ends-the-turn-rate-limited [unit]
// spec: antigravity-usage/quota/turn-without-usage-and-no-quota-error-tries-again [unit]
test('a turn without usage reads the quota agy logged for it, and only then', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  // assumption: agy says a used-up quota with the text `Quota pool exhausted…` and logs it as `RESOURCE_EXHAUSTED (code 429)` with the `google.rpc.ErrorInfo` of reason `QUOTA_EXHAUSTED` and its `quotaResetTimeStamp`.
  const f = fixture(t, { env: LOGGED, script: [[{ quota: { resetAt: RESET } }], [{ quota: { resetAt: RESET, logged: false } }], [{ quota: { resetAt: RESET, reason: 'RATE_LIMIT_EXCEEDED' } }]] });
  await f.session.offer(input(3), 'First');
  const first = await endedAt(f, 3);
  assert.deepEqual(first, { sessionId: 'fixture-acp-session-1', inputId: input(3), turnId: first.turnId, stopReason: 'end_turn', modelUsed: false, quotaExhausted: true, quotaResetsAt: Date.parse(RESET) / 1000 });
  assert.equal(first.quotaResetsAt, 1893498688);
  f.session.offer(input(4), 'Second');
  const second = await endedAt(f, 4);
  assert.equal(second.modelUsed, false);
  assert.equal(second.quotaExhausted, undefined, 'no error step in this turn: the last turn\'s is never read');
  f.session.offer(input(5), 'Third');
  assert.equal((await endedAt(f, 5)).quotaExhausted, undefined, 'another reason is no used-up quota');
  const unread = fixture(t, { script: [[{ quota: { resetAt: RESET } }]] });
  await unread.session.offer(input(3), 'First');
  const ended = await endedAt(unread, 3);
  assert.equal(ended.modelUsed, false);
  assert.equal(ended.quotaExhausted, undefined, 'a log that cannot be read names no used-up quota');
});

// spec: antigravity-usage/quota/turn-with-usage-is-completed [unit]
test('a turn whose model answered never reads the log, even one that names a used-up quota', { timeout: 30000 }, async (t) => {
  // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
  const f = fixture(t, { env: LOGGED, script: [[{ logError: { resetAt: RESET } }, { message: 'Done' }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Work');
  const ended = await endedAt(f, 3);
  assert.equal(ended.modelUsed, true);
  assert.equal(ended.quotaExhausted, undefined);
});

// spec: antigravity-usage/quota/only-this-turns-steps-are-read [unit]
test('only the session\'s own log, a regular file of the user\'s and no link, is read', (t) => {
  const base = mkdtempSync(join(ROOT, 'agy-log-'));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const path = sessionLogPath(base, 'session-1');
  assert.equal(path, join(base, 'antigravity-cli', 'conversations', 'session-1.db'));
  assert.equal(sessionLogPath(base, '../other'), undefined);
  mkdirSync(join(base, 'antigravity-cli', 'conversations'), { recursive: true });
  const { DatabaseSync } = process.getBuiltinModule('node:sqlite');
  const write = (file, steps) => {
    const database = new DatabaseSync(file);
    database.exec('CREATE TABLE steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, step_payload blob)');
    steps.forEach(([type, payload], idx) => database.prepare('INSERT INTO steps VALUES (?, ?, 3, ?)').run(idx, type, Buffer.from(payload)));
    database.close();
  };
  const error = `x${JSON.stringify({ '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason: 'QUOTA_EXHAUSTED', metadata: { quotaResetTimeStamp: RESET } })}y`;
  write(path, [[14, 'one'], [17, error], [14, 'two'], [15, 'answer']]);
  assert.deepEqual(loggedRefusal(path), {}, 'the error before this prompt\'s input is not read');
  const other = join(base, 'other.db');
  write(other, [[14, 'one'], [17, error]]);
  assert.deepEqual(loggedRefusal(other), { resetsAt: 1893498688 }, 'the same error after the input is read');
  rmSync(path); symlinkSync(other, path);
  assert.equal(loggedRefusal(path), undefined, 'a link is not read');
  rmSync(path); mkdirSync(path);
  assert.equal(loggedRefusal(path), undefined, 'a folder is not read');
});
