// implements: antigravity-host
// implements: antigravity/conformance/unmeasured-behaviour-is-an-assumption
// A fake `agy` for the Antigravity host's tests, run by the test's own Node. It speaks ACP over
// stdio and records what it receives under ALONDRA_FAKE_AGY_RECORD. Each prompt follows the
// steps of ALONDRA_FAKE_AGY_SCRIPT (a JSON array with one array of steps per prompt); every wait
// is on a message from the host, never on a timer.
//
// It does only what a real agy was seen to do. What it does that was never measured on a real agy is
// an assumption: it calls `assume` with the claim where it does it, which records the claim under
// ALONDRA_FAKE_AGY_RECORD, and each test names the claims the fake made for it with
// `// assumption: <claim>` comments, checked against that record (docs/reference/antigravity.md).
// A fault a test turns on to exercise Alondra's own defences (agy ignoring SIGTERM, never answering
// a cancel, never replying, exiting in the middle of a call) is no claim about agy: the fake calls
// `inject` with it where it makes it, which records it apart, and makes it only when a test asks.
// What the host never asks of agy is not faked: a request for it ends the fake.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, chmodSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const env = process.env;
const args = process.argv.slice(2);
const version = env.ALONDRA_FAKE_AGY_VERSION ?? '1.5.14';
const RECORDED_VALUES = ['TMPDIR', 'GEMINI_HOME', 'AGY_CLI_DISABLE_AUTO_UPDATE', 'AGY_ACP_FORCE_FILE_STORAGE', 'AGY_ADC_AUTH', 'SSH_CONNECTION', 'GOOGLE_CLOUD_PROJECT', 'GOOGLE_CLOUD_QUOTA_PROJECT', 'GOOGLE_CLOUD_LOCATION', 'GOOGLE_APPLICATION_CREDENTIALS'];

function record(name, value) {
  if (env.ALONDRA_FAKE_AGY_RECORD) appendFileSync(join(env.ALONDRA_FAKE_AGY_RECORD, name), JSON.stringify(value) + '\n');
}
const matches = (name) => env[name] === undefined ? null : env[name] === env.ALONDRA_FAKE_AGY_EXPECTED_KEY;
const digest = (name) => env[name] === undefined ? null : createHash('sha256').update(env[name]).digest('hex');
// Where Google's client libraries look for Application Default Credentials: the file
// GOOGLE_APPLICATION_CREDENTIALS names, else gcloud's own under HOME.
const defaultCredentials = () => (env.GOOGLE_APPLICATION_CREDENTIALS && existsSync(env.GOOGLE_APPLICATION_CREDENTIALS)) || (env.HOME && existsSync(join(env.HOME, '.config', 'gcloud', 'application_default_credentials.json')));
const assume = (claim) => record('assumptions.jsonl', claim);
const inject = (fault) => record('faults.jsonl', fault);
const unfaked = (what) => { process.stderr.write(`fake agy: ${what} is not faked\n`); process.exit(2); };
let tmpdirMode = null;
try { if (env.TMPDIR) { const meta = statSync(env.TMPDIR); tmpdirMode = meta.isDirectory() ? meta.mode & 0o777 : null; } } catch { tmpdirMode = null; }
record('starts.jsonl', {
  argv: args, cwd: process.cwd(), pid: process.pid, names: Object.keys(env).sort(),
  values: Object.fromEntries(RECORDED_VALUES.filter((key) => key in env).map((key) => [key, env[key]])),
  geminiKeyMatches: matches('GEMINI_API_KEY'), googleKeyMatches: matches('GOOGLE_API_KEY'), tmpdirMode,
  // A digest, so a test checks which key arrived without the key reaching the record.
  geminiKeySha256: digest('GEMINI_API_KEY'), googleKeySha256: digest('GOOGLE_API_KEY'),
});
// A folder of agy's TMPDIR the host cannot empty, as one a tool left read-only.
if (env.ALONDRA_FAKE_AGY_LOCKED_TMPDIR === '1' && env.TMPDIR) {
  inject('a folder of agy\'s TMPDIR the host cannot empty');
  const locked = join(env.TMPDIR, 'locked');
  mkdirSync(locked, { recursive: true }); writeFileSync(join(locked, 'kept'), ''); chmodSync(locked, 0o500);
}

