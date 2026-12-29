// implements: antigravity-host
import { fstatSync, readFileSync } from 'node:fs';
import { loadBootstrap } from './bootstrap.js';
import { PersistentHost } from './persistent-core.js';
import { AntigravitySession, ANTIGRAVITY_CAPABILITIES, ANTIGRAVITY_VERSION } from './antigravity-session.js';
import { boundDiagnostics, listeningHint } from './diagnostics.js';
import { antigravityNoticeAnswer, EDIT_NOTICE_HOOK_ARGUMENT } from './edit-notice.js';

async function main(): Promise<void> {
  const config = loadBootstrap(__filename, ANTIGRAVITY_VERSION);
  // A release host is a single executable; a development bundle runs under node with its script.
  const noticeHook = [process.execPath, ...(__filename === process.execPath ? [] : [__filename]), EDIT_NOTICE_HOOK_ARGUMENT];
  const host = new PersistentHost(config, (configuration) => new AntigravitySession({ ...configuration, noticeHook }), {
    capabilities: ANTIGRAVITY_CAPABILITIES, endsWithSession: true,
    // OwnedHost launches this process as its group leader; adoption preserves that group, agy's included.
    endHostGroup: () => process.kill(0, 'SIGKILL'),
  });
  try { await host.listen(); } catch (error) { await host.stop(); throw error; }
  let stopping = false;
  const stop = (interruptTurn: boolean) => { if (!stopping) { stopping = true; void host.stop(interruptTurn).catch(() => { process.exitCode = 1; }); } };
  process.on('SIGTERM', () => stop(false)); process.on('SIGINT', () => stop(true));
  // With its ownership lock unlinked no owner can ever adopt this host: end the whole group.
  const lock = fstatSync(0);
  const unadoptable = setInterval(() => {
    let now;
    try { now = fstatSync(0); } catch { clearInterval(unadoptable); return; }
    if (now.dev !== lock.dev || now.ino !== lock.ino) { clearInterval(unadoptable); return; }
    if (now.nlink === 0 && !stopping) process.kill(0, 'SIGKILL');
  }, 1000);
  unadoptable.unref();
  await listeningHint();
}
if (process.argv.slice(2).includes(EDIT_NOTICE_HOOK_ARGUMENT)) {
  void antigravityNoticeAnswer(readFileSync(0, 'utf8'), process.env).then((answer) => process.stdout.write(answer));
} else {
  boundDiagnostics();
  main().catch(() => { process.stderr.write('Alondra Antigravity host startup refused\n'); process.exitCode = 1; });
}
