import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test, { after } from 'node:test';
import { ownedHosts } from './owned-host.mjs';
import { APP_DATA_REFUSAL, INSTALLED_PROGRAM_REFUSAL, SIGNING_KEY_REFUSAL, USER_COMMANDS_REFUSAL } from './node-veto.js';

const { wire, startHost, own, lines, cleanup } = ownedHosts('nv-');
const batch = wire('attach-orchestrator');
const orchestrator = { model: 'opus', tools: ['Read', 'Bash'], disallowed_tools: [], mcp_servers: {}, plugins: [], settings: {} };
const offered = { status: 'accepted', phase: 'offered' };
const input = (n) => `00000000-0000-4000-8000-0000000002${String(n).padStart(2, '0')}`;
const denials = (host) => lines(host.capture + '.denials');
const decisions = (host) => lines(host.capture + '.decisions');
const launched = (host) => JSON.parse(readFileSync(host.capture, 'utf8'));
const requested = (owner) => owner.frames.filter((frame) => frame.body.type === 'event' && frame.body.observation.type === 'decision_requested');

/** One turn of a session: the prompt opens it, and its result ends it, or a decision it asks for stops it. */
async function turn(name, prompt, options = {}) {
  const host = startHost(name, options);
  const owner = await own(host);
  assert.deepEqual((await owner.command({ type: 'start', cwd: host.config.native.cwd, input_id: input(1), prompt })).outcome, offered, host.stderr());
  await Promise.race([owner.sdk('result', (payload) => payload.user_message_uuid === input(1)), owner.event('decision_requested')]);
  return { host, owner };
}

/** What Claude read back for the call: the denial the hook gave, as the tool's result. */
function toolResult(owner) {
  const frame = owner.frames.find((candidate) => candidate.body.type === 'event' && candidate.body.observation.type === 'sdk'
  && candidate.body.observation.payload.type === 'user' && candidate.body.observation.payload.message?.content?.[0]?.type === 'tool_result');
  return frame?.body.observation.payload.message.content[0];
}

const folder = mkdtempSync(join(process.env.TEST_TMPDIR ?? tmpdir(), 'nv-programs-'));
after(async () => { rmSync(folder, { recursive: true, force: true }); await cleanup(); });

// spec: node-veto/hook/auto-approved-refused [unit]
test('a call the auto mode approves is refused before it runs', async () => {
  const { host, owner } = await turn('auto', 'decide:bash cat ~/Library/Containers/com.example.notes/data');
  const { args } = launched(host);
  assert(args.includes('--permission-mode=auto') || args[args.indexOf('--permission-mode') + 1] === 'auto', `the session runs in auto mode: ${args.join(' ')}`);
  assert.deepEqual(denials(host), [{ tool_name: 'Bash', tool_use_id: 'toolu_fixture_1', reason: APP_DATA_REFUSAL }], host.stderr());
  assert.deepEqual(toolResult(owner), { type: 'tool_result', tool_use_id: 'toolu_fixture_1', is_error: true, content: APP_DATA_REFUSAL });
  assert.deepEqual(requested(owner), [], 'the host asks the daemon for no decision about a refused call');
  assert.deepEqual(decisions(host), [], 'and Claude never asks for one');
});

// spec: node-veto/hook/subagent-refused [unit]
test("a subagent's call is refused the same way", async () => {
  const { host, owner } = await turn('subagent', 'decide:subagent-bash alondra answer t-1 yes');
  assert.deepEqual(denials(host), [{ tool_name: 'Bash', tool_use_id: 'toolu_fixture_1', reason: USER_COMMANDS_REFUSAL, agent_id: 'fixture-agent-1', agent_type: 'general-purpose' }], host.stderr());
  assert.equal(toolResult(owner).content, USER_COMMANDS_REFUSAL);
  assert.deepEqual(requested(owner), []);
});

