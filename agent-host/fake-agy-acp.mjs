// implements: antigravity-host
// implements: antigravity/conformance/unmeasured-behaviour-is-an-assumption
// A fake `agy` for the Antigravity host's tests, run by the test's own Node. It speaks ACP over
// stdio and records what it receives under ALONDRA_FAKE_AGY_RECORD. Each prompt follows the
// steps of ALONDRA_FAKE_AGY_SCRIPT (a JSON array with one array of steps per prompt); every wait
// is on a message from the host, never on a timer.
//
// BEHAVIOURS lists all it does, each with one class. `measured`: a real agy was seen doing it, and
// `says` quotes docs/reference/antigravity.md or a recording of a real session. `assumed`: nobody
// measured it, and each test names the claims the fake made for it with `// assumption: <claim>`
// comments. `fault`: no claim about agy, a failure to exercise Alondra's own defences, made only
// when a test sets the variable or the step `when` names. Whatever the fake does it does through
// `does`, or through a message that names its behaviour, and it does not start while one has no class.
// What the host never asks of agy is not faked: a request for it ends the fake.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, chmodSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const MCP_RECORDING = 'agy-mcp-tool-and-bypass-command.jsonl';
const BEHAVIOURS = {
  'answers-initialize': { measured: 'docs', says: 'answers as `agy` 1.5.17 did: protocol 1; loading, resuming, closing and listing sessions' },
  'takes-any-key': { measured: 'docs', says: '`authenticate` with `gemini-api-key` accepts any key' },
  'refuses-no-key': { measured: 'docs', says: 'and refuses with -32602 when no key reaches it' },
  'refuses-platform-without-project': { measured: 'docs', says: 'refuses at once with -32602 when `GOOGLE_CLOUD_PROJECT` is missing' },
  'refuses-platform-without-credentials': { measured: 'docs', says: 'with -32603 when no Application Default Credentials are found, even with a key' },
  'opens-session': { measured: 'docs', says: 'is answered with the session\'s models, modes and config options, as `session/new` is' },
  'lists-model-per-level': { measured: 'docs', says: 'each model is listed once per thinking level' },
  'offers-modes': { measured: 'docs', says: 'the session modes are `default`, `accept-edits` and `plan`' },
  'refuses-new-signed-out': { measured: 'docs', says: '`session/new` of an account that is not signed in is refused with -32000' },
  'resumes-session': { measured: 'docs', says: '`session/resume` keeps the conversation across processes' },
  'refuses-unknown-session': { measured: 'docs', says: 'is refused with -32603 for a session `agy` does not hold' },
  'changes-option': { measured: 'docs', says: 'a change of model or thinking level `agy` offers is answered with the session\'s config options' },
  'keeps-level': { measured: 'docs', says: 'a thinking level is kept across a change of model when the new model offers it' },
  'sets-mode': { measured: 'docs', says: '`session/set_mode` for one of them is accepted' },
  'closes-session': { measured: 'docs', says: '`session/close` with an empty result' },
  'ends-with-its-input': { measured: 'docs', says: '`agy` ends when its input closes' },
  'says-text': { measured: 'docs', says: 'the text of a turn arrives as `agent_message_chunk` updates' },
  'reports-usage': { measured: 'docs', says: '`usage_update` carries `_meta.antigravity.turnUsage` after each model call' },
  'ends-turn': { measured: 'docs', says: 'a prompt whose model answered carries `usage`' },
  'ends-used-up-turn': { measured: 'docs', says: 'a used-up quota answers with a message, `end_turn` and no usage' },
  'ends-refused-turn': { measured: 'docs', says: 'upstream errors from Google, including a refused key, arrive as that text, in a turn that ends with `end_turn`' },
  'calls-command': { measured: MCP_RECORDING, says: '"name":"run_command"' },
  'calls-mcp-tool': { measured: MCP_RECORDING, says: '"name":"call_mcp_tool"' },
  'writes-file': { measured: 'agy-edit-outside-denied.jsonl', says: '"name":"write_file"' },
  'keeps-steps': { measured: 'agy-update-steps.jsonl', says: '"name":"update_steps"' },
  'reports-call': { measured: 'docs', says: 'a tool call is first reported `in_progress`, then `pending` while its permission is asked, then `in_progress` and `completed` or `failed`' },
  'asks-permission': { measured: 'docs', says: 'a permission is asked with `session/request_permission`, string ids' },
  'completes-call': { measured: MCP_RECORDING, says: '"exit_code"' },
  'fails-denied-call': { measured: 'docs', says: 'a refused call\'s `rawOutput` is text' },

  'offers-extra-level': { assumed: "agy offers a model whose thinking levels include one with the value `extra`." },
  'never-starts-mcp-server': { assumed: "agy accepts in `session/new` an MCP server its organization does not allow, never starts it and reports no error." },
  'starts-mcp-servers': { assumed: "agy starts the MCP servers of its session as the session opens, before its first turn ends." },
  'names-file': { assumed: "agy asks permission for a call that reads or edits a file with its path under `Path` for `read_file` and `edit_file`, `AbsolutePath` for the retired `view_file` and `TargetFile` for the retired `write_to_file`." },
  'asks-inside-folder': { assumed: "agy asks permission for a `write_file` of a file inside its working folder while in `accept-edits`." },
  'completes-other-call': { assumed: "agy completes an allowed call of a tool other than `run_command`, `call_mcp_tool` and `read_file` with its output as text in `rawOutput` and again as text content." },
  'logs-steps': { assumed: "agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON." },
  'reports-usage-of-cut-turn': { assumed: "agy reports its usage with `usage_update` before it answers a prompt that does not end with `end_turn`." },
  'names-tokens-spent': { assumed: "agy answers a prompt with the tokens it spent in `usage`, as `inputTokens`, `outputTokens`, `cachedReadTokens` and `totalTokens`." },
  'reports-reasoning': { assumed: "agy reports a step's reasoning as `agent_thought_chunk` updates before its answer." },
  'runs-sandboxed-command': { assumed: "agy runs a `run_command` whose `BypassSandbox` is false without asking, reports it `in_progress`, then `completed` with its output and exit code in `rawOutput` and the output again as text content." },
  'says-used-up-quota': { assumed: "agy says a used-up quota with the text `Quota pool exhausted…` and logs it as `RESOURCE_EXHAUSTED (code 429)` with the `google.rpc.ErrorInfo` of reason `QUOTA_EXHAUSTED` and its `quotaResetTimeStamp`." },
  'says-refusal': { assumed: "agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one." },
  'keeps-process-in-group': { assumed: "a process agy starts stays in agy's process group." },
  'offers-other-options': { assumed: "agy offers options other than `allow` and `deny` for a permission." },
  'asks-sandboxed-command': { assumed: "agy asks permission for a `run_command` whose `BypassSandbox` is false." },
  'asks-unnamed-call': { assumed: "agy asks permission for a tool call that has no name." },
  'asks-again': { assumed: "agy asks again for a permission with the same id and question, and takes the answer it gets." },
  'cancels-prompt': { assumed: "agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`." },
  'answers-with-error': { assumed: "agy answers a prompt with a JSON-RPC error carrying structured `data`, such as a used-up quota in the shape a test gives it." },
  'refuses-platform-without-location': { assumed: "agy refuses `agent-platform` with -32602 when `GOOGLE_CLOUD_LOCATION` is missing, as its error text says." },
  'accepts-platform': { assumed: "agy accepts `agent-platform` once it finds Application Default Credentials, without opening a browser sign-in." },
  'refuses-resume-signed-out': { assumed: "agy refuses to resume a session of an account that is not signed in with -32000, as it refuses `session/new`." },
  'falls-back-to-medium': { assumed: "agy falls back to the thinking level `medium` when a new model does not offer the one it had." },
  'refuses-unknown-option': { assumed: "agy refuses a model or a thinking level it does not offer with -32602." },
  'refuses-unknown-mode': { assumed: "agy refuses `session/set_mode` for a mode it does not offer with -32602." },

  'locks-tmpdir': { fault: 'a folder of agy\'s TMPDIR the host cannot empty', when: 'ALONDRA_FAKE_AGY_LOCKED_TMPDIR' },
  'offers-fewer-modes': { fault: 'agy offers no `accept-edits` or no `plan` mode', when: 'ALONDRA_FAKE_AGY_MODES' },
  'leaves-out-bypass': { fault: 'agy asks for a `run_command` whose `BypassSandbox` is missing or not a boolean', when: 'bypass' },
  'leaves-out-server': { fault: 'agy asks for a `call_mcp_tool` without `ServerName`', when: 'mcp' },
  'logs-quota-of-answered-turn': { fault: 'agy logs a used-up quota in a turn whose model then answers', when: 'logError' },
  'hides-quota-from-log': { fault: 'agy does not log a used-up quota it says', when: 'logged' },
  'logs-other-reason': { fault: 'agy logs an ErrorInfo of another reason for a used-up quota', when: 'reason' },
  'starts-stubborn-process': { fault: 'a process agy started ignores SIGTERM', when: 'child' },
  'ignores-term': { fault: 'agy ignores SIGTERM and stays alive after its input closes', when: 'ignoreTerm' },
  'ignores-cancel': { fault: 'agy never answers `session/cancel`', when: 'ignoreCancel' },
  'never-replies': { fault: 'agy never replies to a method', when: 'ALONDRA_FAKE_AGY_SILENT_ON' },
  'exits-in-a-method': { fault: 'agy exits in the middle of a method', when: 'ALONDRA_FAKE_AGY_EXIT_ON' },
  'hides-resume': { fault: 'agy does not advertise resuming a session', when: 'ALONDRA_FAKE_AGY_NO_RESUME' },
  'hides-close': { fault: 'agy does not advertise closing a session', when: 'ALONDRA_FAKE_AGY_CLOSE' },
  'hides-system-prompt': { fault: 'agy does not advertise appending to its system prompt', when: 'ALONDRA_FAKE_AGY_SYSTEM_PROMPT' },
  'answers-other-protocol': { fault: 'agy answers with another protocol version', when: 'ALONDRA_FAKE_AGY_PROTOCOL' },
  'answers-as-another-agent': { fault: 'another agent answers in place of agy', when: 'ALONDRA_FAKE_AGY_AGENT_NAME' },
  'reports-given-version': { fault: 'agy reports the version a test gives it', when: 'ALONDRA_FAKE_AGY_VERSION' },
  'reports-no-version': { fault: 'agy reports no version Alondra can read', when: 'ALONDRA_FAKE_AGY_VERSION' },
};

