import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import test from 'node:test';
import { input, method, notOffered, fixture } from './antigravity-session-fixture.mjs';

const AGENTS = JSON.parse(readFileSync(resolve('crates/core/fixtures/antigravity-agents.json'), 'utf8')).agents;

const AGENT_RESULTS = { too_old: 'native_version_unsupported', other_agent: 'native_incompatible' };

// spec: antigravity-accounts/account-check/the-check-and-the-host-accept-the-same-agy [unit]
for (const agent of AGENTS) {
  test(`the host ${agent.result === 'accepted' ? 'accepts' : 'refuses'} agy ${agent.version} named "${agent.name}", as the account check does`, { timeout: 30000 }, async (t) => {
    const f = fixture(t, { env: { ALONDRA_FAKE_AGY_VERSION: agent.version, ALONDRA_FAKE_AGY_AGENT_NAME: agent.name } });
    if (agent.result === 'accepted') {
      await f.session.offer(input(3), 'Go');
      assert.equal((await f.next(method('alondra/sessionReady'))).payload.params.agyVersion, agent.reads_as);
      return;
    }
    await assert.rejects(f.session.offer(input(3), 'Never sent'), notOffered(AGENT_RESULTS[agent.result]));
    await f.session.finished;
    assert.equal(f.messages().some((message) => message.method !== 'initialize'), false);
  });
}
