import assert from 'node:assert/strict';
import test from 'node:test';
import { input, method, fixture } from './antigravity-session-fixture.mjs';

// spec: antigravity-turns/token-spend/each-turn-adds [unit]
test('the tokens agy says a prompt spent go with the end of its turn, with the model it ran on', { timeout: 30000 }, async (t) => {
  // assumption: agy answers a prompt with the tokens it spent in `usage`, as `inputTokens`, `outputTokens`, `cachedReadTokens` and `totalTokens`.
  const usage = { inputTokens: 2184, outputTokens: 75, cachedReadTokens: 15278, totalTokens: 17537 };
  const f = fixture(t, { script: [[{ usage }, { end: 'end_turn' }]], worker: {} });
  await f.session.offer(input(3), 'Fix the parser');
  const ended = await f.next(method('alondra/promptEnded'));
  assert.deepEqual(ended.payload.params.usage, usage);
  assert.equal(ended.payload.params.model, 'gemini-4-carbon');
  f.session.close(); await f.session.finished;
});
