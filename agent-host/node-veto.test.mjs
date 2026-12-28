import assert from 'node:assert/strict';
import test from 'node:test';
import { APP_DATA_REFUSAL, INSTALLED_PROGRAM_REFUSAL, nodeVeto, refusal, SIGNING_KEY_REFUSAL, USER_COMMANDS_REFUSAL, WALK_REFUSAL, WRITABLE_DATABASE_REFUSAL } from './node-veto.js';
import { vetoCases } from './node-veto-cases.mjs';

const bash = (command) => refusal('Bash', { command });

// spec: node-veto/refusals/user-commands [unit]
test('the CLI commands that act as the user are refused in every copy of the program', () => {
  assert.equal(USER_COMMANDS_REFUSAL, 'Agents do not answer cards, send messages, manage devices or restart the orchestrator from the terminal: they act as the user. Use your Alondra tools (ask, present_result) instead.');
  for (const command of ['alondra --no-input answer t-1 yes', 'bazel-bin/crates/alondra/alondra send t-1 hello', 'bazelisk run //crates/alondra:alondra -- device list',
    '.scratch/sandbox/bin/alondra orchestrator restart', '/opt/homebrew/bin/alondra device list']) assert.equal(bash(command), USER_COMMANDS_REFUSAL, command);
});

// spec: node-veto/refusals/the-installed-programs-are-refused-however-they-are-called [unit]
test('the installed programs are refused however they are called', () => {
  assert.equal(INSTALLED_PROGRAM_REFUSAL, 'Agents do not run the installed Alondra programs: use your Alondra tools. spec_validate says what is left to validate, spec_run runs the pending tests, record_validation records a judgment, spec_rules and spec_view read the specs, open_cards and task_context show your task, and the orchestrator has tasks_in_progress, node and machine. The program built from your worktree, under bazel-bin, does run.');
  for (const command of ['alondra', 'alondra status', 'alondra doctor --json', 'alondra-spec validate', '/opt/homebrew/bin/alondra spec run', '~/.local/bin/alondra-spec run billing',
    'cd /Users/ana/work/site && alondra spec run', 'ALONDRA_LANG=es alondra spec validate --json', 'env ALONDRA_LANG=es timeout 60 alondra spec validate',
    "sh -c 'cd /Users/ana/work/site && alondra spec run'", 'echo "$(alondra status)"']) assert.equal(bash(command), INSTALLED_PROGRAM_REFUSAL, command);
});

// spec: node-veto/refusals/the-installed-programs-are-refused-in-a-command-handed-to-alondra [unit]
test('the installed programs are refused in a command handed to Alondra, under every name of its tool', () => {
  for (const tool of ['run_command', 'mcp__alondra__run_command', 'mcp__plugin_alondra_alondra__run_command', 'mcp_alondra_run_command']) {
    const handed = (...words) => refusal(tool, { task_id: 't-1', commands: [{ arguments: words }] });
    assert.equal(handed('alondra', 'spec', 'run'), INSTALLED_PROGRAM_REFUSAL, tool);
    assert.equal(handed('/opt/homebrew/bin/alondra-spec', 'run'), INSTALLED_PROGRAM_REFUSAL, tool);
    assert.equal(handed('sh', '-c', 'cd /Users/ana/work/site && alondra spec run'), INSTALLED_PROGRAM_REFUSAL, tool);
    assert.equal(handed('make', 'test'), undefined, tool);
    assert.equal(refusal(tool, { commands: 'alondra' }), undefined, 'a call that does not fit its tool is not for the veto to answer');
  }
});

// spec: node-veto/refusals/the-program-built-from-the-worktree-and-the-sandbox-s-run [unit]
test("the program built from the worktree and the sandbox's run", () => {
  for (const command of ['bazel-bin/crates/alondra/alondra spec validate', '/Users/ana/work/app/bazel-bin/crates/alondra/alondra-spec validate', 'bazelisk run //crates/alondra:alondra -- status',
    '.scratch/sandbox/bin/alondra status', '$SANDBOX_DIR/bin/alondra status']) assert.equal(bash(command), undefined, command);
});

// spec: node-veto/refusals/a-command-that-only-names-alondra-runs [unit]
test('a command that only names Alondra runs', () => {
  for (const command of ['cd ~/Projects/alondra && git status', "git commit -m 'Read alondra status once'", "grep -rn 'alondra spec run' docs", 'ls /opt/homebrew/bin/alondra'])
    assert.equal(bash(command), undefined, command);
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
  assert(vetoCases.length > 40, String(vetoCases.length));
  for (const { tool, input, refusal: expected } of vetoCases) assert.equal(refusal(tool, input), expected ?? undefined, JSON.stringify({ tool, input }));
});

test('the callback denies a refused call before it runs and says nothing about any other', async () => {
  const call = (tool_name, tool_input) => nodeVeto({ hook_event_name: 'PreToolUse', session_id: 's', transcript_path: '', cwd: '/', tool_name, tool_input, tool_use_id: 'toolu_1' }, 'toolu_1', { signal: new AbortController().signal });
  assert.deepEqual(await call('Bash', { command: 'alondra answer t-1 yes' }), { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: USER_COMMANDS_REFUSAL } });
  assert.deepEqual(await call('Bash', { command: 'make test' }), {});
});
