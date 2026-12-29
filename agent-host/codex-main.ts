// implements: fake-hosts/contract
// implements: edit-notice/providers
import { fstatSync, readFileSync } from 'node:fs';
import { loadBootstrap } from './bootstrap.js';
import { PersistentHost } from './persistent-core.js';
import { CodexSession, CODEX_CAPABILITIES, CODEX_VERSION } from './codex-session.js';
import { boundDiagnostics, listeningHint } from './diagnostics.js';
import { codexHookAnswer, NODE_VETO_HOOK_ARGUMENT } from './codex-veto.js';
import { codexNoticeAnswer, EDIT_NOTICE_HOOK_ARGUMENT } from './edit-notice.js';

async function main(): Promise<void> {
  const config = loadBootstrap(__filename, CODEX_VERSION);
  // A release host is a single executable; a development bundle runs under node with its script.
  const self = [process.execPath, ...(__filename === process.execPath ? [] : [__filename])];
  const nodeVeto = [...self, NODE_VETO_HOOK_ARGUMENT];
  const noticeHook = [...self, EDIT_NOTICE_HOOK_ARGUMENT];
  const host = new PersistentHost(config, (configuration) => new CodexSession({ ...configuration, nodeVeto, noticeHook }), {
    capabilities: CODEX_CAPABILITIES, endsWithSession: true,
    // OwnedHost launches this process as its group leader; adoption preserves that group.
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
if (process.argv.slice(2).includes(NODE_VETO_HOOK_ARGUMENT)) {
  process.stdout.write(codexHookAnswer(readFileSync(0, 'utf8')));
} else if (process.argv.slice(2).includes(EDIT_NOTICE_HOOK_ARGUMENT)) {
  void codexNoticeAnswer(readFileSync(0, 'utf8'), process.env).then((answer) => process.stdout.write(answer));
} else {
  boundDiagnostics();
  main().catch(() => { process.stderr.write('Alondra Codex host startup refused\n'); process.exitCode = 1; });
}
