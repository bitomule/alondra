import assert from 'node:assert/strict';
import test from 'node:test';
import { signInReturn } from './codex-session.js';
import { signIn } from './persistent-core.js';
import { fixture } from './codex-session-fixture.mjs';

// Codex 0.163 listens for the browser's return on 127.0.0.1 inside its own process and answers the
// sign-in with the provider's page alone: the page's redirect_uri and state are all that say where.
// spec: mcp-sign-in/codex-listener/host-reports-listener [unit]
test('the Codex host reports the port and state its sign-in page comes back to', async (t) => {
  const f = fixture(t);
  await f.session.ready;
  const answer = signIn(await f.session.mcpAuthenticate('linear'));
  assert.deepEqual(answer, { outcome: 'browser', url: 'https://auth.example.com/authorize?response_type=code&client_id=fixture&state=s1&redirect_uri=http%3A%2F%2F127.0.0.1%3A49300%2Fcallback%2FAbCdEfGhIjKl', callback_port: 49300, state: 's1' });
  assert.deepEqual(f.messages().find((message) => message.method === 'mcpServer/oauth/login').params, { threadId: '00000000-0000-4000-8000-000000000001', name: 'linear' });
  const page = (back, state = 's1') => `https://auth.example.com/authorize?state=${state}&redirect_uri=${encodeURIComponent(back)}`;
  assert.deepEqual(signInReturn(page('http://127.0.0.1:49300/callback')), { callbackPort: 49300, state: 's1' }, 'a provider that names itself comes back to /callback');
  assert.deepEqual(signInReturn(page('http://localhost:49301/callback/AbCdEfGhIjKl')), { callbackPort: 49301, state: 's1' });
});

// spec: mcp-sign-in/codex-listener/page-not-back-to-this-mac [unit]
test('a Codex sign-in page that comes back elsewhere reports no listener', async (t) => {
  const elsewhere = 'https://auth.example.com/authorize?state=s1&redirect_uri=' + encodeURIComponent('https://example.com/callback');
  const f = fixture(t, { account: { oauthPage: elsewhere } });
  await f.session.ready;
  assert.deepEqual(signIn(await f.session.mcpAuthenticate('linear')), { outcome: 'browser', url: elsewhere });
  const page = (back, state = 's1') => `https://auth.example.com/authorize?${state ? `state=${state}&` : ''}redirect_uri=${encodeURIComponent(back)}`;
  for (const [refused, why] of [
    [page('https://127.0.0.1:49300/callback'), 'https'],
    [page('http://example.com:49300/callback'), 'another host'],
    [page('http://127.0.0.1/callback'), 'no port'],
    [page('http://127.0.0.1:49300/other'), 'another path'],
    [page('http://127.0.0.1:49300/callback/a/b'), 'two segments'],
    [page('http://127.0.0.1:49300/callback?x=1'), 'a query of its own'],
    [page('http://127.0.0.1:49300/callback', ''), 'no state'],
    ['https://auth.example.com/authorize?state=s1', 'no redirect_uri'],
    ['not a page', 'not an address'],
  ]) assert.equal(signInReturn(refused), undefined, why);
});
