import assert from 'node:assert/strict';
import test from 'node:test';
import { codexVetoCases, patch } from './codex-veto-cases.mjs';
import { codexHookAnswer, codexRefusal } from './codex-veto.js';
import { APP_DATA_REFUSAL, SIGNING_KEY_REFUSAL, WALK_REFUSAL } from './node-veto.js';

const codexCases = codexVetoCases();

function answer(call) {
  const printed = codexHookAnswer(JSON.stringify({ hook_event_name: 'PreToolUse', cwd: '/Users/ana/Projects/app', ...call }));
  return printed === '' ? null : JSON.parse(printed).hookSpecificOutput.permissionDecisionReason;
}

test('the hook answers every shared case as the veto does', () => {
  assert(codexCases.length > 40);
  for (const entry of codexCases) assert.equal(answer(entry), entry.refusal, JSON.stringify(entry));
});

test('the hook denies in the shape Codex reads and stays silent otherwise', () => {
  assert.deepEqual(JSON.parse(codexHookAnswer(JSON.stringify({ hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'find ~ -name x' } }))),
    { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: WALK_REFUSAL } });
  assert.equal(codexHookAnswer(JSON.stringify({ hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'make test' } })), '');
  assert.equal(codexHookAnswer(JSON.stringify({ hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'find ~ -name x' } })), '');
  assert.equal(codexHookAnswer('not json'), '', 'a check that cannot run lets the call go on');
});

test('every path of a patch is checked, relative ones from the working folder', () => {
  const moves = '*** Begin Patch\n*** Update File: notes.md\n*** Move to: /Users/ana/.alondra/tui-key.pem\n*** End Patch';
  assert.equal(codexRefusal('apply_patch', { command: moves }, '/Users/ana/Projects/app'), SIGNING_KEY_REFUSAL);
  assert.equal(codexRefusal('apply_patch', { command: '*** Begin Patch\n*** Add File: ../../Library/Containers/com.example/x\n+x\n*** End Patch' }, '/Users/ana/Projects/app'), APP_DATA_REFUSAL);
  assert.equal(codexRefusal('apply_patch', { command: patch('src/main.rs') }, '/Users/ana/Projects/app'), undefined);
  assert.equal(codexRefusal('view_image', { path: '../../Library/Group Containers/group.example/a.png' }, '/Users/ana/Projects/app'), APP_DATA_REFUSAL);
});
