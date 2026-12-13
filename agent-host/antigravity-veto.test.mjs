import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { antigravityRefusal } from './antigravity-veto.js';
import { APP_DATA_REFUSAL, USER_COMMANDS_REFUSAL, WALK_REFUSAL } from './node-veto.js';

/**
 * Each shared case as the calls agy asks permission for: `read_file`, `write_file` and `edit_file`
 * with their `Path` (https://antigravity.google/docs/hooks/), and the retired `view_file` and
 * `write_to_file` with `AbsolutePath` and `TargetFile`. Searches and the self-wake tools have no agy call here.
 */
function agyCalls({ tool, input }) {
  if (tool === 'Bash' || tool === 'Monitor') return [{ name: 'run_command', rawInput: { CommandLine: input.command } }];
  if (typeof input.file_path !== 'string') return [];
  return [
    ...['read_file', 'write_file', 'edit_file'].map((name) => ({ name, rawInput: { Path: input.file_path } })),
    { name: 'view_file', rawInput: { AbsolutePath: input.file_path } },
    { name: 'write_to_file', rawInput: { TargetFile: input.file_path } },
  ];
}

const cases = JSON.parse(readFileSync(join(process.env.TEST_SRCDIR, process.env.TEST_WORKSPACE, 'crates/core/fixtures/node-veto-cases.json'), 'utf8'))
  .flatMap((entry) => agyCalls(entry).map((call) => ({ call, refusal: entry.refusal })));

// spec: antigravity/permissions/veto-same-answers [unit]
test('every shared case, as agy asks it, gets the answer the list gives', () => {
  assert(cases.length > 50);
  for (const entry of cases) assert.equal(antigravityRefusal(entry.call, '/Users/ana/Projects/app') ?? null, entry.refusal, JSON.stringify(entry));
});

test('the other spellings agy uses for a command or a path are checked too', () => {
  for (const key of ['CommandLine', 'command_line', 'commandLine', 'command']) {
    assert.equal(antigravityRefusal({ rawInput: { [key]: 'alondra answer t-1 yes' } }), USER_COMMANDS_REFUSAL, key);
  }
  assert.equal(antigravityRefusal({ args: { CommandLine: 'find ~ -name x' } }), WALK_REFUSAL);
  for (const key of ['AbsolutePath', 'absolute_path', 'Path', 'File', 'DirectoryPath', 'TargetFile', 'target_file']) {
    assert.equal(antigravityRefusal({ rawInput: { [key]: '/Users/ana/Library/Group Containers/group.example/a' } }), APP_DATA_REFUSAL, key);
  }
  assert.equal(antigravityRefusal({ rawInput: { TargetFile: '../../Library/Containers/com.example/x' } }, '/Users/ana/Projects/app'), APP_DATA_REFUSAL, 'a relative path is checked from the working folder');
});

test('an ordinary call, or one without arguments, is not refused', () => {
  assert.equal(antigravityRefusal({ name: 'run_command', rawInput: { CommandLine: 'make test' } }), undefined);
  assert.equal(antigravityRefusal({ name: 'view_file', rawInput: { AbsolutePath: '/Users/ana/Projects/app/src/main.rs' } }), undefined);
  assert.equal(antigravityRefusal({ name: 'mcp_alondra_present_result', title: 'mcp_alondra_present_result' }), undefined);
  assert.equal(antigravityRefusal(undefined), undefined);
  assert.equal(antigravityRefusal({ rawInput: 'not an object' }), undefined);
});
