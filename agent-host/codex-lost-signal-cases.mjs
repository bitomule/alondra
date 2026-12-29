import assert from 'node:assert/strict';
import test from 'node:test';
import { once } from 'node:events';
import { fixture, method } from './codex-session-fixture.mjs';

// spec: lost-signal/lost-signal/hosts-name-decisions-by-epoch [unit]
test('same native request is shown once and only exact epoch/item/request can answer it', async (t) => {
  const f = fixture(t, { env: { ALONDRA_FAKE_MODE: 'question' } });
  f.session.offer('00000000-0000-4000-8000-000000000003', 'Ask');
  const asked = await f.next((event) => event.type === 'decision_requested');
  const epoch = f.events.indexOf(asked) + 1;
  const request = { request_id: asked.request_id, epoch, kind: asked.kind, tool_use_id: asked.tool_use_id, asked: asked.payload };
  const answer = { behavior: 'allow', updated_input: { answers: { language: { answers: ['English'] } } } };
  assert.equal(f.session.respond({ ...request, epoch: epoch + 1 }, answer), false);
  assert.equal(f.session.respond({ ...request, request_id: 'string:77' }, answer), false);
  assert.equal(f.session.respond(request, answer), true);
  assert.deepEqual(f.session.state().open_decisions, [String(epoch)], 'an answer still on its way to Codex keeps its decision open');
  assert.equal(f.session.respond(request, answer), false);
  await f.next((event) => event.type === 'decision_settled' && event.epoch === epoch);
  assert.deepEqual(f.session.state().open_decisions, [], 'a settled decision is no longer open');
  await f.next(method('turn/completed'));
  assert.equal(f.events.filter((event) => event.type === 'decision_requested').length, 1);
  const response = f.messages().find((message) => message.id === 77 && message.result);
  assert.deepEqual(response.result, { answers: { language: { answers: ['English'] } } });
});
