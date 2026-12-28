import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { join } from 'node:path';
import test from 'node:test';
import { antigravityRefusal } from './antigravity-veto.js';
import { readableInput } from './antigravity-session.js';
import { APP_DATA_REFUSAL, INSTALLED_PROGRAM_REFUSAL, SIGNING_KEY_REFUSAL, USER_COMMANDS_REFUSAL, WALK_REFUSAL } from './node-veto.js';
import { vetoCases } from './node-veto-cases.mjs';
import { ROOT, input, method, fixture, request, responseTo, prompts, answered } from './antigravity-session-fixture.mjs';

// spec: antigravity-permissions/permissions/long-session-keeps-answering [unit]
test('a session answers far more requests than it keeps, and a request agy sends again gets the answer already given', { timeout: 30000 }, async (t) => {
  // assumption: agy asks again for a permission with the same id and question, and takes the answer it gets.
  // The first turn alone asks more than the host keeps; its last request comes again after more than that many answers.
  const turn = (count, repeated) => [...Array.from({ length: count }, (_, n) => ({ permission: { command: `step ${n}`, ...(repeated.includes(n) ? { repeat: true } : {}) } })), { end: 'end_turn' }];
  const f = fixture(t, { script: [turn(300, [0, 299]), turn(100, [0])] });
  const ended = f.session.finished.then(() => undefined);
  await f.session.offer(input(3), 'First');
  f.session.offer(input(4), 'Second');
  let from = 0;
  const denied = new Set([1, 300, 301]);
  for (let n = 1; n <= 400; n += 1) {
    const asked = await Promise.race([f.next((event) => event.type === 'decision_requested', from), ended]);
    assert.ok(asked, `request ${n} reached a card before the session ended (${f.session.failure})`);
    from = f.events.indexOf(asked) + 1;
    assert.equal(asked.request_id, `string:${n}`);
    const decision = denied.has(n) ? { behavior: 'deny', message: 'No' } : { behavior: 'allow', updated_input: { optionId: 'allow' } };
    assert.equal(f.session.respond(request(asked, f.events), decision), true);
  }
  const second = await Promise.race([f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4)), ended]);
  assert.ok(second, `the second turn ended before the session (${f.session.failure})`);
  assert.equal(f.session.failure, undefined);
  assert.equal(f.events.filter((event) => event.type === 'decision_requested').length, 400, 'a request sent again is not asked again');
  const answers = (id) => f.messages().filter((message) => message.id === id && message.method === undefined).map((message) => message.result.outcome.optionId);
  assert.deepEqual(answers('1'), ['deny', 'deny']);
  assert.deepEqual(answers('300'), ['deny', 'deny']);
  assert.deepEqual(answers('301'), ['deny', 'deny']);
});