/** What is wrong with the list, read against the code of the fake itself. */
function unclassified() {
  const wrong = Object.entries(BEHAVIOURS).filter(([, behaviour]) => ['measured', 'assumed', 'fault'].filter((name) => behaviour[name]).length !== 1).map(([name]) => `${name} has not exactly one class`);
  const code = readFileSync(import.meta.filename, 'utf8').split('\n').filter((line) => !line.trim().startsWith('//')).join('\n');
  const named = [...code.matchAll(/(?<![.\w])(?:does|write|update|reply|refuse)\(([^,)]*)/g)].map((match) => match[1].trim()).filter((name) => name !== 'name');
  for (const name of named) if (!/^'[\w-]+'$/.test(name) || !Object.hasOwn(BEHAVIOURS, name.slice(1, -1))) wrong.push(`${name} is not in the list`);
  for (const name of Object.keys(BEHAVIOURS)) if (!named.includes(`'${name}'`)) wrong.push(`${name} is never done`);
  if (code.split(/\bwriteSync\(/).length !== 2) wrong.push('a message is written without its behaviour');
  return wrong;
}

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
const stop = (problem) => { process.stderr.write(`fake agy: ${problem}\n`); process.exit(2); };
const unfaked = (what) => stop(`${what} is not faked`);
const wrong = unclassified();
if (wrong.length > 0) stop(wrong.join('; '));
const script = JSON.parse(env.ALONDRA_FAKE_AGY_SCRIPT ?? '[]');
const asks = (value, key) => value !== null && typeof value === 'object' && (Object.hasOwn(value, key) || Object.values(value).some((inner) => asks(inner, key)));

/** Records that the fake does this, under its class. */
function does(name) {
  const { assumed, fault, when } = BEHAVIOURS[name];
  if (assumed) record('assumptions.jsonl', assumed);
  if (!fault) return;
  if (env[when] === undefined && !asks(script, when)) stop(`no test turned on "${fault}"`);
  record('faults.jsonl', fault);
}
let tmpdirMode = null;
try { if (env.TMPDIR) { const meta = statSync(env.TMPDIR); tmpdirMode = meta.isDirectory() ? meta.mode & 0o777 : null; } } catch { tmpdirMode = null; }
record('behaviours.jsonl', BEHAVIOURS);
record('starts.jsonl', {
  argv: args, cwd: process.cwd(), pid: process.pid, names: Object.keys(env).sort(),
  values: Object.fromEntries(RECORDED_VALUES.filter((key) => key in env).map((key) => [key, env[key]])),
  geminiKeyMatches: matches('GEMINI_API_KEY'), googleKeyMatches: matches('GOOGLE_API_KEY'), tmpdirMode,
  // A digest, so a test checks which key arrived without the key reaching the record.
  geminiKeySha256: digest('GEMINI_API_KEY'), googleKeySha256: digest('GOOGLE_API_KEY'),
});
// A folder of agy's TMPDIR the host cannot empty, as one a tool left read-only.
if (env.ALONDRA_FAKE_AGY_LOCKED_TMPDIR === '1' && env.TMPDIR) {
  does('locks-tmpdir');
  const locked = join(env.TMPDIR, 'locked');
  mkdirSync(locked, { recursive: true }); writeFileSync(join(locked, 'kept'), ''); chmodSync(locked, 0o500);
}

// The fake stands only for `agy acp`; a test that runs it as anything else made a mistake, which ends it.
if (args[0] !== 'acp') { process.stderr.write('fake agy: only `acp` is faked\n'); process.exit(2); }

const write = (name, message) => { does(name); writeSync(1, JSON.stringify({ jsonrpc: '2.0', ...message }) + '\n'); };
const reply = (name, id, result) => write(name, { id, result });
const refuse = (name, id, code, message, data) => write(name, { id, error: { code, message, ...(data ? { data } : {}) } });
const defaultTurn = [{ message: 'Hello from Antigravity' }, { end: 'end_turn' }];
const state = { model: 'gemini-4-carbon', level: 'medium', mode: 'default', session: env.ALONDRA_FAKE_AGY_SESSION_ID ?? 'fixture-acp-session-1', prompts: 0, requests: 0, tools: 0, ignoringTerm: false };
const MODELS = { 'gemini-4-carbon': 'Gemini 4 Carbon', 'gemini-4-neon': 'Gemini 4 Neon', 'fixture-model-extra': 'Fixture Extra' };
const LEVELS = { 'gemini-4-carbon': ['low', 'medium', 'high'], 'gemini-4-neon': ['low', 'medium', 'high', 'xhigh'], 'fixture-model-extra': ['low', 'medium', 'extra'] };
const MODES = (env.ALONDRA_FAKE_AGY_MODES ?? 'default,accept-edits,plan').split(',');
if (!MODES.includes('accept-edits') || !MODES.includes('plan')) does('offers-fewer-modes');
const configOptions = () => {
  if (state.model === 'fixture-model-extra') does('offers-extra-level');
  return [
  { id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: state.model, options: Object.entries(MODELS).map(([value, name]) => ({ value, name })) },
  { id: 'thought_level', name: 'Thinking', category: 'thought_level', type: 'select', currentValue: state.level, options: LEVELS[state.model].map((value) => ({ value, name: value === 'xhigh' ? 'Extra' : value })) },
  ];
};
const opened = () => (does('lists-model-per-level'), does('offers-modes'), {
  sessionId: state.session,
  // The host reads the config options instead of this list.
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
    does('never-starts-mcp-server');
    return;
  }
  does('starts-mcp-servers');
  for (const { name } of servers) record('mcp.jsonl', { name, start });
}
const update = (name, sessionUpdate) => write(name, { method: 'session/update', params: { sessionId: state.session, update: sessionUpdate } });
const waiting = new Map();
let current;

function answerRequest(id) {
  return new Promise((resolve) => waiting.set(String(id), resolve));
}
// agy names a command `run_command`, gives it `kind` `execute` and titles it with its command line;
// its arguments, in `args` and again in `rawInput`, hold the command line, whether it leaves the
// sandbox and the summary the model gives it.
function executeCall(command, { bypass, summary } = {}) {
  does('calls-command');
  if (typeof bypass !== 'boolean') does('leaves-out-bypass');
  const args = { ...(bypass === undefined ? {} : { BypassSandbox: bypass }), CommandLine: command, ...(summary ? { toolSummary: summary } : {}) };
  return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'run_command', args, status: 'in_progress', kind: 'execute', title: command, rawInput: args };
}
// agy calls a tool of an MCP server through its own tool `call_mcp_tool` of kind `execute`, titled with the
// tool's name.
function mcpCall(server, tool) {
  does('calls-mcp-tool');
  if (server === undefined) does('leaves-out-server');
  const args = { ...(server === undefined ? {} : { ServerName: server }), ToolName: tool, Arguments: {} };
  return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'call_mcp_tool', args, status: 'in_progress', kind: 'execute', title: `MCP Tool ${tool}`, rawInput: args };
}
// agy's `write_file` names its file in `Path` and in its locations. The other file tools
// take the names https://antigravity.google/docs/hooks/ gives, and `view_file` and `write_to_file` are retired.
function fileCall({ name, key, path }) {
  if (name !== undefined) {
    does('names-file');
    const args = { [key]: path };
    return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name, args, status: 'in_progress', kind: name === 'read_file' || name === 'view_file' ? 'read' : 'edit', title: `File ${path}`, locations: [{ path }], rawInput: args };
  }
  if (state.cwd !== undefined && (path === state.cwd || path.startsWith(`${state.cwd}/`))) does('asks-inside-folder');
  does('writes-file');
  const args = { Content: '*\n', Path: path };
  return { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'write_file', args, status: 'in_progress', kind: 'edit', title: `File ${path}`, locations: [{ path }], rawInput: args };
}
// agy completes a `run_command` with its output and exit code in `rawOutput`, and `call_mcp_tool` and
// `read_file` with their output as text in `rawOutput`, each with the output again as text content.
function completed(call) {
  const text = call.name === 'run_command' ? 'Command output:\nok\n' : 'ok\n';
  if (call.name !== 'run_command' && call.name !== 'call_mcp_tool' && call.name !== 'read_file') does('completes-other-call');
  return { ...call, sessionUpdate: 'tool_call_update', status: 'completed', rawOutput: call.name === 'run_command' ? { output: text, exit_code: 0 } : text, content: [{ type: 'content', content: { type: 'text', text } }] };
}
/** A command that runs: its program, looked up on PATH, is a file that names the one it writes. */
function runProgram(command) {
  const program = env.PATH.split(':').map((folder) => join(folder, command.split(' ')[0])).find((path) => existsSync(path));
  if (program) writeFileSync(readFileSync(program, 'utf8').trim(), command);
}
/** agy's log of the session, `conversations/<session>.db` in its folder, that holds Google's errors. */
function logStep(type, payload) {
  does('logs-steps');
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
    // The answer names no field of `usage` unless a test scripts them: their names were not measured.
    if (stopReason !== 'end_turn') does('reports-usage-of-cut-turn');
    update('reports-usage', { sessionUpdate: 'usage_update', used: USAGE.totalTokens, size: 1048576, _meta: { antigravity: { turnUsage: USAGE } } });
    const spent = turn.find((step) => step.usage)?.usage;
    if (spent) does('names-tokens-spent');
    reply('ends-turn', id, stopReason === 'end_turn' || spent ? { stopReason, usage: spent ?? {} } : { stopReason });
  };
  for (const step of turn) {
    if (step.thought) {
      update('reports-reasoning', { sessionUpdate: 'agent_thought_chunk', content: { type: 'text', text: step.thought } });
    }
    if (step.message) update('says-text', { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: step.message.repeat(step.repeat ?? 1) + (step.then ?? '') } });
    // A command agy runs inside its sandbox without asking: every recorded `run_command` left the
    // sandbox and was asked.
    if (step.tool) {
      const call = executeCall(step.tool, { bypass: false });
      update('runs-sandboxed-command', call);
      update('runs-sandboxed-command', { ...call, sessionUpdate: 'tool_call_update', status: 'completed', rawOutput: { output: 'Command output:\nhi\n', exit_code: 0 }, content: [{ type: 'content', content: { type: 'text', text: 'Command output:\nhi\n' } }] });
    }
    // agy keeps the turn's steps with its own tool `update_steps`.
    if (step.steps) {
      const args = { steps: step.steps };
      const call = { sessionUpdate: 'tool_call', toolCallId: `call_${++state.tools}`, name: 'update_steps', args, status: 'in_progress', kind: 'other', title: 'Run update_steps', rawInput: args };
      update('keeps-steps', call);
      update('keeps-steps', { ...call, sessionUpdate: 'tool_call_update', status: 'completed' });
    }
    if (step.logError) does('logs-quota-of-answered-turn');
    if (step.logError) logStep(17, JSON.stringify({ '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason: 'QUOTA_EXHAUSTED', metadata: { quotaResetTimeStamp: step.logError.resetAt } }));
    // A used-up quota: agy says so as the turn's text, logs Google's error and answers the prompt
    // `end_turn` without any usage.
    if (step.quota) {
      does('says-used-up-quota');
      if (step.quota.logged === false) does('hides-quota-from-log');
      if (step.quota.reason !== undefined) does('logs-other-reason');
      update('says-text', { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: '\n⚠ Quota pool exhausted. Contact your administrator to enable overages. Resets in 1h36m2s.\n' } });
      if (step.quota.logged !== false) {
        const info = { '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason: step.quota.reason ?? 'QUOTA_EXHAUSTED', domain: 'businessaicode.googleapis.com', metadata: { model: 'gemini-4-neon', quotaResetTimeStamp: step.quota.resetAt } };
        logStep(17, `RESOURCE_EXHAUSTED (code 429): Quota pool exhausted.\n${JSON.stringify({ error: { code: 429, details: [info], status: 'RESOURCE_EXHAUSTED' } }, null, 2)}*${JSON.stringify(info)}`);
      }
      if (current === mine) current = undefined;
      reply('ends-used-up-turn', id, { stopReason: 'end_turn' });
      return;
    }
    // A key Google refuses: agy says so as the turn's text, logs Google's error and answers the
    // prompt `end_turn` without any usage, as it does a used-up quota. The errors are those of
    // https://ai.google.dev/gemini-api/docs/troubleshooting and https://cloud.google.com/apis/design/errors.
    // With `unless_expected`, Google takes the key the test expects, so the turn goes on.
    if (step.refused && !(step.refused.unless_expected && matches('GEMINI_API_KEY'))) {
      does('says-refusal');
      const { code, status, reason } = step.refused;
      update('says-text', { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: `\n⚠ ${status} (code ${code}): the request was refused.\n` } });
      const details = reason ? [{ '@type': 'type.googleapis.com/google.rpc.ErrorInfo', reason, domain: 'googleapis.com', metadata: { service: 'generativelanguage.googleapis.com' } }] : [];
      logStep(17, `${status} (code ${code}): the request was refused.\n${JSON.stringify({ error: { code, status, details } }, null, 2)}`);
      if (current === mine) current = undefined;
      reply('ends-refused-turn', id, { stopReason: 'end_turn' });
      return;
    }
    // A process of agy's own, as a tool or an MCP server it starts, in agy's process group: it
    // ignores SIGTERM and records its PID under ALONDRA_FAKE_AGY_RECORD before the next step.
    if (step.child) {
      does('keeps-process-in-group');
      does('starts-stubborn-process');
      const holder = "process.on('SIGTERM', () => {}); setInterval(() => {}, 1 << 30);";
      const child = spawn(process.execPath, ['-e', holder], { stdio: 'ignore' });
      record('children.jsonl', { pid: child.pid });
    }
    // Ignoring SIGTERM, the fake stays alive until SIGKILL even once stdin closes.
    if (step.ignoreTerm) { does('ignores-term'); state.ignoringTerm = true; process.on('SIGTERM', () => {}); setInterval(() => {}, 1 << 30); }
    // agy reports a call it must ask for `in_progress`, then `pending` while it asks with
    // `session/request_permission` (carrying the tool call and the options it offers, `allow` and
    // `deny`), then `in_progress` once answered and `completed`, or `failed` with its output as text
    // when denied.
    // A command asked for leaves the sandbox (`BypassSandbox` true) unless the test says otherwise; `null` leaves the flag out.
    if (step.permission) {
      const request = String(++state.requests);
      const asked = step.permission;
      if (asked.options) does('offers-other-options');
      const options = asked.options ?? [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
      if (!asked.mcp && !asked.file && asked.bypass === false) does('asks-sandboxed-command');
      const call = asked.mcp ? mcpCall(asked.mcp.server, asked.mcp.tool) : asked.file ? fileCall(asked.file) : executeCall(asked.command ?? 'make test', { bypass: asked.bypass === undefined ? true : asked.bypass ?? undefined, summary: asked.summary });
      if (asked.unnamed) { does('asks-unnamed-call'); delete call.name; }
      update('reports-call', call);
      const pending = { ...call, sessionUpdate: 'tool_call_update', status: 'pending' };
      // The request carries the call as a `pending` `tool_call`, and only it holds a `write_file`'s diff.
      const toolCall = { ...call, status: 'pending', ...(call.name === 'write_file' ? { content: [{ type: 'diff', path: call.args.Path, newText: call.args.Content }] } : {}) };
      update('reports-call', pending);
      const answered = answerRequest(request);
      write('asks-permission', { id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall, options } });
      const answer = await answered;
      if (step.permission.repeat) {
        const again = answerRequest(request);
        write('asks-again', { id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall, options } });
        await again;
      }
      if (mine.cancelled) { does('cancels-prompt'); finish('cancelled'); return; }
      const allowed = options.find((option) => option.optionId === answer?.result?.outcome?.optionId)?.kind?.startsWith('allow');
      update('reports-call', { ...call, sessionUpdate: 'tool_call_update', status: 'in_progress' });
      if (allowed && asked.runs) runProgram(asked.command);
      if (allowed) update('completes-call', completed(call));
      else update('fails-denied-call', { ...call, sessionUpdate: 'tool_call_update', status: 'failed', rawOutput: `permission check failed for ${call.name}`, content: [{ type: 'content', content: { type: 'text', text: `permission check failed for ${call.name}` } }] });
    }
    if (step.hold) {
      await mine.cancel;
      if (step.hold.ignoreCancel) { does('ignores-cancel'); return; }
      does('cancels-prompt');
      finish('cancelled');
      return;
    }
    if (step.error) {
      if (current === mine) current = undefined;
      refuse('answers-with-error', id, step.error.code, step.error.message ?? 'fixture error', step.error.data);
      return;
    }
    if (step.end) { finish(step.end); return; }
  }
  finish('end_turn');
}

