// implements: antigravity-permissions
import assert from 'node:assert/strict';
import test from 'node:test';
import { antigravityRefusal } from './antigravity-veto.js';
import { APP_DATA_REFUSAL, USER_COMMANDS_REFUSAL, WALK_REFUSAL } from './node-veto.js';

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
