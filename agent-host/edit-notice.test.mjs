import assert from 'node:assert/strict';
import test from 'node:test';
import { askNotice } from './edit-notice.js';

// spec: edit-notice/never-holds/fails [unit]
test('a daemon that does not answer leaves the call as it was and a line in the log', async (t) => {
  const lines = [];
  t.mock.method(process.stderr, 'write', (line) => { lines.push(line); return true; });
  const env = { ALONDRA_PORT: '1', ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_SESSION_ID: 'fixture-node' };
  assert.equal(await askNotice(env, { event: 'edited', cwd: '/repo', files: ['src/refunds.rs'] }), undefined);
  assert.equal(lines.length, 1);
  assert.match(lines[0], /^edit notice: session fixture-node file src\/refunds\.rs: the daemon did not answer: .+\n$/);
});