// The fake stands only for `agy acp`; a test that runs it as anything else made a mistake, which ends it.
if (args[0] !== 'acp') { process.stderr.write('fake agy: only `acp` is faked\n'); process.exit(2); }

const send = (message) => writeSync(1, JSON.stringify({ jsonrpc: '2.0', ...message }) + '\n');
const reply = (id, result) => send({ id, result });
const refuse = (id, code, message, data) => send({ id, error: { code, message, ...(data ? { data } : {}) } });
const given = env.ALONDRA_FAKE_AGY_SCRIPT ?? '[]';
// A script too large for one environment variable on Linux arrives as `@file`.
const script = JSON.parse(given.startsWith('@') ? readFileSync(given.slice(1), 'utf8') : given);
const defaultTurn = [{ message: 'Hello from Antigravity' }, { end: 'end_turn' }];
const state = { model: 'gemini-4-carbon', level: 'medium', mode: 'default', session: env.ALONDRA_FAKE_AGY_SESSION_ID ?? 'fixture-acp-session-1', prompts: 0, requests: 0, tools: 0, ignoringTerm: false };
const MODELS = { 'gemini-4-carbon': 'Gemini 4 Carbon', 'gemini-4-neon': 'Gemini 4 Neon', 'fixture-model-extra': 'Fixture Extra' };
const LEVELS = { 'gemini-4-carbon': ['low', 'medium', 'high'], 'gemini-4-neon': ['low', 'medium', 'high', 'xhigh'], 'fixture-model-extra': ['low', 'medium', 'extra'] };
// agy 1.6.1 offers the modes `default`, `accept-edits` and `plan` over ACP and refuses `auto`, as
// measured; a test may take `accept-edits` out.
const MODES = (env.ALONDRA_FAKE_AGY_MODES ?? 'default,accept-edits,plan').split(',');
if (!MODES.includes('accept-edits')) inject('agy offers no `accept-edits` mode');
if (!MODES.includes('plan')) inject('agy offers no `plan` mode');
const configOptions = () => {
  if (state.model === 'fixture-model-extra') assume("agy offers a model whose thinking levels include one with the value `extra`.");
  return [
  { id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: state.model, options: Object.entries(MODELS).map(([value, name]) => ({ value, name })) },
  { id: 'thought_level', name: 'Thinking', category: 'thought_level', type: 'select', currentValue: state.level, options: LEVELS[state.model].map((value) => ({ value, name: value === 'xhigh' ? 'Extra' : value })) },
  ];
};
const opened = () => ({
  sessionId: state.session,
  // agy lists each model once per thinking level, as measured; the host reads its config options instead.
  // The `extra` level a test model offers is listed only where that model is selected, in its config options.
  models: { availableModels: Object.entries(MODELS).flatMap(([model, name]) => LEVELS[model].filter((level) => level !== 'extra').map((level) => ({ modelId: `${model}-${level}`, name: `${name} (${level === 'xhigh' ? 'XHigh' : level[0].toUpperCase() + level.slice(1)})` }))), currentModelId: `${state.model}-${state.level}` },
  modes: { currentModeId: state.mode, availableModes: MODES.map((id) => ({ id, name: id })) },
  configOptions: configOptions(),
});
// Whether agy starts the MCP servers of its session, only where a test sets ALONDRA_FAKE_AGY_MCP:
// `starts`, `never`, or `second_start` for an agy that starts them from its second start on. It
// records the start of each server, whose notice to the daemon the test then gives.
function startMcpServers(servers = []) {
  const behaviour = env.ALONDRA_FAKE_AGY_MCP;
  if (behaviour === undefined) return;
  const start = readFileSync(join(env.ALONDRA_FAKE_AGY_RECORD, 'starts.jsonl'), 'utf8').trim().split('\n').length;
  if (behaviour === 'never' || (behaviour === 'second_start' && start < 2)) {
    assume("agy accepts in `session/new` an MCP server its organization does not allow, never starts it and reports no error.");
    return;
  }
  assume("agy starts the MCP servers of its session as the session opens, before its first turn ends.");
  for (const { name } of servers) record('mcp.jsonl', { name, start });
}
const update = (sessionUpdate) => send({ method: 'session/update', params: { sessionId: state.session, update: sessionUpdate } });
const waiting = new Map();
let current;

