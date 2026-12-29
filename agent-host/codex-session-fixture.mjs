// implements: node-environment
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { CodexSession } from './codex-session.js';

export function fixture(t, options = {}) {
  const home = mkdtempSync(join(tmpdir(), 'alondra-codex-'));
  const transcript = join(home, 'transcript');
  const accountFile=join(home,'native-account-report.json');
  if(options.account)writeFileSync(accountFile,JSON.stringify(options.account));
  const events = []; const waiting = [];
  const config = {
    executable: resolve('agent-host/fake-codex.py'), cwd: home,
    env: { HOME: home, PATH: '/usr/bin:/bin', ALONDRA_HOME: home, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'codex', ...(options.config?.orchestrator ? { ALONDRA_ORCHESTRATOR: '1', ALONDRA_ORCHESTRATOR_EXECUTION: 'fixture-run' } : {}), ALONDRA_FAKE_ACCOUNT_FILE: accountFile, ALONDRA_FAKE_TRANSCRIPT: transcript, ALONDRA_FAKE_ARGV: join(home, 'argv'), ...(options.env ?? {}) },
    sessionId: '00000000-0000-4000-8000-000000000002',
    stateDirectory: join(home, 'execution'),
    observe(observation) {
      events.push(observation);
      options.onObserve?.(observation);
      for (const waiter of waiting.splice(0)) waiter();
      return events.length;
    },
    ...options.config,
  };
  mkdirSync(config.stateDirectory,{recursive:true,mode:0o700});
  const session = new CodexSession(config);
  const childClosed = new Promise((resolve) => session.child.once('close', resolve));
  t.after(async () => {
    try {
      session.close();
      if (options.nativeFailure) {
        if (session.child.exitCode === null && session.child.signalCode === null) session.child.kill('SIGKILL');
        await childClosed;
      } else await session.finished;
    } finally { rmSync(home, { recursive: true, force: true }); }
  });
  const next = async (predicate) => {
    for (;;) {
      const found = events.find(predicate);
      if (found) return found;
      await new Promise((resolve) => waiting.push(resolve));
    }
  };
  return { session, home, config, accountFile, events, next, messages: () => readFileSync(transcript, 'utf8').trim().split('\n').map(JSON.parse) };
}

export const method = (name) => (event) => event.type === 'sdk' && event.payload.method === name;
export const workerProfile = (instructions) => ({ model: 'fixture-model', plugins: [], disallowed_tools: [], settings: { codex: { developerInstructions: instructions, mcp_servers: { alondra: { command: '/safe/alondra', args: ['mcp-node'] } } } } });