// spec: node-veto/hook/an-agent-of-any-host-that-runs-the-installed-program-writes-nothing [unit]
test('an agent, a subagent or the orchestrator that runs the installed program writes nothing', async () => {
  for (const [name, scenario, options] of [
    ['agent-installed', 'approved-bash', {}],
    ['subagent-installed', 'subagent-approved-bash', {}],
    ['orchestrator-installed', 'approved-bash', { fence: batch.fence, execution: batch.execution, profile: orchestrator }],
  ]) {
    const programs = join(folder, name); mkdirSync(programs, { recursive: true });
    const written = join(programs, 'written');
    for (const program of ['alondra', 'other']) writeFileSync(join(programs, program), written);
    const nativeEnv = { PATH: `${programs}:/usr/bin:/bin` };
    const { host, owner } = await turn(name, `decide:${scenario} alondra spec run`, { ...options, nativeEnv });
    assert.deepEqual(denials(host).map(({ reason }) => reason), [INSTALLED_PROGRAM_REFUSAL], host.stderr());
    assert.equal(toolResult(owner).content, INSTALLED_PROGRAM_REFUSAL);
    assert.equal(existsSync(written), false, `${name}: the program did not run`);
    await turn(`${name}-other`, `decide:${scenario} other spec run`, { ...options, nativeEnv });
    assert.equal(existsSync(written), true, `${name}: a program that is not refused runs`);
  }
});

// spec: node-veto/hook/orchestrator-refused [unit]
test("the orchestrator's call is refused the same way", async () => {
  const { host, owner } = await turn('orchestrator', 'decide:read /Users/ana/.alondra/tui-key.pem', { fence: batch.fence, execution: batch.execution, profile: orchestrator });
  assert.deepEqual(denials(host), [{ tool_name: 'Read', tool_use_id: 'toolu_fixture_1', reason: SIGNING_KEY_REFUSAL }], host.stderr());
  assert.equal(toolResult(owner).content, SIGNING_KEY_REFUSAL);
  assert.deepEqual(requested(owner), []);
});

// spec: node-veto/hook/ordinary-call-goes-on [unit]
test('an ordinary call goes on to the permission flow', async () => {
  const host = startHost('ordinary');
  const owner = await own(host);
  assert.deepEqual((await owner.command({ type: 'start', cwd: host.config.native.cwd, input_id: input(1), prompt: 'decide:bash make test' })).outcome, offered, host.stderr());
  const asked = (await owner.event('decision_requested')).body.observation;
  assert.equal(asked.kind, 'permission');
  assert.deepEqual(asked.payload.input, { command: 'make test' }, 'the call reaches the permission flow');
  assert.deepEqual(denials(host), []);
});

// spec: node-veto/hook/failed-check-goes-on [unit]
test('a check that fails lets the call go on', async () => {
  const host = startHost('failing', { nativeEnv: { FIXTURE_VETO_FAILS: '1' } });
  const owner = await own(host);
  assert.deepEqual((await owner.command({ type: 'start', cwd: host.config.native.cwd, input_id: input(1), prompt: 'decide:bash make test' })).outcome, offered, host.stderr());
  const asked = (await owner.event('decision_requested')).body.observation;
  assert.deepEqual(asked.payload.input, { command: 'make test' }, 'a veto that throws lets the call go on to the permission flow');
  assert.deepEqual(denials(host), []);
});

// spec: node-veto/hook/no-self-wake-tools [unit]
test('Claude sessions start without the tools that schedule their own wake', async () => {
  const { host: task } = await turn('task-tools', 'hello', { worker: { plugins: [], settings: {}, disallowed_tools: ['WebFetch'] } });
  const taskTools = launched(task).disallowed_tools;
  for (const tool of ['WebFetch', 'CronCreate', 'ScheduleWakeup']) assert(taskTools.includes(tool), JSON.stringify(taskTools));
  const { host: orchestrating } = await turn('orchestrator-tools', 'hello', { fence: batch.fence, execution: batch.execution, profile: { ...orchestrator, disallowed_tools: ['AskUserQuestion'] } });
  const orchestratorTools = launched(orchestrating).disallowed_tools;
  for (const tool of ['AskUserQuestion', 'CronCreate', 'ScheduleWakeup']) assert(orchestratorTools.includes(tool), JSON.stringify(orchestratorTools));
});
