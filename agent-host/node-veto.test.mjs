import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { APP_DATA_REFUSAL, nodeVeto, refusal, SIGNING_KEY_REFUSAL, USER_COMMANDS_REFUSAL, WALK_REFUSAL, WRITABLE_DATABASE_REFUSAL } from './node-veto.js';

const cases = JSON.parse(readFileSync(join(process.env.TEST_SRCDIR, process.env.TEST_WORKSPACE, 'crates/core/fixtures/node-veto-cases.json'), 'utf8'));
const bash = (command) => refusal('Bash', { command });

// spec: node-veto/refusals/user-commands [unit]
test('the CLI commands that act as the user are refused', () => {
  assert.equal(bash('alondra --no-input answer t-1 yes'), 'Nodes cannot run `alondra answer`, `send`, `device` or `orchestrator`: they act as the user. Use your Alondra MCP tools (ask, present_result) instead.');
  for (const command of ['alondra send orquestador hola', '/opt/homebrew/bin/alondra device list', 'cd /tmp && alondra orchestrator restart']) assert.equal(bash(command), USER_COMMANDS_REFUSAL, command);
});

// spec: node-veto/refusals/writable-database [unit]
test('sqlite3 without read-only mode on Alondra\'s databases is refused', () => {
  assert.equal(bash("sqlite3 ~/.alondra/domain.db 'delete from tasks'"), "Open Alondra's databases with `sqlite3 -readonly`: writing to them with sqlite3 skips the rules the daemon keeps its tasks and cards consistent with.");
  assert.equal(bash('/usr/bin/sqlite3 /Users/ana/.alondra/alondra.db .tables'), WRITABLE_DATABASE_REFUSAL);
});

// spec: node-veto/refusals/read-only-database [unit]
test('sqlite3 in read-only mode on Alondra\'s databases runs', () => {
  assert.equal(bash('sqlite3 -readonly ~/.alondra/domain.db .tables'), undefined);
  assert.equal(bash("sqlite3 'file:/Users/ana/.alondra/domain.db?mode=ro' .tables"), undefined);
});

// spec: node-veto/refusals/signing-key [unit]
test('the user\'s signing key is refused to every tool', () => {
  assert.equal(refusal('Read', { file_path: '/Users/ana/.alondra/tui-key.pem' }), "Nodes cannot touch the user's signing key.");
  assert.equal(bash('cat ~/.alondra/tui-key.pem'), SIGNING_KEY_REFUSAL);
  assert.equal(refusal('Edit', { file_path: '/Users/ana/.alondra/tui-key.pem' }), SIGNING_KEY_REFUSAL);
});

// spec: node-veto/refusals/app-data [unit]
test('other apps\' data is refused', () => {
  assert.equal(bash('ls ~/Library/Containers/com.example.notes'), "Nodes do not read other apps' data in ~/Library/Containers or ~/Library/Group Containers: macOS asks the user for permission every time.");
  assert.equal(refusal('Read', { file_path: '/Users/ana/Library/Group Containers/group.example/data.db' }), APP_DATA_REFUSAL);
  assert.equal(bash("cat ~/Library/'Group Containers'/group.example/prefs.plist"), APP_DATA_REFUSAL, 'quotes do not hide the folder');
});

// spec: node-veto/refusals/disk-walk [unit]
test('walking the whole disk or home folder is refused', () => {
  assert.equal(bash("find ~ -name '*.xcodeproj'"), "Do not search or measure the whole disk or home folder: walking it makes macOS ask the user to let Alondra read other apps' data. Search your worktree or the exact folder (node_modules, Bazel's output base), find a file by name with `mdfind`, and check free space with `df`.");
  assert.equal(refusal('Grep', { pattern: 'x', path: '/' }), WALK_REFUSAL);
  assert.equal(refusal('Glob', { pattern: '/**/sdk.d.ts' }), WALK_REFUSAL);
});

// spec: node-veto/refusals/monitor-like-bash [unit]
test('a command run with Monitor is checked like a Bash command', () => {
  assert.equal(refusal('Monitor', { command: 'find / -name alondrad.log' }), WALK_REFUSAL);
  assert.equal(refusal('Monitor', { command: 'find / -name alondrad.log' }), bash('find / -name alondrad.log'));
});

// spec: node-veto/refusals/ordinary-calls [unit]
test('ordinary work runs', () => {
  assert.equal(bash('make test'), undefined);
  assert.equal(bash("find . -name '*.rs'"), undefined);
  assert.equal(refusal('Read', { file_path: '/Users/ana/Projects/app/README.md' }), undefined);
  assert.equal(refusal(undefined, { command: 'alondra answer t-1 yes' }), undefined, 'a call that names no tool is no tool call');
});

// spec: node-veto/refusals/same-answers [unit]
test('the host answers every shared case as the daemon does', () => {
  assert(cases.length > 40, String(cases.length));
  for (const { tool, input, refusal: expected } of cases) assert.equal(refusal(tool, input), expected ?? undefined, JSON.stringify({ tool, input }));
});

test('the callback denies a refused call before it runs and says nothing about any other', async () => {
  const call = (tool_name, tool_input) => nodeVeto({ hook_event_name: 'PreToolUse', session_id: 's', transcript_path: '', cwd: '/', tool_name, tool_input, tool_use_id: 'toolu_1' }, 'toolu_1', { signal: new AbortController().signal });
  assert.deepEqual(await call('Bash', { command: 'alondra answer t-1 yes' }), { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: USER_COMMANDS_REFUSAL } });
  assert.deepEqual(await call('Bash', { command: 'make test' }), {});
});
