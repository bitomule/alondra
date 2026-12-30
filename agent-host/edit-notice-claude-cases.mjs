import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { after } from 'node:test';
import { daemon, NOTICE } from './edit-notice-daemon.mjs';
import { ownedHosts } from './owned-host.mjs';

const { wire, startHost, own, cleanup } = ownedHosts('en-');
after(cleanup);
const offered = { status: 'accepted', phase: 'offered' };
const input = '00000000-0000-4000-8000-000000000201';

const call = (event, tool, toolInput, extra = {}) => ({ hook_event_name: event, tool_name: tool, tool_input: toolInput, tool_use_id: 'toolu_1', ...extra });

/** One turn of a Claude session in which it makes `calls`; what each hook answered. */
async function claude(t, name, calls, options = {}) {
  const fake = await daemon(t);
  const host = startHost(name, { ...options, nativeEnv: fake.env });
  const owner = await own(host);
  assert.deepEqual((await owner.command({ type: 'start', cwd: host.config.native.cwd, input_id: input, prompt: `tools:${JSON.stringify(calls)}` })).outcome, offered, host.stderr());
  await owner.sdk('result', (payload) => payload.user_message_uuid === input);
  return { fake, host, answered: JSON.parse(readFileSync(`${host.capture}.hooks`, 'utf8')) };
}

const added = (event) => ({ hookSpecificOutput: { hookEventName: event, additionalContext: NOTICE } });

// spec: edit-notice/providers/with-the-outcome
// spec: clash-notice/notice/the-notice-reaches-the-agent-of-each-provider
test('Claude reads the notice with the outcome of its edit and of its commands', async (t) => {
  const { fake, host, answered } = await claude(t, 'edit', [
    call('PostToolUse', 'Edit', { file_path: '/repo/src/refunds.rs' }),
    call('PostToolUse', 'Bash', { command: 'make' }),
    call('PostToolUseFailure', 'Bash', { command: 'false' }),
    call('PostToolUseFailure', 'Edit', { file_path: '/repo/src/refunds.rs' }),
    call('PostToolUse', 'Read', { file_path: '/repo/src/refunds.rs' }),
  ]);
  assert.deepEqual(answered, [{ event: 'PostToolUse', output: added('PostToolUse') }, { event: 'PostToolUse', output: added('PostToolUse') }, { event: 'PostToolUseFailure', output: added('PostToolUseFailure') }]);
  const cwd = host.config.native.cwd;
  assert.deepEqual(fake.changes().map(({ event, files }) => ({ event, files })), [{ event: 'edited', files: ['/repo/src/refunds.rs'] }, { event: 'ran', files: undefined }, { event: 'ran', files: undefined }]);
  assert.equal(fake.asked.filter((said) => said.event === 'started' && said.cwd === cwd).length, 1);
});

// spec: edit-notice/once/each-subagent
// spec: edit-notice/once/after-compaction
test("Claude says which subagent changed a file and when a conversation was compacted", async (t) => {
  const { fake } = await claude(t, 'subagent', [
    call('PostToolUse', 'Write', { file_path: '/repo/src/refunds.rs' }, { agent_id: 'a', agent_type: 'worker' }),
    { hook_event_name: 'PreCompact', trigger: 'auto', agent_id: 'a', agent_type: 'worker' },
    { hook_event_name: 'PreCompact', trigger: 'auto' },
  ]);
  assert.deepEqual(fake.changes().map(({ event, agent }) => [event, agent]), [['edited', 'a'], ['compacted', 'a'], ['compacted', undefined]]);
});

// spec: edit-notice/providers/orchestrator
test("Claude's orchestrator has no hook of the notice", async (t) => {
  const batch = wire('attach-orchestrator');
  const profile = { model: 'opus', tools: ['Read', 'Bash'], disallowed_tools: [], mcp_servers: {}, plugins: [], settings: {} };
  const { fake, answered } = await claude(t, 'orchestrator', [call('PostToolUse', 'Bash', { command: 'make' }), { hook_event_name: 'PreCompact', trigger: 'auto' }], { fence: batch.fence, execution: batch.execution, profile });
  assert.deepEqual(answered, []);
  assert.deepEqual(fake.asked, []);
});