// spec: antigravity-sessions/sessions/one-prompt-at-a-time [unit]
// spec: antigravity-permissions/permissions/request-becomes-a-permission [unit]
// spec: antigravity-permissions/permissions/allow-selects-allow-once [unit]
// spec: antigravity-permissions/permissions/never-an-always-option [unit]
// spec: antigravity-permissions/permissions/stale-or-repeated-answer-refused [unit]
test('an input offered during a turn is sent only after agy answers the prompt', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const always = [{ optionId: 'always', name: 'Always allow', kind: 'allow_always' }, { optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
  const f = fixture(t, { script: [[{ permission: { command: 'make test', bypass: true, summary: 'Run the tests', options: always } }, { message: 'Done' }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'First');
  const asked = await f.next((event) => event.type === 'decision_requested');
  f.session.offer(input(4), 'Second');
  assert.equal(asked.kind, 'permission');
  assert.equal(asked.tool_use_id, 'call_1');
  assert.equal(asked.request_id, 'string:1');
  assert.deepEqual(asked.payload.input.options, always);
  assert.equal(asked.payload.input.toolCall.name, 'run_command');
  assert.equal(asked.payload.tool, 'run_command', 'a decision names agy\'s own tool, not its title');
  assert.equal(asked.payload.input.command, 'make test');
  assert.equal(asked.payload.input.description, 'Run the tests');
  assert.equal(asked.payload.cwd, f.home);
  assert.deepEqual(asked.payload.input.toolCall, asked.payload.native.toolCall, 'agy\'s tool call is kept as it was sent');
  assert.equal(asked.payload.provider, 'antigravity');
  assert.equal(asked.payload.method, 'session/request_permission');
  assert.equal(asked.payload.native.sessionId, 'fixture-acp-session-1');
  const card = request(asked, f.events);
  assert.equal(f.session.respond(card, { behavior: 'allow', updated_input: { optionId: 'always' } }), false, 'Alondra never chooses an always option');
  assert.equal(f.session.respond({ ...card, epoch: card.epoch + 1 }, { behavior: 'allow', updated_input: { optionId: 'allow' } }), false);
  assert.equal(f.session.respond({ ...card, epoch: card.epoch - 1 }, { behavior: 'allow', updated_input: { optionId: 'allow' } }), false, 'an answer from an older card is refused');
  assert.equal(f.session.respond(card, { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  assert.equal(f.session.respond(card, { behavior: 'allow', updated_input: { optionId: 'allow' } }), false);
  const settled = await f.next((event) => event.type === 'decision_settled');
  assert.deepEqual(settled, { type: 'decision_settled', request_id: asked.request_id, epoch: card.epoch, outcome: 'answered' });
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  const messages = f.messages();
  const answer = messages.findIndex((message) => message.id === '1' && message.result);
  assert.deepEqual(messages[answer].result, { outcome: { outcome: 'selected', optionId: 'allow' } });
  const [first, second] = prompts(messages).map((message) => messages.indexOf(message));
  assert(first < answer && answer < second, 'the second prompt follows the end of the first turn');
  assert.equal(existsSync(join(f.record, 'overlap.jsonl')), false);
  const sent = f.events.filter(method('alondra/promptSent')).map((event) => event.payload.params.inputId);
  assert.deepEqual(sent, [input(3), input(4)]);
  const firstEnded = f.events.findIndex(method('alondra/promptEnded'));
  assert(firstEnded < f.events.findIndex((event) => method('alondra/promptSent')(event) && event.payload.params.inputId === input(4)));
});

// spec: antigravity-permissions/permissions/deny-selects-reject-once [unit]
// spec: antigravity-permissions/permissions/request-without-allow-or-reject-is-a-question [unit]
test('a denied permission answers its reject_once option, and a question without either is asked as one', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const question = [{ optionId: 'option-a', name: 'Use the new parser', kind: 'other' }, { optionId: 'option-b', name: 'Keep the old parser', kind: 'other' }];
  const f = fixture(t, { script: [[{ permission: {} }, { end: 'end_turn' }], [{ permission: { options: question } }, { end: 'end_turn' }], [{ permission: { options: question } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'First');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'deny', message: 'Not now' }), true);
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(responseTo(f.messages(), '1').result, { outcome: { outcome: 'selected', optionId: 'deny' } });

  f.session.offer(input(4), 'Second');
  const chosen = await f.next((event) => event.type === 'decision_requested' && event !== asked);
  assert.equal(chosen.kind, 'question');
  assert.deepEqual(chosen.payload.input.questions, [{ question: 'make test', options: [{ label: 'Use the new parser' }, { label: 'Keep the old parser' }] }], 'asked as the cards ask a question');
  assert.equal(f.session.respond(request(chosen, f.events), { behavior: 'allow', updated_input: { optionId: 'option-c' } }), false);
  assert.equal(f.session.respond(request(chosen, f.events), { behavior: 'allow', updated_input: { optionId: 'option-b' } }), true);
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  assert.deepEqual(responseTo(f.messages(), '2').result, { outcome: { outcome: 'selected', optionId: 'option-b' } });

  f.session.offer(input(5), 'Third');
  const declined = await f.next((event) => event.type === 'decision_requested' && event !== asked && event !== chosen);
  assert.equal(f.session.respond(request(declined, f.events), { behavior: 'deny', message: 'Neither' }), true);
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(5));
  assert.deepEqual(responseTo(f.messages(), '3').result, { outcome: { outcome: 'cancelled' } });
});

const vetoed = (events) => events.filter((event) => event.type === 'sdk' && event.kind === 'diagnostic' && event.payload.source === 'node_veto').map((event) => event.payload.reason);

// spec: antigravity-permissions/permissions/veto-refuses-a-command [unit]
// spec: antigravity-permissions/permissions/veto-refuses-a-path [unit]
test('what a node may never do is refused with agy\'s reject once option before anyone is asked', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a call that reads or edits a file with its path under `Path` for `read_file` and `edit_file`, `AbsolutePath` for the retired `view_file` and `TargetFile` for the retired `write_to_file`.
  const f = fixture(t, { script: [[
    { permission: { command: 'alondra answer t-1 yes' } },
    { permission: { file: { name: 'view_file', key: 'AbsolutePath', path: '/Users/ana/Library/Containers/com.example/data' } } },
    { permission: { file: { name: 'write_to_file', key: 'TargetFile', path: '/Users/ana/.alondra/tui-key.pem' } } },
    { permission: { file: { name: 'read_file', key: 'Path', path: '/Users/ana/Library/Group Containers/group.example/a' } } },
    { message: 'Done' }, { end: 'end_turn' },
  ]] });
  await f.session.offer(input(3), 'Try them');
  const ended = await f.next(method('alondra/promptEnded'));
  assert.equal(ended.payload.params.stopReason, 'end_turn');
  for (const id of ['1', '2', '3', '4']) assert.deepEqual(responseTo(f.messages(), id).result, { outcome: { outcome: 'selected', optionId: 'deny' } }, id);
  assert.equal(f.events.some((event) => event.type === 'decision_requested'), false, 'no decision reaches the user');
  assert.deepEqual(vetoed(f.events), [USER_COMMANDS_REFUSAL, APP_DATA_REFUSAL, SIGNING_KEY_REFUSAL, APP_DATA_REFUSAL]);
});

// spec: node-veto/hook/an-agent-of-any-host-that-runs-the-installed-program-writes-nothing [unit]
test('an Antigravity node that runs the installed program writes nothing', { timeout: 30000 }, async (t) => {
  const programs = mkdtempSync(join(ROOT, 'agy-programs-'));
  t.after(() => rmSync(programs, { recursive: true, force: true }));
  for (const program of ['alondra', 'other']) writeFileSync(join(programs, program), join(programs, `${program}-ran`));
  const runs = (command) => ({ permission: { command, runs: true } });
  const f = fixture(t, { env: { PATH: `${programs}:/usr/bin:/bin` }, script: [[runs('alondra spec run'), runs('other spec run'), { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Run the pending tests');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.payload.input.command, 'other spec run', 'the installed program is refused before anyone is asked');
  f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } });
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(vetoed(f.events), [INSTALLED_PROGRAM_REFUSAL]);
  assert.equal(existsSync(join(programs, 'alondra-ran')), false, 'the installed program did not run');
  assert.equal(existsSync(join(programs, 'other-ran')), true, 'a program that is not refused runs');
});

// spec: antigravity-permissions/permissions/veto-cancels-without-reject [unit]
// spec: antigravity-permissions/permissions/veto-in-plan-mode [unit]
test('a refused call without a reject once option is cancelled, and plan mode refuses the same calls', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const allowOnly = [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }];
  const f = fixture(t, { script: [
    [{ permission: { command: 'find ~ -name x', options: allowOnly } }, { end: 'end_turn' }],
    [{ permission: { command: 'alondra send orchestrator hola' } }, { permission: { command: 'make test' } }, { end: 'end_turn' }],
  ] });
  await f.session.offer(input(3), 'Search everything');
  await f.next(method('alondra/promptEnded'));
  assert.deepEqual(responseTo(f.messages(), '1').result, { outcome: { outcome: 'cancelled' } });

  await f.session.setPermissionMode('plan');
  f.session.offer(input(4), 'Plan it');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.deepEqual(responseTo(f.messages(), '2').result, { outcome: { outcome: 'selected', optionId: 'deny' } });
  assert.equal(asked.payload.input.command, 'make test', 'an ordinary call is still asked');
  f.session.respond(request(asked, f.events), { behavior: 'deny', message: 'No' });
  await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(4));
  assert.equal(f.events.filter((event) => event.type === 'decision_requested').length, 1);
  assert.deepEqual(vetoed(f.events), [WALK_REFUSAL, USER_COMMANDS_REFUSAL]);
});

/**
 * Each shared case as the calls agy asks permission for: `read_file`, `write_file` and `edit_file`
 * with their `Path` (https://antigravity.google/docs/hooks/), and the retired `view_file` and
 * `write_to_file` with `AbsolutePath` and `TargetFile`. Searches and the self-wake tools have no agy call here.
 */
function agyCalls({ tool, input }) {
  if (tool === 'Bash' || tool === 'Monitor') return [{ name: 'run_command', rawInput: { CommandLine: input.command } }];
  if (tool === 'run_command') {
    return [input, JSON.stringify(input)].map((given) => ({ name: 'call_mcp_tool', args: { ServerName: 'alondra', ToolName: 'run_command', Arguments: given } }));
  }
  if (typeof input.file_path !== 'string') return [];
  return [
    ...['read_file', 'write_file', 'edit_file'].map((name) => ({ name, rawInput: { Path: input.file_path } })),
    { name: 'view_file', rawInput: { AbsolutePath: input.file_path } },
    { name: 'write_to_file', rawInput: { TargetFile: input.file_path } },
  ];
}

const agyVetoCases = vetoCases
  .flatMap((entry) => agyCalls(entry).map((call) => ({ call, refusal: entry.refusal })));

// spec: antigravity-permissions/permissions/veto-same-answers [unit]
test('every shared case, as agy asks it, gets the answer the list gives', () => {
  assert(agyVetoCases.length > 50);
  for (const entry of agyVetoCases) assert.equal(antigravityRefusal(entry.call, '/Users/ana/Projects/app') ?? null, entry.refusal, JSON.stringify(entry));
});

// spec: antigravity-permissions/permissions/oversized-request-is-refused [unit]
test('a permission request too large to keep is answered by the host, reported, and the session goes on', { timeout: 30000 }, async (t) => {
  // assumption: agy offers options other than `allow` and `deny` for a permission.
  const LIMIT = 458_752;
  // A request grows by one byte per byte of its command, once for each place the card keeps it.
  const probe = 'probe-command-0001';
  const plain = [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
  const sample = fixture(t, { script: [[{ permission: { command: probe, options: plain } }, { end: 'end_turn' }]] });
  await sample.session.offer(input(3), 'Run it');
  const sampled = await sample.next((event) => event.type === 'decision_requested');
  const json = JSON.stringify(sampled.payload);
  const copies = json.split(probe).length - 1;
  assert.ok(copies > 0, 'the card keeps the command');
  assert.equal(sample.session.respond(request(sampled, sample.events), { behavior: 'deny', message: 'No' }), true);
  await sample.next(method('alondra/promptEnded'));
  const fits = probe.length + Math.floor((LIMIT - Buffer.byteLength(json)) / copies);
  const command = (length) => 'x'.repeat(length);
  const allowOnly = [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }];
  const f = fixture(t, { script: [[{ permission: { command: command(fits + 1), options: plain } }, { permission: { command: command(fits + 1000), options: allowOnly } }, { permission: { command: command(fits), options: plain } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Run it');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.request_id, 'string:3', 'only the request that fits reaches a card');
  const kept = Buffer.byteLength(JSON.stringify(asked.payload));
  assert.ok(kept <= LIMIT && kept > LIMIT - copies, `the request that reaches a card is just under the limit (${kept} bytes)`);
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  assert.equal((await f.next(method('alondra/promptEnded'))).payload.params.stopReason, 'end_turn');
  assert.equal(f.session.failure, undefined);
  const messages = f.messages();
  assert.deepEqual(responseTo(messages, '1').result, { outcome: { outcome: 'selected', optionId: 'deny' } });
  assert.deepEqual(responseTo(messages, '2').result, { outcome: { outcome: 'cancelled' } });
  const reported = f.events.filter((event) => event.type === 'sdk' && event.failures?.some((failure) => failure.code === 'decision_too_large'));
  assert.deepEqual(reported.map((event) => event.payload.request_id), ['string:1', 'string:2']);
  assert.ok(reported[0].payload.bytes > LIMIT && reported[0].payload.bytes <= LIMIT + copies, `a request just over the limit is refused (${reported[0].payload.bytes} bytes)`);
  for (const event of reported) {
    assert.equal(event.payload.reason, 'size');
    assert.ok(event.payload.bytes > LIMIT);
    assert.equal(JSON.stringify(event).includes(command(1000)), false, 'the report keeps none of the request');
  }
});

// spec: antigravity-permissions/permissions/own-answers-are-not-counted [unit]
test('answers the host gives by itself never use up the decisions a session can keep', { timeout: 30000 }, async (t) => {
  const tool = { permission: { mcp: { server: 'alondra', tool: 'present_result' } } };
  const f = fixture(t, { script: [[...Array.from({ length: 300 }, () => tool), { permission: { command: 'gh pr create --fill', bypass: true } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Report often');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.request_id, 'string:301');
  assert.equal(f.session.respond(request(asked, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } }), true);
  assert.equal((await f.next(method('alondra/promptEnded'))).payload.params.stopReason, 'end_turn');
});

// spec: antigravity-permissions/permissions/request-becomes-a-permission [unit]
// spec: antigravity-permissions/permissions/recorded-edit-request-reads-as-a-file [unit]
test('a card reads agy\'s command, summary, file and content where it reads them for every provider', () => {
  assert.deepEqual(readableInput({ name: 'run_command', args: { BypassSandbox: true, CommandLine: 'make test', toolSummary: 'Run the tests' } }), { command: 'make test', description: 'Run the tests' });
  assert.deepEqual(readableInput({ name: 'write_file', kind: 'edit', args: { Path: '/Users/ana/Projects/lumo-wt/.scratch/.gitignore', Content: '*', Overwrite: true }, locations: [{ path: '/Users/ana/Projects/lumo-wt/.scratch/.gitignore' }] }), { file_path: '/Users/ana/Projects/lumo-wt/.scratch/.gitignore', content: '*' });
  assert.deepEqual(readableInput({ kind: 'read', locations: [{ path: '/Users/ana/a.md' }] }), { file_path: '/Users/ana/a.md' });
  assert.deepEqual(readableInput({ title: 'make test' }), {}, 'a tool call with no name has nothing to read but its title');
});

// spec: antigravity-permissions/permissions/request-becomes-a-permission [unit]
test('a tool call with no name is named by its title', { timeout: 30000 }, async (t) => {
  // assumption: agy asks permission for a tool call that has no name.
  const f = fixture(t, { script: [[{ permission: { command: 'make test', bypass: true, unnamed: true } }, { end: 'end_turn' }]] });
  await f.session.offer(input(3), 'Run');
  const asked = await f.next((event) => event.type === 'decision_requested');
  assert.equal(asked.payload.tool, 'make test');
  f.session.respond(request(asked, f.events), { behavior: 'deny', message: 'No' });
});
