import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import test from 'node:test';
import { CodexSession } from './codex-session.js';
import { method } from './codex-session-fixture.mjs';

// spec: program-updates/codex-versions/recorded-with-a-current-codex [unit]
test('the command a current Codex may not run reaches the user as a permission card', () => {
  const recording = readFileSync(resolve('crates/provider-codex/fixtures/native/current/asks-permission.jsonl'), 'utf8');
  const asked = recording.trim().split('\n').filter((line) => !line.startsWith('#')).map((line) => JSON.parse(line)).find((line) => line.request);
  const seen = [];
  const host = { config: { observe: (event) => { seen.push(event); return 1; } }, asked: new Map(), answered: new Map() };
  CodexSession.prototype.request.call(host, { id: 0, method: asked.request, params: asked.params });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].type, 'decision_requested');
  assert.equal(seen[0].kind, 'permission');
  assert.equal(seen[0].payload.tool, 'exec_command');
  assert.equal(seen[0].payload.input.command, "/bin/zsh -lc 'rm notes.txt'");
});
