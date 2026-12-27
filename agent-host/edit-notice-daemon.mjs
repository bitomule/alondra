// implements: edit-notice/providers/with-the-outcome
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';

export const NOTICE = 'This file (src/refunds.rs) is part of "refunds": 3 rules.';

/** A daemon that answers every change with the notice and keeps what each host said. */
export async function daemon(t) {
  const asked = [];
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk) => { body += chunk; });
    request.on('end', () => {
      assert.equal(request.url, '/agents/edit-notice');
      assert.equal(request.headers.authorization, 'Bearer fixture-capability');
      const said = JSON.parse(body);
      asked.push(said);
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ notice: said.event === 'ran' || said.event === 'edited' ? NOTICE : null }));
    });
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); server.close(); });
  const env = { ALONDRA_PORT: String(server.address().port), ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_SESSION_ID: 'fixture-node' };
  return { asked, env, changes: () => asked.filter((said) => said.event !== 'started') };
}