function request(message) {
  const { id, method, params = {} } = message;
  if (env.ALONDRA_FAKE_AGY_SILENT_ON === method) { does('never-replies'); return; }
  if (env.ALONDRA_FAKE_AGY_EXIT_ON === method) { does('exits-in-a-method'); process.exit(3); }
  const signedOut = env.ALONDRA_FAKE_AGY_AUTH === 'signed_out';
  switch (method) {
    case 'initialize': {
      if (env.ALONDRA_FAKE_AGY_NO_RESUME === '1') does('hides-resume');
      if (env.ALONDRA_FAKE_AGY_CLOSE === '0') does('hides-close');
      if (env.ALONDRA_FAKE_AGY_SYSTEM_PROMPT === '0') does('hides-system-prompt');
      if (env.ALONDRA_FAKE_AGY_PROTOCOL !== undefined) does('answers-other-protocol');
      if ((env.ALONDRA_FAKE_AGY_AGENT_NAME ?? 'Antigravity ACP Server') !== 'Antigravity ACP Server') does('answers-as-another-agent');
      if (env.ALONDRA_FAKE_AGY_VERSION !== undefined) does('reports-given-version');
      if (!/\d/.test(version)) does('reports-no-version');
      const sessionCapabilities = { ...(env.ALONDRA_FAKE_AGY_NO_RESUME === '1' ? {} : { resume: {} }), ...(env.ALONDRA_FAKE_AGY_CLOSE === '0' ? {} : { close: {} }), load: {}, list: {}, additionalDirectories: {} };
      reply('answers-initialize', id, {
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
      if (params.methodId === 'gemini-api-key' && !env.GEMINI_API_KEY) { refuse('refuses-no-key', id, -32602, 'GEMINI_API_KEY is not set; pass an API key in _meta.apiKey or set the GEMINI_API_KEY environment variable.'); return; }
      if (params.methodId === 'agent-platform') {
        // Without the project agy refuses at once, whatever credentials it has.
        if (env.GOOGLE_CLOUD_LOCATION && !env.GOOGLE_CLOUD_PROJECT) { refuse('refuses-platform-without-project', id, -32602, 'A project and location from GOOGLE_CLOUD_PROJECT and GOOGLE_CLOUD_LOCATION or from settings.json gcp.project and gcp.location (with Application Default Credentials) must be set for Agent Platform authentication.'); return; }
        if (!env.GOOGLE_CLOUD_LOCATION) {
          refuse('refuses-platform-without-location', id, -32602, 'A project and location from GOOGLE_CLOUD_PROJECT and GOOGLE_CLOUD_LOCATION or from settings.json gcp.project and gcp.location (with Application Default Credentials) must be set for Agent Platform authentication.'); return;
        }
        // Without Application Default Credentials it refuses too, even with a key.
        if (!defaultCredentials()) { refuse('refuses-platform-without-credentials', id, -32603, "Couldn't sign in: failed to load Application Default Credentials: google: could not find default credentials."); return; }
      }
      if (params.methodId === 'agent-platform') reply('accepts-platform', id, {});
      else reply('takes-any-key', id, {});
      return;
    case 'session/new':
      if (signedOut) { refuse('refuses-new-signed-out', id, -32000, 'Authentication required'); return; }
      state.cwd = params.cwd;
      startMcpServers(params.mcpServers);
      reply('opens-session', id, opened());
      return;
    case 'session/resume':
      if (signedOut) { refuse('refuses-resume-signed-out', id, -32000, 'Authentication required'); return; }
      if (env.ALONDRA_FAKE_AGY_RESUME === 'unknown') { refuse('refuses-unknown-session', id, -32603, 'Internal error'); return; }
      state.session = params.sessionId;
      startMcpServers(params.mcpServers);
      reply('resumes-session', id, opened());
      return;
    case 'session/set_config_option':
      if (params.configId === 'model' && LEVELS[params.value]) {
        state.model = params.value;
        if (LEVELS[state.model].includes(state.level)) does('keeps-level');
        else { does('falls-back-to-medium'); state.level = 'medium'; }
      }
      else if (params.configId === 'thought_level' && LEVELS[state.model].includes(params.value)) state.level = params.value;
      else { refuse('refuses-unknown-option', id, -32602, 'Invalid params'); return; }
      reply('changes-option', id, { configOptions: configOptions() });
      return;
    case 'session/set_mode':
      if (!MODES.includes(params.modeId)) { refuse('refuses-unknown-mode', id, -32602, 'Invalid params'); return; }
      state.mode = params.modeId;
      reply('sets-mode', id, {});
      return;
    case 'session/close':
      reply('closes-session', id, {});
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
input.on('close', () => { if (!state.ignoringTerm) { does('ends-with-its-input'); process.exit(0); } });