function answerRequest(id) {
  return new Promise((resolve) => waiting.set(String(id), resolve));
}
// agy names a command `run_command`, gives it `kind` `execute` and titles it with its command line;
// its arguments, in `args` and again in `rawInput`, hold the command line, whether it leaves the
// sandbox and the summary the model gives it, as measured on agy 1.6.1. A call without a boolean
// `BypassSandbox` is a fault a test turns on.
function executeCall(command, { bypass, summary } = {}) {
  if (typeof bypass !== 'boolean') inject('agy asks for a `run_command` whose `BypassSandbox` is missing or not a boolean');
  const args = { ...(bypass === undefined ? {} : { BypassSandbox: bypass }), CommandLine: command, ...(summary ? { toolSummary: summary } : {}) };
  return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'run_command', args, status: 'in_progress', kind: 'execute', title: command, rawInput: args };
}
// agy calls a tool of an MCP server through its own tool `call_mcp_tool` of kind `execute`, titled with the
// tool's name, as measured on agy 1.6.1 (recordings/agy-mcp-tool-and-bypass-command.jsonl).
function mcpCall(server, tool) {
  if (server === undefined) inject('agy asks for a `call_mcp_tool` without `ServerName`');
  const args = { ...(server === undefined ? {} : { ServerName: server }), ToolName: tool, Arguments: {} };
  return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'call_mcp_tool', args, status: 'in_progress', kind: 'execute', title: `MCP Tool ${tool}`, rawInput: args };
}
// agy's `write_file` names its file in `Path` and in its locations, as measured. The other file tools
// take the names https://antigravity.google/docs/hooks/ gives, and `view_file` and `write_to_file` are retired.
function fileCall({ name, key, path }) {
  if (name !== undefined) {
    assume("agy asks permission for a call that reads or edits a file with its path under `Path` for `read_file` and `edit_file`, `AbsolutePath` for the retired `view_file` and `TargetFile` for the retired `write_to_file`.");
    const args = { [key]: path };
    return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name, args, status: 'in_progress', kind: name === 'read_file' || name === 'view_file' ? 'read' : 'edit', title: `File ${path}`, locations: [{ path }], rawInput: args };
  }
  if (state.cwd !== undefined && (path === state.cwd || path.startsWith(`${state.cwd}/`))) assume("agy asks permission for a `write_file` of a file inside its working folder while in `accept-edits`.");
  const args = { Content: '*\n', Path: path };
  return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'write_file', args, status: 'in_progress', kind: 'edit', title: `File ${path}`, locations: [{ path }], rawInput: args };
}
// agy completes a `run_command` with its output and exit code in `rawOutput`, and `call_mcp_tool` and
// `read_file` with their output as text in `rawOutput`, each with the output again as text content, as
// measured on agy 1.6.1 (recordings/agy-mcp-tool-and-bypass-command.jsonl, agy-update-steps.jsonl).
function completed(call) {
  const text = call.name === 'run_command' ? 'Command output:\nok\n' : 'ok\n';
  if (call.name !== 'run_command' && call.name !== 'call_mcp_tool' && call.name !== 'read_file') assume("agy completes an allowed call of a tool other than `run_command`, `call_mcp_tool` and `read_file` with its output as text in `rawOutput` and again as text content.");
  return { ...call, sessionUpdate: 'tool_call_update', status: 'completed', rawOutput: call.name === 'run_command' ? { output: text, exit_code: 0 } : text, content: [{ type: 'content', content: { type: 'text', text } }] };
}
/** A command that runs: its program, looked up on PATH, is a file that names the one it writes. */
function runProgram(command) {
  const program = env.PATH.split(':').map((folder) => join(folder, command.split(' ')[0])).find((path) => existsSync(path));
  if (program) writeFileSync(readFileSync(program, 'utf8').trim(), command);
}
/** agy's log of the session, `conversations/<session>.db` in its folder, that holds Google's errors, as measured. */
function logStep(type, payload) {
  assume("agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.");
  const folder = join(env.GEMINI_HOME ?? join(env.HOME, '.gemini'), 'antigravity-cli', 'conversations');
  mkdirSync(folder, { recursive: true });
  const { DatabaseSync } = process.getBuiltinModule('node:sqlite');
  const database = new DatabaseSync(join(folder, `${state.session}.db`));
  try {
    database.exec('CREATE TABLE IF NOT EXISTS steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, step_payload blob)');
    const next = database.prepare('SELECT coalesce(max(idx), -1) + 1 AS idx FROM steps').get().idx;
    database.prepare('INSERT INTO steps (idx, step_type, status, step_payload) VALUES (?, ?, 3, ?)').run(next, type, Buffer.from(payload ?? ''));
  } finally { database.close(); }
}
const USAGE = { inputTokens: 12505, outputTokens: 205, cachedReadTokens: 0, cachedWriteTokens: 0, thoughtTokens: 162, totalTokens: 12710 };
async function runPrompt(id) {
  const turn = script[state.prompts] ?? defaultTurn;
  state.prompts += 1;
  if (current) record('overlap.jsonl', { id });
  let cancel;
  current = { id, cancelled: false, cancel: new Promise((resolve) => { cancel = resolve; }) };
  current.onCancel = () => { current.cancelled = true; cancel(); };
  const mine = current;
  if (env.ALONDRA_FAKE_AGY_LOG === '1') logStep(14, 'user input');
  const finish = (stopReason) => {
    if (current === mine) current = undefined;
    // agy reports the turn's usage of the model just before it answers a prompt that ends with
    // `end_turn`, and that answer carries `usage`, as measured. Its field names were not measured,
    // so it names none unless a test scripts them.
    if (stopReason !== 'end_turn') assume("agy reports its usage with `usage_update` before it answers a prompt that does not end with `end_turn`.");
    update({ sessionUpdate: 'usage_update', used: USAGE.totalTokens, size: 1048576, _meta: { antigravity: { turnUsage: USAGE } } });
    const spent = turn.find((step) => step.usage)?.usage;
    if (spent) assume("agy answers a prompt with the tokens it spent in `usage`, as `inputTokens`, `outputTokens`, `cachedReadTokens` and `totalTokens`.");
    reply(id, stopReason === 'end_turn' || spent ? { stopReason, usage: spent ?? {} } : { stopReason });
  };
  for (const step of turn) {
    if (step.thought) {
      assume("agy reports a step's reasoning as `agent_thought_chunk` updates before its answer.");
      update({ sessionUpdate: 'agent_thought_chunk', content: { type: 'text', text: step.thought } });
    }
    if (step.message) update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: step.message.repeat(step.repeat ?? 1) + (step.then ?? '') } });
    // A command agy runs inside its sandbox without asking. Every recorded `run_command` left the
    // sandbox and was asked, so this one is an assumption.
    if (step.tool) {
      assume("agy runs a `run_command` whose `BypassSandbox` is false without asking, reports it `in_progress`, then `completed` with its output and exit code in `rawOutput` and the output again as text content.");
      const call = executeCall(step.tool, { bypass: false });
      update(call);
      update({ ...call, sessionUpdate: 'tool_call_update', status: 'completed', rawOutput: { output: 'Command output:\nhi\n', exit_code: 0 }, content: [{ type: 'content', content: { type: 'text', text: 'Command output:\nhi\n' } }] });
    }
    // agy keeps the turn's steps with its own tool `update_steps`, as measured.
    if (step.steps) {
      const args = { steps: step.steps };
      const call = { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'update_steps', args, status: 'in_progress', kind: 'other', title: 'Run update_steps', rawInput: args };
      update(call);
      update({ ...call, sessionUpdate: 'tool_call_update', status: 'completed' });
    }
    // An error step logged in a turn whose model then answers: a fault a test turns on.
    if (step.logError) inject('agy logs a used-up quota in a turn whose model then answers');
    if (step.logError) logStep(17, JSON.stringify({ '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason: 'QUOTA_EXHAUSTED', metadata: { quotaResetTimeStamp: step.logError.resetAt } }));
    // A used-up quota: agy says so as the turn's text, logs Google's error and answers the prompt
    // `end_turn` without any usage, as measured on agy 1.6.1; the exact words and payload are assumed.
    // Not logging it, or logging another reason, is a fault a test turns on.
    if (step.quota) {
      assume("agy says a used-up quota with the text `Quota pool exhausted…` and logs it as `RESOURCE_EXHAUSTED (code 429)` with the `google.rpc.ErrorInfo` of reason `QUOTA_EXHAUSTED` and its `quotaResetTimeStamp`.");
      if (step.quota.logged === false) inject('agy does not log a used-up quota it says');
      if (step.quota.reason !== undefined) inject('agy logs an ErrorInfo of another reason for a used-up quota');
      update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: '\n⚠ Quota pool exhausted. Contact your administrator to enable overages. Resets in 1h36m2s.\n' } });
      if (step.quota.logged !== false) {
        const info = { '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason: step.quota.reason ?? 'QUOTA_EXHAUSTED', domain: 'businessaicode.googleapis.com', metadata: { model: 'gemini-4-neon', quotaResetTimeStamp: step.quota.resetAt } };
        logStep(17, `RESOURCE_EXHAUSTED (code 429): Quota pool exhausted.\n${JSON.stringify({ error: { code: 429, details: [info], status: 'RESOURCE_EXHAUSTED' } }, null, 2)}*${JSON.stringify(info)}`);
      }
      if (current === mine) current = undefined;
      reply(id, { stopReason: 'end_turn' });
      return;
    }
    // A key Google refuses: agy says so as the turn's text, logs Google's error and answers the
    // prompt `end_turn` without any usage, as it does a used-up quota. The errors are those of
    // https://ai.google.dev/gemini-api/docs/troubleshooting and https://cloud.google.com/apis/design/errors.
    // With `unless_expected`, Google takes the key the test expects, so the turn goes on.
    if (step.refused && !(step.refused.unless_expected && matches('GEMINI_API_KEY'))) {
      assume("agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.");
      const { code, status, reason } = step.refused;
      update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: `\n⚠ ${status} (code ${code}): the request was refused.\n` } });
      const details = reason ? [{ '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason, domain: 'googleapis.com', metadata: { service: 'generativelanguage.googleapis.com' } }] : [];
      logStep(17, `${status} (code ${code}): the request was refused.\n${JSON.stringify({ error: { code, status, details } }, null, 2)}`);
      if (current === mine) current = undefined;
      reply(id, { stopReason: 'end_turn' });
      return;
    }
    // A process of agy's own, as a tool or an MCP server it starts, in agy's process group: it
    // ignores SIGTERM and records its PID under ALONDRA_FAKE_AGY_RECORD before the next step.
    if (step.child) {
      assume("a process agy starts stays in agy's process group.");
      inject('a process agy started ignores SIGTERM');
      const holder = "process.on('SIGTERM', () => {}); setInterval(() => {}, 1 << 30);";
      const child = spawn(process.execPath, ['-e', holder], { stdio: 'ignore' });
      record('children.jsonl', { pid: child.pid });
    }
    // Ignoring SIGTERM, the fake stays alive until SIGKILL even once stdin closes.
    if (step.ignoreTerm) { inject('agy ignores SIGTERM and stays alive after its input closes'); state.ignoringTerm = true; process.on('SIGTERM', () => {}); setInterval(() => {}, 1 << 30); }
    // agy reports a call it must ask for `in_progress`, then `pending` while it asks with
    // `session/request_permission` (carrying the tool call and the options it offers, `allow` and
    // `deny`), then `in_progress` once answered and `completed`, or `failed` with its output as text
    // when denied, as measured.
    // A command asked for leaves the sandbox (`BypassSandbox` true) unless the test says otherwise; `null` leaves the flag out.
    if (step.permission) {
      const request = String(++state.requests);
      const asked = step.permission;
      if (asked.options) assume("agy offers options other than `allow` and `deny` for a permission.");
      const options = asked.options ?? [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
      if (!asked.mcp && !asked.file && asked.bypass === false) assume("agy asks permission for a `run_command` whose `BypassSandbox` is false.");
      const call = asked.mcp ? mcpCall(asked.mcp.server, asked.mcp.tool) : asked.file ? fileCall(asked.file) : executeCall(asked.command ?? 'make test', { bypass: asked.bypass === undefined ? true : asked.bypass ?? undefined, summary: asked.summary });
      if (asked.unnamed) { assume("agy asks permission for a tool call that has no name."); delete call.name; }
      update(call);
      const pending = { ...call, sessionUpdate: 'tool_call_update', status: 'pending' };
      // The request carries the call as a `pending` `tool_call`, and only it holds a `write_file`'s diff, as measured.
      const toolCall = { ...call, status: 'pending', ...(call.name === 'write_file' ? { content: [{ type: 'diff', path: call.args.Path, newText: call.args.Content }] } : {}) };
      update(pending);
      const answered = answerRequest(request);
      send({ id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall, options } });
      const answer = await answered;
      if (step.permission.repeat) {
        assume("agy asks again for a permission with the same id and question, and takes the answer it gets.");
        const again = answerRequest(request);
        send({ id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall, options } });
        await again;
      }
      if (mine.cancelled) { assume("agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`."); finish('cancelled'); return; }
      const allowed = options.find((option) => option.optionId === answer?.result?.outcome?.optionId)?.kind?.startsWith('allow');
      update({ ...call, sessionUpdate: 'tool_call_update', status: 'in_progress' });
      if (allowed && asked.runs) runProgram(asked.command);
      update(allowed ? completed(call) : { ...call, sessionUpdate: 'tool_call_update', status: 'failed', rawOutput: `permission check failed for ${call.name}`, content: [{ type: 'content', content: { type: 'text', text: `permission check failed for ${call.name}` } }] });
    }
    if (step.hold) {
      await mine.cancel;
      if (step.hold.ignoreCancel) { inject('agy never answers `session/cancel`'); return; }
      assume("agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`.");
      finish('cancelled');
      return;
    }
    if (step.error) {
      assume("agy answers a prompt with a JSON-RPC error carrying structured `data`, such as a used-up quota in the shape a test gives it.");
      if (current === mine) current = undefined;
      refuse(id, step.error.code, step.error.message ?? 'fixture error', step.error.data);
      return;
    }
    if (step.end) { finish(step.end); return; }
  }
  finish('end_turn');
}

