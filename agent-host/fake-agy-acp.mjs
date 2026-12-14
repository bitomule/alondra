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
const RECORDED_VALUES = ['TMPDIR', 'GEMINI_HOME', 'AGY_CLI_DISABLE_AUTO_UPDATE', 'AGY_ACP_FORCE_FILE_STORAGE', 'AGY_ADC_AUTH', 'SSH_CONNECTION', 'GOOGLE_CLOUD_PROJECT', 'GOOGLE_CLOUD_QUOTA_PROJECT', 'GOOGLE_CLOUD_LOCATION', 'GOOGLE_APPLICATION_CREDENTIALS', 'ALONDRA_WAIT_FILE'];

function recorded(name) {
  try { return readFileSync(join(env.ALONDRA_FAKE_AGY_RECORD, name), 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line)); }
  catch (error) { if (error.code === 'ENOENT') return []; throw error; }
}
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
const script = JSON.parse(env.ALONDRA_FAKE_AGY_SCRIPT ?? '[]');
const defaultTurn = [{ message: 'Hello from Antigravity' }, { end: 'end_turn' }];
const state = { model: 'gemini-4-carbon', level: 'medium', mode: 'default', session: env.ALONDRA_FAKE_AGY_SESSION_ID ?? 'fixture-acp-session-1', prompts: 0, requests: 0, tools: 0, ignoringTerm: false };
const MODELS = { 'gemini-4-carbon': 'Gemini 4 Carbon', 'gemini-4-neon': 'Gemini 4 Neon', 'fixture-model-extra': 'Fixture Extra' };
const LEVELS = { 'gemini-4-carbon': ['low', 'medium', 'high'], 'gemini-4-neon': ['low', 'medium', 'high', 'xhigh'], 'fixture-model-extra': ['low', 'medium', 'extra'] };
// agy 1.5.17 offers the modes `default`, `accept-edits` and `plan`, as measured; a test may add `auto`.
const MODES = (env.ALONDRA_FAKE_AGY_MODES ?? 'default,accept-edits,plan').split(',');
const configOptions = () => {
  if (state.model === 'fixture-model-extra') assume("agy offers a model whose thinking levels include one with the value `extra`.");
  return [
  { id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: state.model, options: Object.entries(MODELS).map(([value, name]) => ({ value, name })) },
  { id: 'thought_level', name: 'Thinking', category: 'thought_level', type: 'select', currentValue: state.level, options: LEVELS[state.model].map((value) => ({ value, name: value === 'xhigh' ? 'Extra' : value })) },
  ];
};
const opened = () => ({
  ...(MODES.includes('auto') ? (assume("agy offers an `auto` mode."), {}) : {}),
  sessionId: state.session,
  // agy lists each model once per thinking level, as measured; the host reads its config options instead.
  // The `extra` level a test model offers is listed only where that model is selected, in its config options.
  models: { availableModels: Object.entries(MODELS).flatMap(([model, name]) => LEVELS[model].filter((level) => level !== 'extra').map((level) => ({ modelId: `${model}-${level}`, name: `${name} (${level === 'xhigh' ? 'XHigh' : level[0].toUpperCase() + level.slice(1)})` }))), currentModelId: `${state.model}-${state.level}` },
  modes: { currentModeId: state.mode, availableModes: MODES.map((id) => ({ id, name: id })) },
  configOptions: configOptions(),
});
const update = (sessionUpdate) => send({ method: 'session/update', params: { sessionId: state.session, update: sessionUpdate } });
const waiting = new Map();
let current;

function answerRequest(id) {
  return new Promise((resolve) => waiting.set(String(id), resolve));
}
function executeCall(command) {
  assume("agy reports a command's tool call with `kind` `execute`, names it `run_command` with its `CommandLine`, and titles it with the command line.");
  const toolCallId = `call_${++state.tools}`;
  return { sessionUpdate: 'tool_call', toolCallId, name: 'run_command', args: { CommandLine: command }, status: 'pending', kind: 'execute', title: command, rawInput: { CommandLine: command } };
}
async function runPrompt(id) {
  const turn = script[state.prompts] ?? defaultTurn;
  state.prompts += 1;
  if (current) record('overlap.jsonl', { id });
  let cancel;
  current = { id, cancelled: false, cancel: new Promise((resolve) => { cancel = resolve; }) };
  current.onCancel = () => { current.cancelled = true; cancel(); };
  const mine = current;
  const finish = (stopReason) => {
    if (current === mine) current = undefined;
    // agy reports its usage just before it answers a prompt that ends with `end_turn`, as measured.
    if (stopReason !== 'end_turn') assume("agy reports its usage with `usage_update` before it answers a prompt that does not end with `end_turn`.");
    update({ sessionUpdate: 'usage_update', used: 162, size: 1048576 });
    reply(id, { stopReason });
  };
  for (const step of turn) {
    if (step.thought) {
      assume("agy reports a step's reasoning as `agent_thought_chunk` updates before its answer.");
      update({ sessionUpdate: 'agent_thought_chunk', content: { type: 'text', text: step.thought } });
    }
    if (step.message) update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: step.message } });
    if (step.tool) {
      const call = executeCall(step.tool);
      assume("agy reports a command it runs as `pending`, then `in_progress`, then `completed` with the output and exit code in `rawOutput` and the output again as text content.");
      update(call);
      update({ sessionUpdate: 'tool_call_update', toolCallId: call.toolCallId, status: 'in_progress' });
      update({ sessionUpdate: 'tool_call_update', toolCallId: call.toolCallId, status: 'completed', rawOutput: { output: 'Command output:\nhi\n', exit_code: 0 }, content: [{ type: 'content', content: { type: 'text', text: 'Command output:\nhi\n' } }] });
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
    if (step.permission) {
      const request = String(++state.requests);
      const options = step.permission.options ?? [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
      assume("agy asks a permission with `session/request_permission`, carrying the tool call and the options it offers, and goes on with the turn once it is answered.");
      if (step.permission.name) assume("agy names a tool of Alondra's MCP server `mcp_alondra_<tool>` and titles its call with that name.");
      const call = { ...executeCall(step.permission.command ?? 'make test'), ...(step.permission.name ? { name: step.permission.name, title: step.permission.name } : {}) };
      update(call);
      const answered = answerRequest(request);
      send({ id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall: call, options } });
      if (step.permission.wait === false) continue;
      await answered;
      if (step.permission.repeat) {
        assume("agy asks again for a permission with the same id and question, and takes the answer it gets.");
        const again = answerRequest(request);
        send({ id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall: call, options } });
        await again;
      }
      if (mine.cancelled) { assume("agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`."); finish('cancelled'); return; }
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
  if (env.ALONDRA_FAKE_AGY_EXIT_ON === method) { inject(`agy exits in the middle of \`${method}\``); process.exit(Number(env.ALONDRA_FAKE_AGY_EXIT_STATUS ?? 3)); }
  const signedOut = env.ALONDRA_FAKE_AGY_AUTH === 'signed_out';
  switch (method) {
    case 'initialize': {
      // agy answers `initialize` with this, as measured (docs/reference/antigravity.md); switches take parts out.
      if (env.ALONDRA_FAKE_AGY_NO_RESUME === '1') inject('agy does not advertise resuming a session');
      if (env.ALONDRA_FAKE_AGY_CLOSE === '0') inject('agy does not advertise closing a session');
      if (env.ALONDRA_FAKE_AGY_SYSTEM_PROMPT === '0') inject('agy does not advertise appending to its system prompt');
      if (env.ALONDRA_FAKE_AGY_NO_LIST === '1') inject('agy does not advertise listing sessions');
      if (env.ALONDRA_FAKE_AGY_PROTOCOL !== undefined) inject('agy answers with another protocol version');
      if ((env.ALONDRA_FAKE_AGY_AGENT_NAME ?? 'Antigravity ACP Server') !== 'Antigravity ACP Server') inject('another agent answers in place of agy');
      const sessionCapabilities = { ...(env.ALONDRA_FAKE_AGY_NO_RESUME === '1' ? {} : { resume: {} }), ...(env.ALONDRA_FAKE_AGY_CLOSE === '0' ? {} : { close: {} }), load: {}, ...(env.ALONDRA_FAKE_AGY_NO_LIST === '1' ? {} : { list: {} }), additionalDirectories: {} };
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
      record('sessions.jsonl', { sessionId: state.session, cwd: params.cwd });
      reply(id, opened());
      return;
    case 'session/list': {
      // The sessions agy keeps are those a session/new of any fake agy of the test recorded, but
      // for those ALONDRA_FAKE_AGY_FORGOTTEN names, as when agy's own store lost them. An agy that
      // advertises no listing is never asked for one.
      if (env.ALONDRA_FAKE_AGY_NO_LIST === '1') unfaked('session/list of an agy that advertises no listing');
      assume("agy answers `session/list` with the sessions it keeps for the `cwd` it is given, each under `sessions` with its `sessionId` and `cwd`, in one answer without `nextCursor`.");
      const forgotten = new Set(JSON.parse(env.ALONDRA_FAKE_AGY_FORGOTTEN ?? '[]'));
      const kept = env.ALONDRA_FAKE_AGY_RECORD ? recorded('sessions.jsonl') : [];
      const sessions = kept.filter((each) => !forgotten.has(each.sessionId) && (params.cwd === undefined || each.cwd === params.cwd));
      reply(id, { sessions: sessions.map((each) => ({ sessionId: each.sessionId, cwd: each.cwd })) });
      return;
    }
    case 'session/resume':
      if (signedOut) { assume("agy refuses to resume a session of an account that is not signed in with -32000, as it refuses `session/new`."); refuse(id, -32000, 'Authentication required'); return; }
      // agy refuses to resume a session it does not hold with -32603, as measured.
      if (env.ALONDRA_FAKE_AGY_RESUME === 'unknown' || JSON.parse(env.ALONDRA_FAKE_AGY_FORGOTTEN ?? '[]').includes(params.sessionId)) { refuse(id, -32603, 'Internal error'); return; }
      state.session = params.sessionId;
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
      assume("agy accepts `session/set_mode` for a mode it offers, and refuses another with -32602.");
      if (!MODES.includes(params.modeId)) { refuse(id, -32602, 'Invalid params'); return; }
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
    // The host never loads a session, and lists them only of an agy that advertises listing.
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