function request(message) {
  const { id, method, params = {} } = message;
  if (env.ALONDRA_FAKE_AGY_SILENT_ON === method) { inject(`agy never replies to \`${method}\``); return; }
  if (env.ALONDRA_FAKE_AGY_EXIT_ON === method) { inject(`agy exits in the middle of \`${method}\``); process.exit(3); }
  const signedOut = env.ALONDRA_FAKE_AGY_AUTH === 'signed_out';
  switch (method) {
    case 'initialize': {
      // agy answers `initialize` with this, as measured (docs/reference/antigravity.md); switches take parts out.
      if (env.ALONDRA_FAKE_AGY_NO_RESUME === '1') inject('agy does not advertise resuming a session');
      if (env.ALONDRA_FAKE_AGY_CLOSE === '0') inject('agy does not advertise closing a session');
      if (env.ALONDRA_FAKE_AGY_SYSTEM_PROMPT === '0') inject('agy does not advertise appending to its system prompt');
      if (env.ALONDRA_FAKE_AGY_PROTOCOL !== undefined) inject('agy answers with another protocol version');
      if ((env.ALONDRA_FAKE_AGY_AGENT_NAME ?? 'Antigravity ACP Server') !== 'Antigravity ACP Server') inject('another agent answers in place of agy');
      if (env.ALONDRA_FAKE_AGY_VERSION !== undefined) inject('agy reports the version a test gives it');
      if (!/\d/.test(version)) inject('agy reports no version Alondra can read');
      const sessionCapabilities = { ...(env.ALONDRA_FAKE_AGY_NO_RESUME === '1' ? {} : { resume: {} }), ...(env.ALONDRA_FAKE_AGY_CLOSE === '0' ? {} : { close: {} }), load: {}, list: {}, additionalDirectories: {} };
      reply(id, {
        protocolVersion: Number(env.ALONDRA_FAKE_AGY_PROTOCOL ?? 1),
        agentCapabilities: {
          loadSession: true, promptCapabilities: { image: true, audio: false, embeddedContext: true }, sessionCapabilities, auth: { logout: {} },
          _meta: { antigravity: { tier: true, ...(env.ALONDRA_FAKE_AGY_SYSTEM_PROMPT === '0' ? {} : { systemPrompt: { append: true } }) } },
        },
        agentInfo: { name: env.ALONDRA_FAKE_AGY_AGENT_NAME ?? 'Antigravity ACP Server', ...(version ? { version } : {}) },
        authMethods: [
          { id: 'oauth-personal', name: 'Log in with Google', description: 'Log in with your Google account' },
          { id: 'oauth-business', name: 'Log in with Gemini Enterprise', description: 'Log in with your Gemini Enterprise account' },
          { id: 'gemini-api-key', name: 'Gemini API key', description: 'Use an API key with Gemini Developer API' },
          { id: 'agent-platform', name: 'Gemini Enterprise Agent Platform', description: 'Use Gemini Enterprise Agent Platform (formerly Vertex AI) with Application Default Credentials' },
        ],
      });
      return;
    }
    case 'authenticate':
      // The host signs in only with a key or a Cloud project: a browser sign-in is not faked.
      if (params.methodId !== 'gemini-api-key' && params.methodId !== 'agent-platform') unfaked(`authenticate with ${params.methodId}`);
      // agy takes any key here: Google refuses a bad one only once a prompt reaches it.
      // Without a key, agy refuses at once, as measured.
      if (params.methodId === 'gemini-api-key' && !env.GEMINI_API_KEY) { refuse(id, -32602, 'GEMINI_API_KEY is not set; pass an API key in _meta.apiKey or set the GEMINI_API_KEY environment variable.'); return; }
      if (params.methodId === 'agent-platform') {
        // Without the project agy refuses at once, whatever credentials it has, as measured.
        if (env.GOOGLE_CLOUD_LOCATION && !env.GOOGLE_CLOUD_PROJECT) { refuse(id, -32602, 'A project and location from GOOGLE_CLOUD_PROJECT and GOOGLE_CLOUD_LOCATION or from settings.json gcp.project and gcp.location (with Application Default Credentials) must be set for Agent Platform authentication.'); return; }
        if (!env.GOOGLE_CLOUD_LOCATION) {
          assume("agy refuses `agent-platform` with -32602 when `GOOGLE_CLOUD_LOCATION` is missing, as its error text says.");
          refuse(id, -32602, 'A project and location from GOOGLE_CLOUD_PROJECT and GOOGLE_CLOUD_LOCATION or from settings.json gcp.project and gcp.location (with Application Default Credentials) must be set for Agent Platform authentication.'); return;
        }
        // Without Application Default Credentials it refuses too, even with a key, as measured.
        if (!defaultCredentials()) { refuse(id, -32603, "Couldn't sign in: failed to load Application Default Credentials: google: could not find default credentials."); return; }
      }
      if (params.methodId === 'agent-platform') assume("agy accepts `agent-platform` once it finds Application Default Credentials, without opening a browser sign-in.");
      reply(id, {});
      return;
    case 'session/new':
      // Not signed in, agy refuses a new session with -32000, as measured.
      if (signedOut) { refuse(id, -32000, 'Authentication required'); return; }
      state.cwd = params.cwd;
      startMcpServers(params.mcpServers);
      reply(id, opened());
      return;
    case 'session/resume':
      if (signedOut) { assume("agy refuses to resume a session of an account that is not signed in with -32000, as it refuses `session/new`."); refuse(id, -32000, 'Authentication required'); return; }
      // agy refuses to resume a session it does not hold with -32603, as measured.
      if (env.ALONDRA_FAKE_AGY_RESUME === 'unknown') { refuse(id, -32603, 'Internal error'); return; }
      state.session = params.sessionId;
      startMcpServers(params.mcpServers);
      // agy answers `session/resume` with the session's models, modes and config options, as `session/new` does, as measured.
      reply(id, opened());
      return;
    case 'session/set_config_option':
      // agy keeps the thinking level across a change of model when the new model offers it, as measured.
      if (params.configId === 'model' && LEVELS[params.value]) {
        state.model = params.value;
        if (!LEVELS[state.model].includes(state.level)) { assume("agy falls back to the thinking level `medium` when a new model does not offer the one it had."); state.level = 'medium'; }
      }
      else if (params.configId === 'thought_level' && LEVELS[state.model].includes(params.value)) state.level = params.value;
      else { assume("agy refuses a model or a thinking level it does not offer with -32602."); refuse(id, -32602, 'Invalid params'); return; }
      // agy answers a change of model or thinking level it offers with its config options, as measured.
      reply(id, { configOptions: configOptions() });
      return;
    case 'session/set_mode':
      // agy accepts `session/set_mode` for a mode it offers, as measured on agy 1.6.1.
      if (!MODES.includes(params.modeId)) { assume("agy refuses `session/set_mode` for a mode it does not offer with -32602."); refuse(id, -32602, 'Invalid params'); return; }
      state.mode = params.modeId;
      reply(id, {});
      return;
    case 'session/close':
      // agy answers `session/close` with an empty result, as measured.
      reply(id, {});
      return;
    case 'session/prompt':
      void runPrompt(id);
      return;
    // The host never loads or lists a session, though agy offers both.
    default:
      unfaked(method);
  }
}

const input = createInterface({ input: process.stdin });
input.on('line', (line) => {
  if (!line.trim()) return;
  const message = JSON.parse(line);
  record('messages.jsonl', message);
  if (typeof message.method === 'string' && message.id !== undefined) request(message);
  else if (typeof message.method === 'string') { if (message.method === 'session/cancel') current?.onCancel(); }
  else waiting.get(String(message.id))?.(message);
});
// agy ends when its input closes, as measured.
input.on('close', () => { if (!state.ignoringTerm) process.exit(0); });
